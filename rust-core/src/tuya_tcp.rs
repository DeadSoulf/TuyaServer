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
    receive_until(s,v,key,Instant::now()+TIMEOUT)
}
fn receive_until(s:&mut TcpStream,v:Version,key:&[u8;16],deadline:Instant)->Result<Frame>{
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
    fn single_probe(self,cid:Option<&str>)->Result<Frame>{self.single_read_request(16,&query(cid))}
    fn single_read_request(mut self,cmd:u32,payload:&Value)->Result<Frame>{
        if self.seq!=3||self.last_peer.is_some()||!matches!(cmd,16|64){bail!("probe requires fresh session and read command")}
        self.send(cmd,&serde_json::to_vec(payload)?,false)?;
        let deadline=Instant::now()+TIMEOUT;
        // A gateway may send an authenticated empty ACK before its actual report.
        // Never resend the request; bound both the number of frames and total time.
        for _ in 0..4{
            let f=receive_until(&mut self.tcp,self.version,&self.key,deadline)?;
            if f.command!=cmd{bail!("unexpected command")}
            if !f.payload.is_empty(){return Ok(f)}
        }
        bail!("empty response")
    }
    // A single CONTROL on a newly authenticated connection, no retransmission.
    // Independent device sequence numbers are safe here only because the fresh
    // session has never sent any other application command. Readback is separate.
    fn single_control(mut self,payload:&Value)->Result<()>{
        if self.seq!=3||self.last_peer.is_some(){bail!("control requires fresh session")}
        self.send(13,&serde_json::to_vec(payload)?,true)?;
        let reply=receive(&mut self.tcp,self.version,&self.key)?;
        if reply.command!=13{bail!("unexpected control acknowledgement")}
        if !reply.payload.is_empty(){
            let v:Value=serde_json::from_slice(strip_header(self.version,&reply.payload)?)?;
            if !v.is_object()||v.get("Error").is_some()||v.get("Err").is_some(){bail!("invalid control acknowledgement")}
            let expected=payload.get("cid").and_then(Value::as_str);
            for cid in [v.get("cid"),v.get("data").and_then(|d|d.get("cid"))].into_iter().flatten(){
                if cid.as_str()!=expected||expected.is_none(){bail!("incorrect acknowledgement identity")}
            }
        }
        Ok(())
    }
    #[cfg(test)]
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
fn strip_header(v:Version,bytes:&[u8])->Result<&[u8]>{
    let tag=if v==Version::V34{b"3.4"}else{b"3.5"};
    if bytes.starts_with(tag){
        if bytes.len()<15||bytes[3..15]!=[0;12]{bail!("invalid protocol header")}
        Ok(&bytes[15..])
    }else{Ok(bytes)}
}
fn parsed_dps(v:Version,bytes:&[u8],cid:Option<&str>)->Result<Value>{
    let bytes=strip_header(v,bytes)?;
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
    Ok(read_sample(address,version,key,cid)?.as_object().ok_or("invalid_status_reply")?.len())
}
pub(crate) fn read_sample(address:std::net::Ipv4Addr,version:&str,key:Zeroizing<[u8;16]>,cid:Option<&str>)->std::result::Result<Value,&'static str>{
    let version=match version{"3.4"=>Version::V34,"3.5"=>Version::V35,_=>return Err("unsupported_version")};
    let s=Session::connect(SocketAddr::V4(SocketAddrV4::new(address,6668)),version,key).map_err(|e|probe_error(&e,"connection_or_handshake_failed"))?;
    let r=s.single_probe(cid).map_err(|e|probe_error(&e,"query_failed"))?;
    let dps=parsed_dps(version,&r.payload,cid).map_err(|_|"invalid_status_reply")?;
    if dps.as_object().ok_or("invalid_status_reply")?.is_empty(){return Err("empty_status")}
    Ok(dps)
}
/// Read a fresh status followed by an explicit DP6 report request, never CONTROL.
pub(crate) fn read_sys_sample(address:std::net::Ipv4Addr,version:&str,key:Zeroizing<[u8;16]>,probe_phase:bool)->std::result::Result<Value,&'static str>{
    let v=match version{"3.4"=>Version::V34,"3.5"=>Version::V35,_=>return Err("unsupported_version")};
    let addr=SocketAddr::V4(SocketAddrV4::new(address,6668));
    let s=Session::connect(addr,v,key).map_err(|_|"connection_or_handshake_failed")?;
    read_sys_session(s,probe_phase)
}
fn read_sys_session(mut s:Session,probe_phase:bool)->std::result::Result<Value,&'static str>{
    let v=s.version;
    s.send(16,b"{}",false).map_err(|_|"query_failed")?;
    let deadline=Instant::now()+TIMEOUT;
    let mut first=None;let mut peer=None;
    for _ in 0..4{
        let f=receive_until(&mut s.tcp,v,&s.key,deadline).map_err(|_|"query_failed")?;
        if f.command!=16{return Err("unexpected_command")}
        if v==Version::V35&&peer.is_some_and(|x|f.sequence<=x){return Err("replayed_response")}
        peer=Some(f.sequence);
        if !f.payload.is_empty(){first=Some(f);break}
    }
    let first=first.ok_or("empty_status")?;
    let mut dp=parsed_dps(v,&first.payload,None).map_err(|_|"invalid_status_reply")?;
    if dp.get("6").and_then(crate::sampling::phase).is_some(){return Ok(dp)}
    dp.as_object_mut().ok_or("invalid_status_reply")?.remove("6");
    if !probe_phase{return Ok(dp)}
    let Some(relay)=dp.get("16").and_then(Value::as_bool)else{return Ok(dp)};
    if s.send(18,br#"{"dpId":[6]}"#,false).is_err(){return Ok(dp)}
    let deadline=Instant::now()+std::time::Duration::from_millis(1500);
    for _ in 0..8{
        let Ok(f)=receive_until(&mut s.tcp,v,&s.key,deadline)else{break};
        if v==Version::V35&&peer.is_some_and(|x|f.sequence<=x){break}
        peer=Some(f.sequence);
        if !matches!(f.command,8|18)||f.payload.is_empty(){continue}
        let Ok(report)=parsed_dps(v,&f.payload,None)else{continue};
        if report.get("16").is_some_and(|x|x.as_bool()!=Some(relay)){break}
        if let Some(raw)=report.get("6").filter(|x|crate::sampling::phase(x).is_some()){dp["6"]=raw.clone();break}
    }
    Ok(dp)
}
/// Diagnostic capture of authenticated scene reports, never sends CONTROL.
/// A report must carry the same explicit known CID in every identity field.
fn scene_report(v:Version,bytes:&[u8],known:&std::collections::BTreeSet<String>)->Option<(String,Value)>{
    let raw:Value=serde_json::from_slice(strip_header(v,bytes).ok()?).ok()?;
    let cid=raw.get("cid").or_else(||raw.get("data").and_then(|d|d.get("cid")))?.as_str()?;
    if !known.contains(cid){return None}
    let dp=parsed_dps(v,bytes,Some(cid)).ok()?;
    let dp=crate::scene_values::bounded(&dp);
    if dp.as_object()?.is_empty(){return None}Some((cid.to_owned(),dp))
}
pub(crate) fn capture_scene(address:std::net::Ipv4Addr,version:&str,key:Zeroizing<[u8;16]>,did:&str,known:&std::collections::BTreeSet<String>)->Result<Vec<Value>>{
    let v=match version{"3.4"=>Version::V34,"3.5"=>Version::V35,_=>bail!("unsupported version")};
    if known.is_empty()||known.len()>1000{bail!("invalid scene inventory")}
    let mut s=Session::connect(SocketAddr::V4(SocketAddrV4::new(address,6668)),v,key)?;
    s.send(9,&serde_json::to_vec(&json!({"gwId":did,"devId":did}))?,false)?;
    let end=Instant::now()+Duration::from_secs(12);let mut peer=None;let mut reports=vec![];
    for _ in 0..256{
        if Instant::now()>=end||reports.len()>=100{break}
        let f=match receive_until(&mut s.tcp,v,&s.key,end){
            Ok(f)=>f,
            Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e|matches!(e.kind(),std::io::ErrorKind::TimedOut|std::io::ErrorKind::WouldBlock))&&Instant::now()>=end=>break,
            Err(e)=>return Err(e)
        };
        if v==Version::V35&&peer.is_some_and(|p|f.sequence<=p){bail!("replayed scene frame")}
        peer=Some(f.sequence);
        if f.command!=8||f.payload.is_empty(){continue}
        if let Some((cid,dp))=scene_report(v,&f.payload,known){reports.push(json!({"cid":cid,"values":dp,"ts":jiff::Timestamp::now().as_second()}))}
    }
    Ok(reports)
}
fn parse_gateway(bytes:&[u8])->Result<std::collections::BTreeMap<String,bool>>{
    let val:Value=serde_json::from_slice(bytes)?;
    if !matches!(val.get("reqType").and_then(Value::as_str),Some("subdev_online_stat_query"|"subdev_online_stat_report")){bail!("invalid gateway response")}
    let mut out=std::collections::BTreeMap::new();
    for (key,online) in [("online",true),("offline",false)]{
        let list=val.get("data").and_then(|d|d.get(key)).and_then(Value::as_array).ok_or_else(||anyhow::anyhow!("missing gateway status"))?;
        if list.len()>1000{bail!("too many nodes")}
        for cid in list{
            let cid=cid.as_str().filter(|c|!c.is_empty()&&c.len()<=128&&c.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'|b':'))).ok_or_else(||anyhow::anyhow!("invalid child id"))?;
            if out.insert(cid.to_owned(),online).is_some_and(|prior|prior!=online){bail!("contradictory gateway status")}
        }
    }
    Ok(out)
}
pub(crate) fn read_gateway(address:std::net::Ipv4Addr,version:&str,key:Zeroizing<[u8;16]>)->std::result::Result<std::collections::BTreeMap<String,bool>,&'static str>{
    let v=match version{"3.4"=>Version::V34,"3.5"=>Version::V35,_=>return Err("unsupported_version")};
    let s=Session::connect(SocketAddr::V4(SocketAddrV4::new(address,6668)),v,key).map_err(|e|probe_error(&e,"connection_or_handshake_failed"))?;
    let frame=s.single_read_request(64,&json!({"reqType":"subdev_online_stat_query","data":{"cids":[]}})).map_err(|e|probe_error(&e,"gateway_query_failed"))?;
    let body=strip_header(v,&frame.payload).map_err(|_|"invalid_gateway_header")?;
    parse_gateway(body).map_err(|e|match e.to_string().as_str(){
        "invalid gateway response"=>"invalid_gateway_response_type",
        "missing gateway status"=>"missing_gateway_status",
        "contradictory gateway status"=>"contradictory_gateway_status",
        "invalid child id"=>"invalid_gateway_child_id",
        "too many nodes"=>"too_many_gateway_nodes",
        _=>"invalid_gateway_json",
    })
}
/// Fresh authenticated session per operation in the isolated control pilot.
pub struct TcpTransport { key:Zeroizing<[u8;16]>,version:Version,target:Target,last:Option<Value>,address:SocketAddr }
impl TcpTransport {
    /// Load the key only; physical connections are fresh for each operation.
    pub fn connect(db:&Storage,vault:&Vault,target:&Target)->Result<Self>{
        let encrypted:Vec<u8>=db.connection().query_row("SELECT local_key FROM devices WHERE id=?1 AND address=?2 AND version=?3",
            rusqlite::params![target.device_id(),target.address().to_string(),target.version()],|r|r.get(0))?;
        Self::from_encrypted(vault,target,&encrypted)
    }
    pub(crate) fn from_encrypted(vault:&Vault,target:&Target,encrypted:&[u8])->Result<Self>{
        let key=vault.local_key(encrypted)?;
        let version=match target.version(){"3.4"=>Version::V34,"3.5"=>Version::V35,_=>bail!("unsupported version")};
        Ok(Self{key,version,target:target.clone(),last:None,address:SocketAddr::V4(SocketAddrV4::new(target.address(),6668))})
    }
    fn session(&self)->Result<Session>{
        Session::connect(self.address,self.version,Zeroizing::new(*self.key))
    }
    pub(crate) fn last_readback(&self)->Option<&Value>{self.last.as_ref()}
}
impl Transport for TcpTransport{
    fn read(&mut self,target:&Target)->Result<Readback>{
        if target!=&self.target{bail!("target mismatch")}
        self.last=None;
        let r=self.session()?.single_probe(target.child_id())?;
        let dps=parsed_dps(self.version,&r.payload,target.child_id())?;
        self.last=Some(dps.clone());
        Ok(Readback{source:target.source().into(),dps})
    }
    fn write_once(&mut self,target:&Target,value:bool)->Result<()>{
        if target!=&self.target{bail!("target mismatch")}
        let ts=SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        self.last=None;
        self.session()?.single_control(&command(target.child_id(),target.dp(),value,ts))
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
    #[test]fn gateway_empty_ack_and_header(){
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
        let server=thread::spawn(move||{
            let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
            let q=receive_request(&mut s,Version::V35,&KEY);assert_eq!(q.command,64);
            reply(&mut s,Version::V35,&KEY,q.sequence,64,b"");
            let mut data=b"3.5".to_vec();data.extend([0;12]);data.extend(br#"{"reqType":"subdev_online_stat_report","data":{"online":["a"],"offline":[]}}"#);
            reply(&mut s,Version::V35,&KEY,q.sequence+1,64,&data);
        });
        let tcp=TcpStream::connect(addr).unwrap();
        let s=Session{tcp,version:Version::V35,key:Zeroizing::new(KEY),seq:3,last_peer:None,poisoned:false};
        let f=s.single_read_request(64,&json!({"reqType":"subdev_online_stat_query","data":{"cids":[]}})).unwrap();
        assert_eq!(parse_gateway(strip_header(Version::V35,&f.payload).unwrap()).unwrap()["a"],true);
        server.join().unwrap();
    }
    #[test]fn fresh_control_sends_once_and_accepts_authenticated_independent_ack(){
        for v in [Version::V34,Version::V35]{
            let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
            let server=thread::spawn(move||{
                let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
                let w=receive_request(&mut s,v,&KEY);assert_eq!(w.command,13);assert_eq!(w.sequence,3);
                let body:Value=serde_json::from_slice(&w.payload[15..]).unwrap();
                assert_eq!(body["data"]["dps"]["1"],true);
                reply(&mut s,v,&KEY,99,13,b"");
                let mut next=[0u8;1];assert_eq!(s.read(&mut next).unwrap(),0);
            });
            let tcp=TcpStream::connect(addr).unwrap();
            let s=Session{tcp,version:v,key:Zeroizing::new(KEY),seq:3,last_peer:None,poisoned:false};
            s.single_control(&command(None,"1",true,123)).unwrap();
            server.join().unwrap();
        }
    }
    fn simulated_handshake(s:&mut TcpStream,v:Version)->[u8;16]{
        let start=receive_request(s,v,&KEY);assert_eq!(start.command,3);
        let mut remote=[0u8;16];getrandom::getrandom(&mut remote).unwrap();
        let mac=hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,&KEY),&start.payload);
        let mut payload=remote.to_vec();payload.extend(mac.as_ref());reply(s,v,&KEY,0,4,&payload);
        let finish=receive_request(s,v,&KEY);assert_eq!(finish.command,5);
        hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256,&KEY),&remote,&finish.payload).unwrap();
        let mut session=[0;16];for i in 0..16{session[i]=remote[i]^start.payload[i]}
        if v==Version::V34{
            use aes::{Aes128,cipher::{BlockEncrypt,KeyInit,generic_array::GenericArray}};
            Aes128::new(GenericArray::from_slice(&KEY)).encrypt_block(GenericArray::from_mut_slice(&mut session));
        }else{
            use ring::aead;
            let k=aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM,&KEY).unwrap());
            let _tag=k.seal_in_place_separate_tag(aead::Nonce::assume_unique_for_key(start.payload[..12].try_into().unwrap()),aead::Aad::empty(),&mut session).unwrap();
        }
        session
    }
    #[test]fn authorized_control_over_three_fresh_tcp_sessions(){
        use crate::control::{authorize,execute,Command,Config,Network};
        use std::fs;
        for (v,zigbee,sys) in [(Version::V34,false,false),(Version::V34,false,true),(Version::V35,true,false)]{
            let dir=std::env::temp_dir().join(format!("tuya-control-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
            fs::create_dir(&dir).unwrap();
            let path=dir.join("db.sqlite");let db=rusqlite::Connection::open(&path).unwrap();
            db.execute_batch("PRAGMA user_version=22; CREATE TABLE admin(id INTEGER PRIMARY KEY,password TEXT); INSERT INTO admin VALUES(1,'test'); CREATE TABLE devices(id TEXT PRIMARY KEY,address TEXT,version TEXT,local_key BLOB,category TEXT,model TEXT,product TEXT,dps TEXT); CREATE TABLE zigbee_nodes(gateway_id TEXT,cid TEXT,category TEXT,product TEXT);").unwrap();
            let ver=if v==Version::V34{"3.4"}else{"3.5"};
            let (cat,model,product)=if zigbee{("wg2","","")}else if sys{("dlq","TO-Q-SYS-JWT","npz3qtdolailwnw3")}else{("dlq","TO-Q-SY1-JWT","jdj6ccklup7btq3a")};
            db.execute("INSERT INTO devices VALUES('test','192.0.2.4',?1,X'01',?2,?3,?4,?5)",rusqlite::params![ver,cat,model,product,r#"{"1":false,"16":false}"#]).unwrap();
            db.execute("INSERT INTO zigbee_nodes VALUES('test','child:1','kg','LnAjU2Xj3hTvIHQ1')",[]).unwrap();
            let storage=Storage::open(&path).unwrap();
            let mut cfg=Config{mobile_enabled:true,wifi_enabled:true,zigbee_enabled:true,..Default::default()};
            cfg.networks.push(Network::parse("192.0.2.0/24").unwrap());cfg.wifi_ids.insert("test".into());cfg.zigbee_ids.insert("test/child:1".into());
            let source=if zigbee{"zigbee:test/child:1"}else{"wifi:test"};
            let command=Command{source:source.into(),expected:false,value:true};
            let auth=authorize(&storage,"admin",&cfg,&command).unwrap().unwrap();
            let target=auth.target().clone();let dp=target.dp();
            let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
            let server=thread::spawn(move||{
                for step in 0..3{
                    let (mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
                    let session=simulated_handshake(&mut s,v);
                    let q=receive_request(&mut s,v,&session);
                    assert_eq!(q.sequence,3);
                    if step==1{
                        assert_eq!(q.command,13);
                        let body:Value=serde_json::from_slice(strip_header(v,&q.payload).unwrap()).unwrap();
                        assert_eq!(body["data"]["dps"][dp],true);
                        assert_eq!(body["data"]["dps"].as_object().unwrap().len(),1);
                        if zigbee{assert_eq!(body["cid"],"child:1");assert_eq!(body["data"]["cid"],"child:1")}
                        reply(&mut s,v,&session,77,13,b"{}");
                    }else{
                        assert_eq!(q.command,16);
                        assert_eq!(serde_json::from_slice::<Value>(&q.payload).unwrap(),if zigbee{json!({"cid":"child:1"})}else{json!({})});
                        let mut data=json!({"dps":{"108":"Remote_Mode","110":"Normal","11":false}});
                        data["dps"][dp]=json!(step==2);
                        if zigbee{data["cid"]=json!("child:1")}
                        reply(&mut s,v,&session,91,16,&serde_json::to_vec(&data).unwrap());
                    }
                    let mut extra=[0u8;1];assert_eq!(s.read(&mut extra).unwrap(),0);
                }
            });
            // Test-only address override; production always uses authorized IPv4 and port 6668.
            let mut transport=TcpTransport{key:Zeroizing::new(KEY),version:v,target,last:None,address:addr};
            assert_eq!(execute(&mut transport,auth,||Ok(true)),Ok(true));
            assert_eq!(transport.last_readback().unwrap()[dp],true);
            server.join().unwrap();
            drop(storage);drop(db);fs::remove_dir_all(dir).unwrap();
        }
    }
    #[test]fn sys_phase_report_is_fresh_and_bound_to_relay_state(){
        use base64ct::{Base64,Encoding};
        for v in [Version::V34,Version::V35]{
            for changed in [false,true]{
                let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
                let raw=Base64::encode_string(&[0x08,0xfc,0,0x04,0xe2,0,0x01,0x1c]);let phase=raw.clone();
                let server=thread::spawn(move||{
                    let(mut tcp,_)=listener.accept().unwrap();tcp.set_read_timeout(Some(TIMEOUT)).unwrap();
                    let session=simulated_handshake(&mut tcp,v);
                    let q=receive_request(&mut tcp,v,&session);assert_eq!(q.command,16);
                    reply(&mut tcp,v,&session,50,16,b"");
                    reply(&mut tcp,v,&session,51,16,br#"{"dps":{"16":true,"1":100}}"#);
                    let q=receive_request(&mut tcp,v,&session);assert_eq!(q.command,18);
                    assert_eq!(serde_json::from_slice::<Value>(&q.payload).unwrap(),json!({"dpId":[6]}));
                    reply(&mut tcp,v,&session,52,18,b"");
                    let report=json!({"dps":{"16":!changed,"6":phase}});
                    reply(&mut tcp,v,&session,53,8,&serde_json::to_vec(&report).unwrap());
                });
                let s=Session::connect(addr,v,Zeroizing::new(KEY)).unwrap();
                let got=read_sys_session(s,true).unwrap();
                assert_eq!(got["16"],true);
                if changed{assert!(got.get("6").is_none())}else{assert_eq!(got["6"],raw)}
                server.join().unwrap();
            }
        }
    }
    #[test]fn sys_without_optional_probe_keeps_status_and_accepts_direct_phase(){
        use base64ct::{Base64,Encoding};
        for v in [Version::V34,Version::V35]{
            for direct in [false,true]{
                let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
                let raw=Base64::encode_string(&[0x08,0xfc,0,0x04,0xe2,0,0x01,0x1c]);let phase=raw.clone();
                let server=thread::spawn(move||{
                    let(mut tcp,_)=listener.accept().unwrap();tcp.set_read_timeout(Some(TIMEOUT)).unwrap();
                    let session=simulated_handshake(&mut tcp,v);
                    assert_eq!(receive_request(&mut tcp,v,&session).command,16);
                    let mut body=json!({"dps":{"16":true,"1":100}});
                    if direct{body["dps"]["6"]=json!(phase);}
                    reply(&mut tcp,v,&session,50,16,&serde_json::to_vec(&body).unwrap());
                    let mut extra=[0u8;1];
                    assert_eq!(std::io::Read::read(&mut tcp,&mut extra).unwrap(),0,"must not send optional request");
                });
                let s=Session::connect(addr,v,Zeroizing::new(KEY)).unwrap();
                let got=read_sys_session(s,false).unwrap();
                assert_eq!(got["16"],true);
                if direct{assert_eq!(got["6"],raw)}else{assert!(got.get("6").is_none())}
                server.join().unwrap();
            }
        }
    }
    #[test]fn scene_report_rejects_wrong_conflicting_and_nested_values(){
        let known=std::collections::BTreeSet::from(["child:1".into()]);
        let good=br#"{"cid":"child:1","data":{"cid":"child:1","dps":{"1":"click","2":{"secret":"x"}}}}"#;
        let (cid,dp)=scene_report(Version::V35,good,&known).unwrap();assert_eq!(cid,"child:1");assert_eq!(dp,json!({"1":"click"}));
        for raw in [br#"{"cid":"child:2","dps":{"1":true}}"#.as_slice(),br#"{"cid":"child:1","data":{"cid":"child:2","dps":{"1":true}}}"#,br#"{"dps":{"1":true}}"#,br#"{"cid":"child:1","dps":{"1":true},"data":{"dps":{"1":false}}}"#]{assert!(scene_report(Version::V35,raw,&known).is_none());}
    }
    #[test]fn gateway_reply_validation(){
        let g=parse_gateway(br#"{"reqType":"subdev_online_stat_query","data":{"online":["a","b:c"],"offline":["d"]}}"#).unwrap();
        assert_eq!(g.len(),3);assert_eq!(g["a"],true);assert_eq!(g["d"],false);
        assert!(parse_gateway(br#"{"reqType":"subdev_online_stat_report","data":{"online":["a"],"offline":["a"]}}"#).is_err());
        assert!(parse_gateway(br#"{"reqType":"wrong","data":{"online":[],"offline":[]}}"#).is_err());
        assert!(parse_gateway(br#"{"reqType":"subdev_online_stat_report","data":{"online":["a/b"],"offline":[]}}"#).is_err());
        assert!(parse_gateway(br#"{"reqType":"subdev_online_stat_report","data":{"online":[]}}"#).is_err());
    }
    #[test]fn reject_wrong_child_and_ambiguous(){
        assert!(parsed_dps(Version::V35,br#"{"dps":{"1":true}}"#,Some("child")).is_err());
        assert!(parsed_dps(Version::V35,br#"{"cid":"child","data":{"cid":"other","dps":{"1":true}}}"#,Some("child")).is_err());
        assert!(parsed_dps(Version::V35,br#"{"dps":{"1":true},"data":{"dps":{"1":false}}}"#,None).is_err());
        assert!(parsed_dps(Version::V35,br#"{"cid":"child","dps":{"1":true}}"#,None).is_err());
    }
}
