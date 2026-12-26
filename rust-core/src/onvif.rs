//! Bounded, read-only ONVIF WS-Discovery. Advertisements are never trusted as
//! endpoints: only the source IPv4 is returned and no follow-up is automatic.
#[path="onvif_mdns.rs"]mod mdns;
#[path="onvif_lan.rs"]mod lan;
#[path="onvif_sadp.rs"]mod sadp;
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
const CAMERA_ST:&str="urn:schemas-upnp-org:device:DigitalSecurityCamera:1";
fn ssdp_reply(packet:&[u8],ip:Ipv4Addr)->Option<u16>{
 if packet.len()>8192{return None}
 let raw=std::str::from_utf8(packet).ok()?;
 let mut lines=raw.split("\r\n");if lines.next()?!="HTTP/1.1 200 OK"{return None}
 let mut st=None;let mut location=None;
 for line in lines.take(64){if line.is_empty(){break}let (k,v)=line.split_once(':')?;let v=v.trim();
  if k.eq_ignore_ascii_case("ST"){if st.replace(v).is_some(){return None}}
  if k.eq_ignore_ascii_case("LOCATION"){if location.replace(v).is_some(){return None}}
 }
 if !st?.eq_ignore_ascii_case(CAMERA_ST){return None}
 let u=reqwest::Url::parse(location?).ok()?;
 if u.scheme()!="http"||u.host_str()!=Some(ip.to_string().as_str())||!u.username().is_empty()||u.password().is_some(){return None}
 // Only expose an address and port hint. Never fetch the untrusted URL.
 u.port_or_known_default().filter(|x|*x!=0)
}
fn discover_ssdp(nets:&[Network])->anyhow::Result<Vec<Value>>{
 let socket=UdpSocket::bind("0.0.0.0:0")?;socket.set_multicast_ttl_v4(1)?;
 let req=format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {CAMERA_ST}\r\n\r\n");
 socket.send_to(req.as_bytes(),("239.255.255.250",1900))?;
 let end=Instant::now()+Duration::from_secs(4);let mut buf=[0u8;8193];let mut rows=BTreeMap::new();
 for _ in 0..128{
  let left=end.saturating_duration_since(Instant::now());if left.is_zero(){break}socket.set_read_timeout(Some(left))?;
  let(n,src)=match socket.recv_from(&mut buf){Ok(x)=>x,Err(e) if matches!(e.kind(),std::io::ErrorKind::WouldBlock|std::io::ErrorKind::TimedOut)=>break,Err(e)=>return Err(e.into())};
  let SocketAddr::V4(src)=src else{continue};let ip=*src.ip();if !allowed(ip,nets){continue}
  if let Some(p)=ssdp_reply(&buf[..n],ip){rows.insert(ip,p);}
 }
 Ok(rows.into_iter().map(|(ip,port)|json!({"address":ip.to_string(),"http_port":port,"protocol":"ssdp","verified":false})).collect())
}
pub(crate) fn scan(production:bool)->Result<Value,ScanError>{scan_impl(production,false)}
pub(crate) fn scan_cameras(production:bool)->Result<Value,ScanError>{scan_impl(production,true)}
fn scan_impl(production:bool,multi:bool)->Result<Value,ScanError>{
    if !production{return Err(ScanError::Disabled)}
    let raw=std::env::var("TUYA_NETWORKS").map_err(|_|ScanError::Config)?;
    let nets=raw.split(',').filter(|s|!s.trim().is_empty()).map(|s|Network::parse(s.trim()).ok_or(ScanError::Config)).collect::<Result<Vec<_>,_>>()?;
    if nets.is_empty(){return Err(ScanError::Config)}
    let mut guard=SCAN.try_lock().map_err(|_|ScanError::Busy)?;
    if guard.is_some_and(|t|t.elapsed()<Duration::from_secs(10)){return Err(ScanError::Busy)}
    *guard=Some(Instant::now());
    let res=if multi{
        std::thread::scope(|scope|{
            let ssdp=scope.spawn(||discover_ssdp(&nets));
            let dns=scope.spawn(||mdns::discover(&nets));
            let active=scope.spawn(||lan::discover(&nets));
            let hik=scope.spawn(||sadp::discover(&nets));
            let onvif=discover(&nets);
            let extra=ssdp.join().ok().and_then(Result::ok);
            let advertised=dns.join().ok().and_then(Result::ok);
            let active=active.join().map_err(|_|ScanError::Unavailable)?;
            let hik=hik.join().ok().and_then(Result::ok);
            let sadp_available=hik.is_some();
            let multicast_failed=onvif.is_err()||extra.is_none()||advertised.is_none()||!sadp_available;
            if onvif.is_err()&&extra.is_none()&&advertised.is_none()&&hik.is_none()&&active.hosts==0{return Err(ScanError::Unavailable)}
            let mut result=onvif.unwrap_or_default();
            for x in extra.unwrap_or_default(){if result.len()>=128{break}if let Some(v)=result.iter_mut().find(|v|v["address"]==x["address"]){v["ssdp"]=json!(true);v["http_port"]=x["http_port"].clone()}else{result.push(x)}}
            for x in advertised.unwrap_or_default(){if let Some(v)=result.iter_mut().find(|v|v["address"]==x["address"]){v["mdns"]=json!(true)}else if result.len()<128{result.push(x)}}
            let (result,sadp_truncated)=merge_lan(result,hik.unwrap_or_default());
            let (result,active_truncated)=merge_lan(result,active.rows);
            let neighbor_cache_available=active.neighbors.is_some();
            let (devices,stream_candidates,other_hosts,other_truncated)=classify(result,active.neighbors.unwrap_or_default());
            Ok(json!({"devices":devices,"stream_candidates":stream_candidates,"other_hosts":other_hosts,"verified":false,"read_only":true,
                "adapters":{"sadp":if sadp_available{"available"}else{"unavailable"},"hcnet_sdk":"not_installed"},
                "lan_scan":{"hosts":active.hosts,"skipped_networks":active.skipped,"attempted":active.attempted,"planned":active.planned,
                "neighbor_cache_available":neighbor_cache_available,"other_hosts_truncated":other_truncated,"multicast_failed":multicast_failed,"partial":active.skipped>0||active.attempted<active.planned||sadp_truncated||active_truncated||other_truncated||multicast_failed}}))
        })
    }else{discover(&nets).map(|devices|json!({"devices":devices,"verified":false,"read_only":true})).map_err(|_|ScanError::Unavailable)};
    *guard=Some(Instant::now());
    res
}
fn merge_lan(mut rows:Vec<Value>,mut active:Vec<Value>)->(Vec<Value>,bool){
    // Prefer positive protocol evidence over open-port-only candidates.
    active.sort_by_key(|v|if matches!(v["device_kind"].as_str(),Some("ipc"|"recorder")){0}else if v["protocol"]=="lan_hint"{2}else{1});
    let mut truncated=false;
    for candidate in active{
        if let Some(existing)=rows.iter_mut().find(|v|v["address"]==candidate["address"]){
            if let Some(fields)=candidate.as_object(){for (k,v) in fields{if !matches!(k.as_str(),"address"|"protocol"|"verified"){existing[k]=v.clone();}}}
        }else if rows.len()<128{rows.push(candidate)}else{truncated=true}
    }
    (rows,truncated)
}
// Separate video-device advertisements, possible video services and unclassified
// neighbors. No discovery evidence is proof of a working/authenticated stream.
fn classify(mut rows:Vec<Value>,neighbors:Vec<Value>)->(Vec<Value>,Vec<Value>,Vec<Value>,bool){
    let mut devices=Vec::new();let mut streams=Vec::new();let mut other=Vec::new();
    for neighbor in neighbors{
        if let Some(row)=rows.iter_mut().find(|r|r["address"]==neighbor["address"]){
            if row.get("mac").is_none(){row["mac"]=neighbor["mac"].clone();}
        }else{rows.push(neighbor)}
    }
    for mut row in rows{
        let model_kind=row["device_kind"].as_str().unwrap_or("");
        let protocol=row["protocol"].as_str().unwrap_or("");
        let evidence=|key:&str|row[key].as_array().is_some_and(|v|!v.is_empty());
        let class=if model_kind=="intercom_or_access" && (evidence("rtsp_open_ports")||evidence("rtsp_ports")||evidence("mjpeg_ports")||matches!(protocol,"onvif"|"rtsp")){"stream_candidate"}
        else if model_kind=="intercom_or_access"{"other"}
        else if matches!(model_kind,"ipc"|"recorder")||matches!(protocol,"onvif"|"ssdp")||row["ssdp"]==true{"video_device"}
        else if matches!(protocol,"rtsp"|"mjpeg"|"http_camera"|"mdns")||row["mdns"]==true||evidence("rtsp_ports")||evidence("mjpeg_ports")||evidence("http_camera_ports"){"stream_candidate"}
        else{"other"};
        // Driver hints are advisory only, never proof of a playable stream.
        if class!="other"{
            use crate::video_core::{DeviceDescriptor,DriverKind,preferred_driver};
            let device=DeviceDescriptor{
                id:String::new(),
                manufacturer:row["vendor"].as_str().unwrap_or("").trim().to_owned(),
                model:row["model"].as_str().unwrap_or("").trim().to_owned(),
                onvif_available:protocol=="onvif",
                rtsp_available:protocol=="rtsp"||evidence("rtsp_ports"),
            };
            if let Some(driver)=preferred_driver(&device){
                row["driver_hint"]=json!(match driver{
                    DriverKind::Hikvision=>"Hikvision",DriverKind::Onvif=>"ONVIF",DriverKind::Rtsp=>"RTSP"
                });
            }
        }
        row["classification"]=json!(class);
        match class{"video_device"=>devices.push(row),"stream_candidate"=>streams.push(row),_=>other.push(row)}
    }
    let truncated=other.len()>128;other.truncate(128);
    (devices,streams,other,truncated)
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
    #[test]fn driver_hints_require_evidence_and_exclude_unknown_hosts(){
        let (devices,streams,other,_)=classify(vec![
            json!({"protocol":"onvif","vendor":" Hikvision "}),
            json!({"protocol":"onvif"}),
            json!({"protocol":"rtsp"}),
            json!({"protocol":"mdns","rtsp_open_ports":[554]}),
            json!({"protocol":"lan_hint","model":"DS-ignored"})
        ],vec![]);
        assert_eq!(devices[0]["driver_hint"],"Hikvision");
        assert_eq!(devices[1]["driver_hint"],"ONVIF");
        assert_eq!(streams[0]["driver_hint"],"RTSP");
        assert!(streams[1].get("driver_hint").is_none());
        assert!(other[0].get("driver_hint").is_none());
    }
    // Explicit operator-only smoke; never runs in ordinary cargo test/CI.
    #[test]#[ignore="requires explicit authorized LAN and TUYA_NETWORKS"]fn authorized_lan_smoke(){
        assert!(std::env::var("TUYA_NETWORKS").is_ok(),"missing configured LAN");
        let result=scan_cameras(true).ok().expect("camera discovery failed");
        let rows=result["devices"].as_array().unwrap();
        let streams=result["stream_candidates"].as_array().unwrap();
        let other=result["other_hosts"].as_array().unwrap();
        // Report only counts; never print private addresses or raw responses.
        let count=|key:&str|rows.iter().filter(|r|r[key].as_array().is_some_and(|v|!v.is_empty())).count();
        println!("camera candidates={}, onvif={}, non_onvif={}, rtsp_response={}, rtsp_open={}, http_camera={}, multipart={}, rtmp_open={}, vendor_open={}, coverage={}",rows.len(),rows.iter().filter(|r|r["protocol"]=="onvif").count(),rows.iter().filter(|r|r["protocol"]!="onvif").count(),count("rtsp_ports"),count("rtsp_open_ports"),count("http_camera_ports"),count("mjpeg_ports"),count("rtmp_open_ports"),count("vendor_open_ports"),result["lan_scan"]);
        let all=rows.iter().chain(streams).chain(other);
        println!("identified video devices={}, possible streams={}, other={}, sadp={}, sadp_without_onvif={}, sadp_ipc={}, sadp_recorders={}, sadp_other={}",rows.len(),streams.len(),other.len(),all.clone().filter(|r|r["sadp"]==true).count(),all.clone().filter(|r|r["sadp"]==true&&r["protocol"]!="onvif").count(),all.clone().filter(|r|r["device_kind"]=="ipc").count(),all.clone().filter(|r|r["device_kind"]=="recorder").count(),other.iter().filter(|r|r["sadp"]==true).count());
        assert!(all.clone().all(|r|r["verified"]==false));
        let mut unique=std::collections::BTreeSet::new();assert!(all.map(|r|r["address"].as_str().unwrap()).all(|ip|unique.insert(ip)));
    }
    #[test]fn split_video_services_and_neighbors(){
        let rows=vec![
            json!({"address":"192.168.1.2","protocol":"sadp","device_kind":"ipc","verified":false}),
            json!({"address":"192.168.1.3","protocol":"sadp","device_kind":"intercom_or_access","rtsp_ports":[554],"verified":false}),
            json!({"address":"192.168.1.4","protocol":"rtsp","rtsp_ports":[554],"verified":false}),
            json!({"address":"192.168.1.5","protocol":"lan_hint","vendor_open_ports":[37777],"verified":false}),
            json!({"address":"192.168.1.6","protocol":"onvif","verified":false}),
        ];
        let neighbors=vec![json!({"address":"192.168.1.4","mac":"02:11:22:33:44:55","verified":false}),json!({"address":"192.168.1.7","source":"arp_cache","verified":false})];
        let (devices,streams,other,truncated)=classify(rows,neighbors);
        assert!(!truncated);assert_eq!(devices.len(),2);assert_eq!(streams.len(),2);assert_eq!(other.len(),2);
        assert!(streams.iter().any(|r|r["address"]=="192.168.1.4" && r["mac"]=="02:11:22:33:44:55"));
        assert!(streams.iter().any(|r|r["device_kind"]=="intercom_or_access" && r["classification"]=="stream_candidate"));
    }
    #[test]fn lan_merge_preserves_onvif_and_prefers_evidence(){
        let known=json!({"address":"192.168.1.2","protocol":"onvif","onvif_port":80,"verified":false});
        let hint=json!({"address":"192.168.1.3","protocol":"lan_hint","vendor_open_ports":[37777],"verified":false});
        let active=json!({"address":"192.168.1.2","protocol":"rtsp","rtsp_ports":[8554],"verified":false});
        let (rows,partial)=merge_lan(vec![known],vec![hint,active]);
        assert!(!partial);assert_eq!(rows.len(),2);assert_eq!(rows[0]["protocol"],"onvif");assert_eq!(rows[0]["rtsp_ports"],json!([8554]));assert_eq!(rows[0]["onvif_port"],80);assert_eq!(rows[1]["protocol"],"lan_hint");
    }
    #[test]fn ssdp_camera_hint_only(){
        let ip="10.10.10.3".parse().unwrap();let f=format!("HTTP/1.1 200 OK\r\nST: {CAMERA_ST}\r\nLOCATION: http://10.10.10.3:8000/description.xml\r\n\r\n");
        assert_eq!(ssdp_reply(f.as_bytes(),ip),Some(8000));assert_eq!(ssdp_reply(f.replace("10.10.10.3","127.0.0.1").as_bytes(),ip),None);
        assert_eq!(ssdp_reply(f.replace(CAMERA_ST,"upnp:rootdevice").as_bytes(),ip),None);
    }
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

