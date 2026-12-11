//! Passive Tuya advertisements are untrusted address hints, never credentials.
//! Recovery accepts a candidate only after an authenticated read with the existing key.
use anyhow::{Result,bail};
use crate::{control::Network,storage::Storage,tuya_tcp::read_sample,tuya_wire::{self as wire,Version},vault::Vault};
use rusqlite::{Connection,OptionalExtension,params};
use serde_json::Value;
use std::{collections::BTreeMap,net::{UdpSocket,SocketAddr,Ipv4Addr},time::{Instant,Duration}};
const UDP_KEY:[u8;16]=[0x6c,0x1e,0xc8,0xe2,0xbb,0x9b,0xb5,0x9a,0xb5,0x0b,0x0d,0xaf,0x64,0x9b,0x41,0x0a];
#[derive(Clone,Debug,PartialEq,Eq)]
struct Candidate{id:String,address:Ipv4Addr,version:String,product:String}
fn word(v:&[u8])->Result<u32>{Ok(u32::from_be_bytes(v.try_into()?))}
// IEEE CRC-32: a compile-time table avoids eight bit steps per incoming byte.
const fn crc32_table()->[u32;256]{
    let mut table=[0u32;256];let mut i=0;
    while i<256{let mut crc=i as u32;let mut j=0;while j<8{crc=(crc>>1)^(0xedb88320u32&0u32.wrapping_sub(crc&1));j+=1;}table[i]=crc;i+=1;}
    table
}
const CRC32_TABLE:[u32;256]=crc32_table();
fn crc32(bytes:&[u8])->u32{
    let mut crc=!0u32;for &b in bytes{crc=(crc>>8)^CRC32_TABLE[((crc^b as u32)&255) as usize];}!crc
}
fn parse(data:&[u8],sender:Ipv4Addr,networks:&[Network])->Result<Candidate>{
    if data.len()<4||data.len()>1500||!networks.iter().any(|n|n.contains(sender)){bail!("invalid advertisement")}
    let mut bytes=match word(&data[..4])?{
        0x6699=>{
            let f=wire::decode(Version::V35,&UDP_KEY,data,false)?;
            if !matches!(f.command,0|19|35){bail!("not discovery")}
            let p=f.payload;if p.starts_with(&[0,0,0,0]){p[4..].to_vec()}else{p}
        }
        0x55aa=>{
            if data.len()<28||word(&data[12..16])? as usize!=data.len()-16||word(&data[data.len()-4..])?!=0xaa55{bail!("invalid advertisement framing")}
            let end=data.len()-8;if crc32(&data[..end])!=word(&data[end..end+4])?{bail!("invalid advertisement checksum")}
            if !matches!(word(&data[8..12])?,0|19|35){bail!("not discovery")}
            let p=&data[20..end];if p.starts_with(b"{"){p.to_vec()}else{wire::decrypt34(&UDP_KEY,p)?}
        }
        _=>wire::decrypt34(&UDP_KEY,data)?,
    };
    while bytes.last()==Some(&0){bytes.pop();}
    let value:Value=serde_json::from_slice(&bytes)?;
    let valid=|s:&str|!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'));
    let id=value.get("gwId").or_else(||value.get("id")).and_then(Value::as_str).filter(|s|valid(s)).ok_or_else(||anyhow::anyhow!("missing identity"))?;
    let address:Ipv4Addr=value.get("ip").and_then(Value::as_str).ok_or_else(||anyhow::anyhow!("missing address"))?.parse()?;
    if address!=sender{bail!("advertisement source mismatch")}
    let version=match value.get("version").and_then(Value::as_str){Some(v@("3.4"|"3.5"))=>v,_=>bail!("unsupported version")};
    let product=value.get("productKey").and_then(Value::as_str).filter(|s|valid(s)).ok_or_else(||anyhow::anyhow!("missing product"))?;
    Ok(Candidate{id:id.into(),address,version:version.into(),product:product.into()})
}
pub(crate) struct Discovery{ sockets:Vec<UdpSocket>, attempted:BTreeMap<String,Instant> }
impl Discovery{
    pub fn open()->Result<Self>{
        let mut sockets=Vec::new();
        // No broadcast or active scan; bind passive sockets exclusively.
        for port in [6666,6667,7000]{
            let s=UdpSocket::bind(("0.0.0.0",port))?;s.set_nonblocking(true)?;sockets.push(s);
        }
        Ok(Self{sockets,attempted:BTreeMap::new()})
    }
    pub fn recover(&mut self,db:&Storage,writer:&mut Connection,vault:&Vault,networks:&[Network])->Result<bool>{
        let now=Instant::now();
        self.attempted.retain(|_,t|now.saturating_duration_since(*t)<Duration::from_secs(120));
        let mut buf=[0u8;1501];
        for s in &self.sockets{
            for _ in 0..16{
                let (n,ip)=match s.recv_from(&mut buf){
                    Ok((n,SocketAddr::V4(ip)))=>(n,*ip.ip()),
                    Ok(_)=>continue,
                    Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>break,
                    Err(e)=>return Err(e.into())
                };
                let Ok(c)=parse(&buf[..n],ip,networks)else{continue};
                if self.attempted.contains_key(&c.id){continue}
                // Do not probe unknown devices or an address assigned to another configured device.
                let row:Option<(Option<String>,Vec<u8>)>=db.connection().query_row(
                    "SELECT address,local_key FROM devices WHERE id=?1 AND product=?2 AND version=?3 AND connection='offline' AND COALESCE(category,'')!='wg2' AND local_key IS NOT NULL AND COALESCE(address,'')!=?4 AND NOT EXISTS(SELECT 1 FROM devices x WHERE x.id!=?1 AND x.address=?4)",
                    params![c.id,c.product,c.version,c.address.to_string()],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
                let Some((old,encrypted))=row else{continue};
                self.attempted.insert(c.id.clone(),now);
                let Ok(key)=vault.local_key(&encrypted)else{continue};
                if read_sample(c.address,&c.version,key,None).is_err(){return Ok(false)}
                let changed=replace_address(writer,&c,old.as_deref(),&encrypted)?;
                return Ok(changed);
            }
        }
        Ok(false)
    }
}
/// Passive scan only. Advertisements are untrusted; do not register devices.
pub(crate) fn scan(networks:&[Network])->Result<Vec<Value>>{
    let sockets=Discovery::open()?.sockets;
    let end=Instant::now()+Duration::from_secs(8);let mut result=BTreeMap::new();let mut conflicts=std::collections::BTreeSet::new();
    let mut buf=[0u8;1501];
    while Instant::now()<end{
        for s in &sockets{
            for _ in 0..16{
                let (n,ip)=match s.recv_from(&mut buf){
                    Ok((n,SocketAddr::V4(ip)))=>(n,*ip.ip()),
                    Ok(_)=>continue,
                    Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>break,
                    Err(e)=>return Err(e.into())
                };
                let Ok(c)=parse(&buf[..n],ip,networks)else{continue};
                if result.len()>=256||conflicts.contains(&c.id){continue}
                if result.get(&c.id).is_some_and(|old:&Candidate|old!=&c){result.remove(&c.id);if conflicts.len()<256{conflicts.insert(c.id);}continue}
                result.insert(c.id.clone(),c);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(result.into_values().map(|c|serde_json::json!({"id":c.id,"address":c.address.to_string(),"version":c.version,"product":c.product,"verified":false})).collect())
}
fn replace_address(c:&mut Connection,candidate:&Candidate,old:Option<&str>,encrypted:&[u8])->Result<bool>{
    let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let n=tx.execute("UPDATE devices SET address=?1 WHERE id=?2 AND address IS ?3 AND local_key=?4 AND product=?5 AND version=?6 AND connection='offline' AND COALESCE(category,'')!='wg2' AND NOT EXISTS(SELECT 1 FROM devices x WHERE x.id!=?2 AND x.address=?1)",params![candidate.address.to_string(),candidate.id,old,encrypted,candidate.product,candidate.version])?;
    tx.commit()?;Ok(n==1)
}
#[cfg(test)]mod tests{
    use super::*;use serde_json::json;
    #[test]fn discovery_packet_and_compare_swap(){
        assert_eq!(crc32(b"123456789"),0xcbf43926);
        let ip="192.0.2.4".parse().unwrap();let net=[Network::parse("192.0.2.0/24").unwrap()];
        let p=serde_json::to_vec(&json!({"gwId":"test","ip":"192.0.2.4","version":"3.5","productKey":"product"})).unwrap();
        let f=wire::Frame{sequence:1,command:19,retcode:None,payload:p};
        let packet=wire::encode(Version::V35,&UDP_KEY,&f).unwrap();let c=parse(&packet,ip,&net).unwrap();
        assert!(parse(&packet,"192.0.2.5".parse().unwrap(),&net).is_err());
        let mut bad=packet;bad[32]^=1;assert!(parse(&bad,ip,&net).is_err());
        let mut db=Connection::open_in_memory().unwrap();db.execute_batch("CREATE TABLE devices(id TEXT PRIMARY KEY,address TEXT,local_key BLOB,product TEXT,version TEXT,connection TEXT,category TEXT); INSERT INTO devices VALUES('test','192.0.2.3',X'01','product','3.5','offline','dlq');").unwrap();
        assert!(!replace_address(&mut db,&c,Some("192.0.2.3"),&[2]).unwrap());
        assert!(replace_address(&mut db,&c,Some("192.0.2.3"),&[1]).unwrap());
        assert!(!replace_address(&mut db,&c,Some("192.0.2.3"),&[1]).unwrap());
    }
}
