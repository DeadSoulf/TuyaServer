//! Bounded synchronous Tuya TCP session. Experimental, not installed as active controller.
//! No retries of control writes. Only an authorized Target can construct the production adapter.
use crate::{control::{Target,Transport,Readback},tuya_wire::{self as wire,Version,Frame,Negotiation},vault::Vault,storage::Storage};
use anyhow::{bail,Result};
use serde_json::{json,Value};
use std::{io::{Read,Write},net::{SocketAddr,SocketAddrV4,TcpStream},time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
use zeroize::Zeroizing;
const TIMEOUT:Duration=Duration::from_secs(3);
const LIMIT:usize=1440;
struct Session {
    tcp:TcpStream,version:Version,key:Zeroizing<[u8;16]>,seq:u32,last_peer:Option<u32>,poisoned:bool,
}
fn read_exact_deadline(s:&mut TcpStream,mut b:&mut[u8],deadline:Instant)->Result<()>{
    while !b.is_empty(){
        let left=deadline.saturating_duration_since(Instant::now());if left.is_zero(){bail!("read deadline")}
        s.set_read_timeout(Some(left))?;
        let n=s.read(b)?;if n==0{bail!("connection closed")}b=&mut b[n..];
    }Ok(())
}
fn receive(s:&mut TcpStream,v:Version,key:&[u8;16])->Result<Frame>{
    let deadline=Instant::now()+TIMEOUT;
    let n=if v==Version::V34{16}else{18};
    let mut buf=vec![0;n];read_exact_deadline(s,&mut buf,deadline)?;
    let prefix=u32::from_be_bytes(buf[..4].try_into()?);
    if prefix!=if v==Version::V34{0x55aa}else{0x6699}{bail!("unexpected prefix")}
    let len=u32::from_be_bytes(buf[n-4..].try_into()?) as usize;
    let overhead=if v==Version::V34{40}else{32};
    if !(overhead..=LIMIT).contains(&len){bail!("invalid response length")}
    buf.resize(n+len+if v==Version::V35{4}else{0},0);
    read_exact_deadline(s,&mut buf[n..],deadline)?;
    let mut f=wire::decode(v,key,&buf,true)?;
    if f.retcode!=Some(0){bail!("device rejected request")}
    if v==Version::V34&&!f.payload.is_empty(){f.payload=wire::decrypt34(key,&f.payload)?;}
    Ok(f)
}
impl Session {
    fn connect(addr:SocketAddr,v:Version,key:Zeroizing<[u8;16]>)->Result<Self>{
        let tcp=TcpStream::connect_timeout(&addr,TIMEOUT)?;
        tcp.set_write_timeout(Some(TIMEOUT))?;tcp.set_nodelay(true)?;
        let mut this=Self{tcp,version:v,key,seq:1,last_peer:None,poisoned:false};
        let n=Negotiation::start()?;
        let seq=this.send(3,&n.client_nonce(),false)?;
        let r=this.recv(4,seq)?;
        let (proof,session)=n.finish(v,&this.key,&r)?;
        this.send(5,&proof,false)?;
        this.key=Zeroizing::new(session);this.last_peer=None;
        Ok(this)
    }
    fn send(&mut self,command:u32,payload:&[u8],header:bool)->Result<u32>{
        if self.poisoned{bail!("session unavailable")}
        let seq=self.seq;self.seq=self.seq.checked_add(1).ok_or_else(||anyhow::anyhow!("sequence exhausted"))?;
        let mut body=Vec::new();
        if header{body.extend(if self.version==Version::V34{b"3.4"}else{b"3.5"});body.extend([0;12]);}
        body.extend(payload);
        if self.version==Version::V34{body=wire::encrypt34(&self.key,&body)?}
        let bytes=wire::encode(self.version,&self.key,&Frame{sequence:seq,command,retcode:None,payload:body})?;
        self.poisoned=true;
        self.tcp.write_all(&bytes)?;
        self.poisoned=false;
        Ok(seq)
    }
    fn recv(&mut self,cmd:u32,seq:u32)->Result<Frame>{
        self.poisoned=true;
        let f=receive(&mut self.tcp,self.version,&self.key)?;
        if f.command!=cmd{bail!("unexpected command")}
        // Negotiation binds the response to a fresh client nonce via HMAC, not seq.
        if self.version==Version::V34&&cmd!=4&&f.sequence!=seq{bail!("unexpected sequence")}
        if self.version==Version::V35&&self.last_peer.is_some_and(|x|f.sequence<=x){bail!("replayed response")}
        self.last_peer=Some(f.sequence);self.poisoned=false;Ok(f)
    }
    // Some 3.4 meters use their own response sequence. Permit this only for
    // a single authenticated query on a new session, consumed here by value.
    // The control path retains strict correlation and cannot use this helper.
    fn single_probe(mut self,cid:Option<&str>)->Result<Frame>{
        if self.seq!=3||self.last_peer.is_some(){bail!("probe requires fresh session")}
        self.send(16,&serde_json::to_vec(&query(cid))?,false)?;
        let f=receive(&mut self.tcp,self.version,&self.key)?;
        if f.command!=16{bail!("unexpected command")}
        Ok(f)
    }
    fn request(&mut self,cmd:u32,payload:&Value,header:bool)->Result<Frame>{
        let seq=self.send(cmd,&serde_json::to_vec(payload)?,header)?;
        self.recv(cmd,seq)
    }
}
fn query(cid:Option<&str>)->Value{match cid{Some(c)=>json!({"cid":c}),None=>json!({})}}
fn command(cid:Option<&str>,dp:&str,value:bool,ts:u64)->Value{
    let mut dps=serde_json::Map::new();dps.insert(dp.into(),Value::Bool(value));
    let mut data=json!({"dps":dps});if let Some(c)=cid{data["cid"]=json!(c);data["ctype"]=json!(0)}
    let mut body=json!({"protocol":5,"t":ts,"data":data});if let Some(c)=cid{body["cid"]=json!(c)}body
}
fn parsed_dps(v:Version,bytes:&[u8],cid:Option<&str>)->Result<Value>{
    let tag=if v==Version::V34{b"3.4"}else{b"3.5"};
    let bytes=if bytes.starts_with(tag){if bytes.len()<15||bytes[3..15]!=[0;12]{bail!("invalid protocol header")} &bytes[15..]}else{bytes};
    let val:Value=serde_json::from_slice(bytes)?;
    if !val.is_object()||val.get("Error").is_some()||val.get("Err").is_some(){bail!("invalid device reply")}
    let nested=val.get("data");
    let top=val.get("cid");let inner=nested.and_then(|x|x.get("cid"));
    if let Some(c)=cid{
        if top.is_none()&&inner.is_none(){bail!("missing child identity")}
        if top.is_some_and(|x|x.as_str()!=Some(c))||inner.is_some_and(|x|x.as_str()!=Some(c)){bail!("incorrect child identity")}
    }else if top.is_some()||inner.is_some(){bail!("unexpected child response")}
    let a=val.get("dps");let b=nested.and_then(|x|x.get("dps"));
    if a.is_some()&&b.is_some()&&a!=b{bail!("ambiguous response")}
    let dps=a.or(b).filter(|x|x.is_object()).ok_or_else(||anyhow::anyhow!("missing DP"))?;
    Ok(dps.clone())
}
fn probe_error(error:&anyhow::Error,fallback:&'static str)->&'static str{
    // Fixed labels only; never expose device-provided data, IP or keys.
    match error.to_string().as_str(){
        "unexpected sequence"=>"unexpected_sequence",
        "unexpected command"=>"unexpected_command",
        "invalid negotiation response"=>"invalid_negotiation_response",
        "invalid negotiation HMAC"=>"invalid_negotiation_hmac",
        "invalid HMAC"=>"invalid_frame_hmac",
        "invalid GCM tag"=>"invalid_frame_tag",
        "invalid padding"=>"invalid_padding",
        "invalid ciphertext length"=>"invalid_ciphertext_length",
        "invalid response length"=>"invalid_response_length",
        "device rejected request"=>"device_rejected_request",
        "replayed response"=>"replayed_response",
        "unexpected prefix"=>"unexpected_prefix",
        "connection closed"=>"connection_closed",
        _=>fallback
    }
}
/// Read-only probe. Returns count, never DP values or address. No CONTROL command.
pub(crate) fn probe_read(address:std::net::Ipv4Addr,version:&str,key:Zeroizing<[u8;16]>,cid:Option<&str>)->std::result::Result<usize,&'static str>{
    let version=match version{"3.4"=>Version::V34,"3.5"=>Version::V35,_=>return Err("unsupported_version")};
    let s=Session::connect(SocketAddr::V4(SocketAddrV4::new(address,6668)),version,key).map_err(|e|probe_error(&e,"connection_or_handshake_failed"))?;
    let r=s.single_probe(cid).map_err(|e|probe_error(&e,"query_failed"))?;
    let dps=parsed_dps(version,&r.payload,cid).map_err(|_|"invalid_status_reply")?;
    let n=dps.as_object().ok_or("invalid_status_reply")?.len();
    if n==0{return Err("empty_status")}
    Ok(n)
}
/// One session for the read/write/readback state machine. Not connected to HTTP yet.
pub struct TcpTransport { session:Session,target:Target }
impl TcpTransport {
    /// Call under exclusive controller lock, after authorization, using a fresh database snapshot.
    pub fn connect(db:&Storage,vault:&Vault,target:&Target)->Result<Self>{
        let encrypted:Vec<u8>=db.connection().query_row("SELECT local_key FROM devices WHERE id=?1 AND address=?2 AND version=?3",
            rusqlite::params![target.device_id(),target.address().to_string(),target.version()],|r|r.get(0))?;
        let key=vault.local_key(&encrypted)?;
        let version=match target.version(){"3.4"=>Version::V34,"3.5"=>Version::V35,_=>bail!("unsupported version")};
        let session=Session::connect(SocketAddr::V4(SocketAddrV4::new(target.address(),6668)),version,key)?;
        Ok(Self{session,target:target.clone()})
    }
}
impl Transport for TcpTransport{
    fn read(&mut self,target:&Target)->Result<Readback>{
        if target!=&self.target{bail!("target mismatch")}
        let r=self.session.request(16,&query(target.child_id()),false)?;
        let dps=parsed_dps(self.session.version,&r.payload,target.child_id())?;
        Ok(Readback{source:target.source().into(),dps})
    }
    fn write_once(&mut self,target:&Target,value:bool)->Result<()>{
        if target!=&self.target{bail!("target mismatch")}
        let ts=SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        // Even an acknowledged command must be followed by an independent readback.
        self.session.request(13,&command(target.child_id(),target.dp(),value,ts),true)?;
        Ok(())
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::{net::TcpListener,thread};
    use ring::hmac;
    const KEY:[u8;16]=*b"0123456789abcdef";
    fn receive_request(s:&mut TcpStream,v:Version,key:&[u8;16])->Frame{
        let n=if v==Version::V34{16}else{18};let mut buf=vec![0;n];s.read_exact(&mut buf).unwrap();let len=u32::from_be_bytes(buf[n-4..].try_into().unwrap()) as usize;
        buf.resize(n+len+if v==Version::V35{4}else{0},0);s.read_exact(&mut buf[n..]).unwrap();
        let mut f=wire::decode(v,key,&buf,false).unwrap();
        if v==Version::V34{f.payload=wire::decrypt34(key,&f.payload).unwrap()}f
    }
    fn reply(s:&mut TcpStream,v:Version,key:&[u8;16],seq:u32,cmd:u32,payload:&[u8]){
        let payload=if v==Version::V34{wire::encrypt34(key,payload).unwrap()}else{payload.to_vec()};
        let bytes=wire::encode(v,key,&Frame{sequence:seq,command:cmd,retcode:Some(0),payload}).unwrap();
        for c in bytes.chunks(7){s.write_all(c).unwrap()}
    }
    #[test]fn loopback_handshake_read_write_read(){
        for v in [Version::V34,Version::V35]{
            let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
            let server=thread::spawn(move||{
                let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
                let start=receive_request(&mut s,v,&KEY);assert_eq!(start.command,3);assert_eq!(start.payload.len(),16);
                let remote=[9u8;16];let mac=hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,&KEY),&start.payload);
                let mut payload=remote.to_vec();payload.extend(mac.as_ref());
                reply(&mut s,v,&KEY,if v==Version::V34{0}else{start.sequence},4,&payload);
                let finish=receive_request(&mut s,v,&KEY);assert_eq!(finish.command,5);
                hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256,&KEY),&remote,&finish.payload).unwrap();
                // Independent derivation using the documented AES operation.
                let mut session=[0;16];for i in 0..16{session[i]=remote[i]^start.payload[i]}
                if v==Version::V34{
                    use aes::{Aes128,cipher::{BlockEncrypt,KeyInit,generic_array::GenericArray}};
                    Aes128::new(GenericArray::from_slice(&KEY)).encrypt_block(GenericArray::from_mut_slice(&mut session));
                }else{
                    use ring::aead;
                    let k=aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM,&KEY).unwrap());
                    let _tag=k.seal_in_place_separate_tag(aead::Nonce::assume_unique_for_key(start.payload[..12].try_into().unwrap()),aead::Aad::empty(),&mut session).unwrap();
                }
                let q=receive_request(&mut s,v,&session);assert_eq!(q.command,16);assert_eq!(serde_json::from_slice::<Value>(&q.payload).unwrap(),json!({"cid":"child"}));
                reply(&mut s,v,&session,q.sequence,16,br#"{"data":{"cid":"child","dps":{"1":false}}}"#);
                let w=receive_request(&mut s,v,&session);assert_eq!(w.command,13);
                let body:Value=serde_json::from_slice(&w.payload[15..]).unwrap();assert_eq!(body["data"]["dps"]["1"],true);assert_eq!(body["data"]["cid"],"child");assert_eq!(body["cid"],"child");
                reply(&mut s,v,&session,w.sequence,13,b"{}");
                let q=receive_request(&mut s,v,&session);assert_eq!(q.command,16);
                reply(&mut s,v,&session,q.sequence,16,br#"{"cid":"child","dps":{"1":true}}"#);
            });
            let mut client=Session::connect(addr,v,Zeroizing::new(KEY)).unwrap();
            let r=client.request(16,&query(Some("child")),false).unwrap();assert_eq!(parsed_dps(v,&r.payload,Some("child")).unwrap()["1"],false);
            client.request(13,&command(Some("child"),"1",true,123),true).unwrap();
            let r=client.request(16,&query(Some("child")),false).unwrap();assert_eq!(parsed_dps(v,&r.payload,Some("child")).unwrap()["1"],true);
            server.join().unwrap();
        }
    }
    #[test]fn independent_sequence_only_in_single_read_probe(){
        for diagnostic in [true,false]{
            let listener=TcpListener::bind("127.0.0.1:0").unwrap();
            let addr=listener.local_addr().unwrap();
            let server=thread::spawn(move||{
                let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
                let q=receive_request(&mut s,Version::V34,&KEY);
                assert_eq!(q.command,16);assert_eq!(q.sequence,3);
                reply(&mut s,Version::V34,&KEY,77,16,br#"{"dps":{"1":true}}"#);
            });
            let tcp=TcpStream::connect(addr).unwrap();
            let mut s=Session{tcp,version:Version::V34,key:Zeroizing::new(KEY),seq:3,last_peer:None,poisoned:false};
            if diagnostic{assert!(s.single_probe(None).is_ok())}
            else{assert!(s.request(16,&query(None),false).is_err())}
            server.join().unwrap();
        }
    }
    #[test]fn reject_wrong_child_and_ambiguous(){
        assert!(parsed_dps(Version::V35,br#"{"dps":{"1":true}}"#,Some("child")).is_err());
        assert!(parsed_dps(Version::V35,br#"{"cid":"child","data":{"cid":"other","dps":{"1":true}}}"#,Some("child")).is_err());
        assert!(parsed_dps(Version::V35,br#"{"dps":{"1":true},"data":{"dps":{"1":false}}}"#,None).is_err());
        assert!(parsed_dps(Version::V35,br#"{"cid":"child","dps":{"1":true}}"#,None).is_err());
    }
}
