//! Read-only Hikvision-family SADP discovery adapter. Only inquiry is sent.
//! No SDK loading, login, activation, configuration, reset or raw packet logging.
use super::{allowed,Network,Value,json};
use std::{collections::BTreeMap,net::{Ipv4Addr,SocketAddr,UdpSocket},time::{Duration,Instant}};
const GROUP:Ipv4Addr=Ipv4Addr::new(239,255,255,250);
const PORT:u16=37020;
const MAX:usize=8192;
fn field<'a,'i>(root:roxmltree::Node<'a,'i>,name:&str)->Option<&'a str>{
    let mut nodes=root.children().filter(|n|n.has_tag_name(name));
    let n=nodes.next()?;
    if nodes.next().is_some()||n.children().any(|c|c.is_element()){return None}
    n.text().map(str::trim)
}
fn bounded(s:&str,max:usize)->Option<&str>{
    (!s.is_empty()&&s.len()<=max&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b" -_./()".contains(&b))).then_some(s)
}
fn mac(s:&str)->Option<String>{
    let normalized=s.replace('-',":").to_ascii_lowercase();
    let parts:Vec<_>=normalized.split(':').collect();
    if parts.len()!=6||parts.iter().any(|p|p.len()!=2){return None}
    let bytes=parts.iter().map(|p|u8::from_str_radix(p,16)).collect::<Result<Vec<_>,_>>().ok()?;
    if bytes[0]&1!=0||bytes.iter().all(|b|*b==0){return None}
    Some(normalized)
}
fn kind(model:&str,channels:u32)->&'static str{
    let m=model.to_ascii_uppercase();
    if ["DS-2CD","DS-2DE","DS-2DF","DS-2TD","DS-2PT","IPC-","HWI-","HWP-","DS-I"].iter().any(|p|m.starts_with(p)){"ipc"}
    else if channels>1&&["DS-7","DS-8","DS-9","DS-N","IDS-7","IDS-9","NVR-","DVR-","HWN-"].iter().any(|p|m.starts_with(p)){"recorder"}
    else if m.starts_with("DS-K"){"intercom_or_access"}
    else{"unknown"}
}
fn parse(raw:&[u8],ip:Ipv4Addr,id:&str)->Option<Value>{
    if raw.len()>MAX{return None}
    let doc=roxmltree::Document::parse_with_options(std::str::from_utf8(raw).ok()?,roxmltree::ParsingOptions{allow_dtd:false,nodes_limit:512,..Default::default()}).ok()?;
    let root=doc.root_element();
    if !root.has_tag_name("ProbeMatch")||field(root,"Types")? != "inquiry"||!field(root,"Uuid")?.eq_ignore_ascii_case(id){return None}
    if field(root,"IPv4Address")?.parse::<Ipv4Addr>().ok()?!=ip{return None}
    let model=bounded(field(root,"DeviceDescription")?,96)?;
    let port=|key|field(root,key).and_then(|s|s.parse::<u16>().ok()).filter(|p|*p>0);
    let channels=|key|field(root,key).and_then(|s|s.parse::<u16>().ok()).unwrap_or(0).min(1024);
    let analog=channels("AnalogChannelNum");let digital=channels("DigitalChannelNum");
    let device_kind=kind(model,u32::from(analog)+u32::from(digital));
    let address=mac(field(root,"MAC")?)?;
    // DeviceSN, password reset metadata, salt, and raw XML are deliberately not projected.
    Some(json!({"address":ip.to_string(),"protocol":"sadp","sadp":true,"vendor":"Hikvision-family",
        "model":model,"device_kind":device_kind,"mac":address,"sdk_port":port("CommandPort"),
        "sadp_http_port":port("HttpPort"),"analog_channels":analog,"digital_channels":digital,"verified":false}))
}
pub(super) fn discover(nets:&[Network])->anyhow::Result<Vec<Value>>{
    let mut bytes=[0u8;16];getrandom::getrandom(&mut bytes).map_err(|_|anyhow::anyhow!("random unavailable"))?;
    bytes[6]=(bytes[6]&15)|64;bytes[8]=(bytes[8]&63)|128;
    let h=hex::encode_upper(bytes);let id=format!("{}-{}-{}-{}-{}",&h[..8],&h[8..12],&h[12..16],&h[16..20],&h[20..]);
    // Some devices reply to the group, not the ephemeral request port.
    // If the port is busy, report adapter unavailable instead of replacing another listener.
    let socket=UdpSocket::bind((Ipv4Addr::UNSPECIFIED,PORT))?;
    socket.join_multicast_v4(&GROUP,&Ipv4Addr::UNSPECIFIED)?;
    socket.set_multicast_ttl_v4(1)?;
    let query=format!(r#"<?xml version="1.0" encoding="utf-8"?><Probe><Uuid>{id}</Uuid><Types>inquiry</Types></Probe>"#);
    socket.send_to(query.as_bytes(),(GROUP,PORT))?;
    let end=Instant::now()+Duration::from_secs(4);let mut buf=[0u8;MAX+1];let mut rows=BTreeMap::new();
    for _ in 0..256{
        let left=end.saturating_duration_since(Instant::now());if left.is_zero(){break}
        socket.set_read_timeout(Some(left))?;
        let(n,src)=match socket.recv_from(&mut buf){Ok(v)=>v,Err(e) if matches!(e.kind(),std::io::ErrorKind::WouldBlock|std::io::ErrorKind::TimedOut)=>break,Err(e)=>return Err(e.into())};
        let SocketAddr::V4(src)=src else{continue};let ip=*src.ip();
        if src.port()!=PORT||!allowed(ip,nets){continue}
        if let Some(row)=parse(&buf[..n],ip,&id){rows.entry(ip).or_insert(row);}
        if rows.len()>=128{break}
    }
    Ok(rows.into_values().collect())
}
#[cfg(test)]
mod tests{
    use super::*;
    fn fixture(model:&str)->String{format!("<ProbeMatch><Uuid>TEST</Uuid><Types>inquiry</Types><IPv4Address>192.168.1.2</IPv4Address><DeviceDescription>{model}</DeviceDescription><MAC>02-11-22-33-44-55</MAC><CommandPort>8000</CommandPort><HttpPort>80</HttpPort><DigitalChannelNum>8</DigitalChannelNum><DeviceSN>private</DeviceSN><Salt>private</Salt></ProbeMatch>")}
    #[test]fn video_and_other_classification(){
        let ip="192.168.1.2".parse().unwrap();
        for (model,kind) in [("DS-2CD-Test","ipc"),("IPC-Test","ipc"),("DS-N3-Test","recorder"),("DS-KB-Test","intercom_or_access"),("unknown","unknown")]{
            let v=parse(fixture(model).as_bytes(),ip,"TEST").unwrap();assert_eq!(v["device_kind"],kind);assert_eq!(v["sdk_port"],8000);assert_eq!(v["verified"],false);assert!(!v.to_string().contains("private"));
        }
    }
    #[test]fn reject_unrelated_malformed_or_spoofed(){
        let ip="192.168.1.2".parse().unwrap();let f=fixture("DS-2CD-Test");
        assert!(parse(f.as_bytes(),ip,"different").is_none());
        assert!(parse(f.as_bytes(),"192.168.1.3".parse().unwrap(),"TEST").is_none());
        assert!(parse(f.replace("inquiry","update").as_bytes(),ip,"TEST").is_none());
        assert!(parse(f.replace("<Uuid>TEST</Uuid>","<Uuid>TEST</Uuid><Uuid>TEST</Uuid>").as_bytes(),ip,"TEST").is_none());
        assert!(parse(format!("<!DOCTYPE ProbeMatch []>{f}").as_bytes(),ip,"TEST").is_none());
        assert!(parse(&vec![b'x';MAX+1],ip,"TEST").is_none());
        assert!(parse(f.replace("02-11-22-33-44-55","ff-ff-ff-ff-ff-ff").as_bytes(),ip,"TEST").is_none());
    }
}
