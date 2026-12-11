//! Bounded, read-only ONVIF WS-Discovery. Advertisements are never trusted as
//! endpoints: only the source IPv4 is returned and no follow-up is automatic.
use crate::control::Network;
use serde_json::{json,Value};
use std::{collections::BTreeMap,net::{Ipv4Addr,SocketAddr,UdpSocket},sync::Mutex,time::{Duration,Instant}};
const SOAP:&str="http://www.w3.org/2003/05/soap-envelope";
const ADDRESS:&str="http://schemas.xmlsoap.org/ws/2004/08/addressing";
const DISCOVERY:&str="http://schemas.xmlsoap.org/ws/2005/04/discovery";
const DEVICE:&str="http://www.onvif.org/ver10/network/wsdl";
const MAX_PACKET:usize=16384;
static SCAN:Mutex<Option<Instant>>=Mutex::new(None);
pub(crate) enum ScanError{Disabled,Config,Busy,Unavailable}
fn allowed(ip:Ipv4Addr,nets:&[Network])->bool{ip.is_private()&&nets.iter().any(|n|n.contains(ip))}
fn query(id:&str)->String{format!(r#"<s:Envelope xmlns:s="{SOAP}" xmlns:a="{ADDRESS}" xmlns:d="{DISCOVERY}" xmlns:n="{DEVICE}"><s:Header><a:MessageID>{id}</a:MessageID><a:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</a:To><a:Action>{DISCOVERY}/Probe</a:Action></s:Header><s:Body><d:Probe><d:Types>n:NetworkVideoTransmitter</d:Types></d:Probe></s:Body></s:Envelope>"#)}
fn child<'a,'i>(n:roxmltree::Node<'a,'i>,ns:&str,name:&str)->Option<roxmltree::Node<'a,'i>>{
    let mut matches=n.children().filter(|c|c.has_tag_name((ns,name)));
    let node=matches.next()?;if matches.next().is_some(){return None}Some(node)
}
fn response(packet:&[u8],id:&str)->bool{
    if packet.len()>MAX_PACKET{return false}
    let Ok(raw)=std::str::from_utf8(packet)else{return false};
    let Ok(doc)=roxmltree::Document::parse_with_options(raw,roxmltree::ParsingOptions{allow_dtd:false,nodes_limit:512,..Default::default()})else{return false};
    let root=doc.root_element();if !root.has_tag_name((SOAP,"Envelope")){return false}
    let Some(header)=child(root,SOAP,"Header")else{return false};
    let Some(relates)=child(header,ADDRESS,"RelatesTo")else{return false};
    if relates.children().any(|n|n.is_element())||relates.text().map(str::trim)!=Some(id){return false}
    let Some(action)=child(header,ADDRESS,"Action")else{return false};
    if action.children().any(|n|n.is_element())||action.text().map(str::trim)!=Some("http://schemas.xmlsoap.org/ws/2005/04/discovery/ProbeMatches"){return false}
    let Some(body)=child(root,SOAP,"Body")else{return false};
    let Some(matches)=child(body,DISCOVERY,"ProbeMatches")else{return false};
    matches.children().filter(|n|n.has_tag_name((DISCOVERY,"ProbeMatch"))).any(|n|{
        let Some(types)=child(n,DISCOVERY,"Types")else{return false};
        if types.children().any(|n|n.is_element()){return false}
        types.text().unwrap_or("").split_whitespace().any(|q|{
            let Some((prefix,name))=q.split_once(':')else{return false};
            name=="NetworkVideoTransmitter"&&types.lookup_namespace_uri(Some(prefix))==Some(DEVICE)
        })
    })
}
// Only use advertised endpoints bound to the exact reply source. No redirects or credentials.
fn advertised_port(packet:&[u8],ip:Ipv4Addr)->Option<u16>{
    let doc=roxmltree::Document::parse_with_options(std::str::from_utf8(packet).ok()?,roxmltree::ParsingOptions{allow_dtd:false,nodes_limit:512,..Default::default()}).ok()?;
    doc.descendants().filter(|n|n.has_tag_name((DISCOVERY,"XAddrs"))).filter_map(|n|n.text()).flat_map(str::split_whitespace).filter_map(|s|{
        let u=reqwest::Url::parse(s).ok()?;
        if u.scheme()!="http"||u.host_str()!=Some(ip.to_string().as_str())||!u.username().is_empty()||u.password().is_some()||u.query().is_some()||u.fragment().is_some()||u.path()!="/onvif/device_service"{return None}
        u.port_or_known_default().filter(|p|*p!=0)
    }).next()
}
pub(crate) fn scan(production:bool)->Result<Value,ScanError>{
    if !production{return Err(ScanError::Disabled)}
    let raw=std::env::var("TUYA_NETWORKS").map_err(|_|ScanError::Config)?;
    let nets=raw.split(',').filter(|s|!s.trim().is_empty()).map(|s|Network::parse(s.trim()).ok_or(ScanError::Config)).collect::<Result<Vec<_>,_>>()?;
    if nets.is_empty(){return Err(ScanError::Config)}
    let mut guard=SCAN.try_lock().map_err(|_|ScanError::Busy)?;
    if guard.is_some_and(|t|t.elapsed()<Duration::from_secs(10)){return Err(ScanError::Busy)}
    *guard=Some(Instant::now());
    let res=discover(&nets).map_err(|_|ScanError::Unavailable);
    *guard=Some(Instant::now());
    res.map(|devices|json!({"devices":devices,"verified":false,"read_only":true}))
}
fn discover(nets:&[Network])->anyhow::Result<Vec<Value>>{
    let mut random=[0u8;16];getrandom::getrandom(&mut random).map_err(|_|anyhow::anyhow!("random unavailable"))?;
    random[6]=(random[6]&0x0f)|0x40;random[8]=(random[8]&0x3f)|0x80;
    let h=hex::encode(random);
    let id=format!("urn:uuid:{}-{}-{}-{}-{}",&h[..8],&h[8..12],&h[12..16],&h[16..20],&h[20..]);
    let socket=UdpSocket::bind("0.0.0.0:0")?;socket.set_multicast_ttl_v4(1)?;
    socket.send_to(query(&id).as_bytes(),("239.255.255.250",3702))?;
    let end=Instant::now()+Duration::from_secs(5);
    let mut buf=[0;MAX_PACKET+1];let mut found=BTreeMap::new();
    for _ in 0..256{
        let left=end.saturating_duration_since(Instant::now());if left.is_zero(){break}
        socket.set_read_timeout(Some(left))?;
        let (n,src)=match socket.recv_from(&mut buf){Ok(v)=>v,Err(e) if matches!(e.kind(),std::io::ErrorKind::WouldBlock|std::io::ErrorKind::TimedOut)=>break,Err(e)=>return Err(e.into())};
        let SocketAddr::V4(src)=src else{continue};let ip=*src.ip();
        if allowed(ip,nets)&&response(&buf[..n],&id){let port=advertised_port(&buf[..n],ip);found.entry(ip).and_modify(|p|{if port.is_some(){*p=port}}).or_insert(port);}
        if found.len()>=128{break}
    }
    Ok(found.into_iter().map(|(ip,port)|json!({"address":ip.to_string(),"onvif_port":port,"protocol":"onvif","verified":false})).collect())
}
#[cfg(test)]
mod tests{
    use super::*;
    fn fixture(id:&str)->String{format!(r#"<s:Envelope xmlns:s="{SOAP}" xmlns:a="{ADDRESS}" xmlns:d="{DISCOVERY}" xmlns:n="{DEVICE}"><s:Header><a:RelatesTo>{id}</a:RelatesTo><a:Action>{DISCOVERY}/ProbeMatches</a:Action></s:Header><s:Body><d:ProbeMatches><d:ProbeMatch><d:Types>n:NetworkVideoTransmitter</d:Types><d:XAddrs>http://127.0.0.1/evil</d:XAddrs></d:ProbeMatch></d:ProbeMatches></s:Body></s:Envelope>"#)}
    #[test]fn correlated_namespace_match(){let f=fixture("urn:uuid:test");assert!(response(f.as_bytes(),"urn:uuid:test"));assert!(!response(f.as_bytes(),"other"));assert!(!response(f.replace(DEVICE,"urn:fake").as_bytes(),"urn:uuid:test"));assert!(!response(f.replace("ProbeMatches","Other").as_bytes(),"urn:uuid:test"));assert!(!response(f.replace("NetworkVideoTransmitter","Device").as_bytes(),"urn:uuid:test"));}
    #[test]fn advertised_port_is_bound_to_source(){
        let ip="10.10.10.3".parse().unwrap();let f=fixture("x");
        let valid=f.replace("http://127.0.0.1/evil","http://10.10.10.3:8899/onvif/device_service");
        assert_eq!(advertised_port(valid.as_bytes(),ip),Some(8899));
        assert_eq!(advertised_port(f.as_bytes(),ip),None);
        assert_eq!(advertised_port(valid.replace(":8899",":8899@10.10.10.3:80").as_bytes(),ip),None);
    }
    #[test]fn malformed_and_bounded(){assert!(!response(b"<bad>","x"));assert!(!response(&vec![b'a';MAX_PACKET+1],"x"));let f=fixture("x");assert!(!response(format!("<!DOCTYPE s:Envelope []>{f}").as_bytes(),"x"));assert!(!response(f.replace("<a:RelatesTo>x</a:RelatesTo>","<a:RelatesTo>x</a:RelatesTo><a:RelatesTo>x</a:RelatesTo>").as_bytes(),"x"));}
    #[test]fn private_allowlist(){let n=[Network::parse("10.10.10.0/24").unwrap()];assert!(allowed("10.10.10.3".parse().unwrap(),&n));for ip in ["10.10.11.3","10.10.10.255","127.0.0.1","8.8.8.8"]{assert!(!allowed(ip.parse().unwrap(),&n))}assert!(matches!(scan(false),Err(ScanError::Disabled)));}
}

