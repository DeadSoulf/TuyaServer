//! Read-only bounded LAN camera discovery. No authentication, redirects, URL
//! following, vendor commands or streaming. An open port is only a hint.
use super::{allowed,Network,Value,json};
use std::{collections::{BTreeMap,BTreeSet},io::{Read,Write},net::{Ipv4Addr,SocketAddr,TcpStream},sync::atomic::{AtomicUsize,Ordering},time::{Duration,Instant}};

const MAX_HOSTS:usize=512;
const PORTS:[u16;12]=[554,8554,10554,80,81,8080,8000,8081,8888,1935,37777,34567];
const WORKERS:usize=64;
const LIMIT:Duration=Duration::from_secs(9);
const CONNECT:Duration=Duration::from_millis(150);
const IO:Duration=Duration::from_millis(300);
const MAX_BYTES:usize=4096;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
enum Kind { Rtsp, RtspPort, Mjpeg, HttpCamera, RtmpPort, VendorPort }

fn hosts(nets:&[Network])->(Vec<Ipv4Addr>,usize){
    let mut all=BTreeSet::new();
    let mut skipped=0;
    for net in nets {
        let Some(list)=net.bounded_hosts(MAX_HOSTS)else{skipped+=1;continue};
        let next:BTreeSet<_>=list.into_iter().filter(|ip|allowed(*ip,nets)).collect();
        if next.is_empty(){skipped+=1;continue}
        if all.union(&next).count()>MAX_HOSTS{skipped+=1;continue}
        all.extend(next);
    }
    (all.into_iter().collect(),skipped)
}
fn rtsp_reply(data:&[u8])->bool{
    let Ok(s)=std::str::from_utf8(data)else{return false};
    let Some((head,_))=s.split_once("\r\n\r\n")else{return false};
    let mut lines=head.split("\r\n");
    let Some(first)=lines.next()else{return false};
    let mut parts=first.split_whitespace();
    if !matches!(parts.next(),Some("RTSP/1.0"|"RTSP/2.0"))||!parts.next().is_some_and(|s|s.len()==3&&s.bytes().all(|b|b.is_ascii_digit())&&s.as_bytes()[0]>=b'1'&&s.as_bytes()[0]<=b'5'){return false}
    let mut cseq=0;
    for (k,v) in lines.filter_map(|l|l.split_once(':')){
        if k.eq_ignore_ascii_case("CSeq"){if v.trim()!="1"{return false}cseq+=1;}
    }
    cseq==1
}
fn http_reply(data:&[u8])->Option<Kind>{
    // Lossy UTF-8 is safe here: only fixed ASCII evidence is recognized.
    let s=String::from_utf8_lossy(data);
    let (header,body)=s.split_once("\r\n\r\n")?;
    let mut lines=header.split("\r\n");
    let first=lines.next()?;
    let mut parts=first.split_whitespace();
    if !matches!(parts.next(),Some("HTTP/1.0"|"HTTP/1.1")){return None}
    let status=parts.next()?;
    // Do not follow redirects or treat arbitrary redirect targets as evidence.
    if !matches!(status,"200"|"401"|"403"){return None}
    let mut evidence=String::new();
    for (key,value) in lines.filter_map(|l|l.split_once(':')){
        let value=value.trim().to_ascii_lowercase();
        if status=="200"&&key.eq_ignore_ascii_case("content-type")&&value.starts_with("multipart/x-mixed-replace"){return Some(Kind::Mjpeg)}
        if key.eq_ignore_ascii_case("server")||key.eq_ignore_ascii_case("www-authenticate"){evidence.push_str(&value);evidence.push(' ')}
    }
    if status=="200"{evidence.push_str(&body.to_ascii_lowercase())}
    ["ip camera","ip-camera","network camera","network video recorder","ipcam","hikvision","dahua","reolink","amcrest","axis communications","vivotek","uniview","foscam","xmeye","tapo camera","webcam"]
      .iter().any(|x|evidence.contains(x)).then_some(Kind::HttpCamera)
}
fn remaining(end:Instant,cap:Duration)->Option<Duration>{
    let d=end.saturating_duration_since(Instant::now()).min(cap);
    (!d.is_zero()).then_some(d)
}
fn exchange(s:&mut TcpStream,request:&str,end:Instant,rtsp:bool)->Vec<u8>{
    let end=end.min(Instant::now()+IO);
    let mut buf=[0u8;1024];let mut data=Vec::new();
    let Some(t)=remaining(end,IO)else{return data};
    if s.set_write_timeout(Some(t)).is_err()||s.write_all(request.as_bytes()).is_err(){return data}
    while data.len()<MAX_BYTES{
        let Some(t)=remaining(end,IO)else{break};
        if s.set_read_timeout(Some(t)).is_err(){break}
        let nmax=(MAX_BYTES-data.len()).min(buf.len());
        let Ok(n)=s.read(&mut buf[..nmax])else{break};
        if n==0{break}
        data.extend_from_slice(&buf[..n]);
        if rtsp&&data.windows(4).any(|w|w==b"\r\n\r\n"){break}
        if !rtsp&&http_reply(&data).is_some(){break}
    }
    data
}
fn probe(ip:Ipv4Addr,port:u16,end:Instant)->Option<Kind>{
    let mut s=TcpStream::connect_timeout(&SocketAddr::from((ip,port)),remaining(end,CONNECT)?).ok()?;
    match port {
        554|8554|10554=>{
            let req=format!("OPTIONS rtsp://{ip}:{port}/ RTSP/1.0\r\nCSeq: 1\r\nUser-Agent: TuyaServer-Discovery\r\n\r\n");
            let data=exchange(&mut s,&req,end,true);
            Some(if rtsp_reply(&data){Kind::Rtsp}else{Kind::RtspPort})
        }
        1935=>Some(Kind::RtmpPort),
        37777|34567=>Some(Kind::VendorPort),
        _=>{
            let req=format!("GET / HTTP/1.1\r\nHost: {ip}:{port}\r\nConnection: close\r\nUser-Agent: TuyaServer-Discovery\r\nAccept: text/html, multipart/x-mixed-replace\r\n\r\n");
            http_reply(&exchange(&mut s,&req,end,false))
        }
    }
}
// Linux's local neighbor cache can reveal devices that offer no known camera
// service. This is deliberately not a camera classification or an online test.
fn parse_neighbors(raw:&str,hosts:&[Ipv4Addr])->Vec<Value>{
    let permitted:BTreeSet<_>=hosts.iter().copied().collect();let mut rows=BTreeMap::new();
    for line in raw.lines().skip(1){
        let cols:Vec<_>=line.split_whitespace().collect();if cols.len()!=6||cols[1]!="0x1"||cols[2]!="0x2"{continue}
        let Ok(ip)=cols[0].parse::<Ipv4Addr>()else{continue};if !permitted.contains(&ip){continue}
        let parts:Vec<_>=cols[3].split(':').collect();if parts.len()!=6||parts.iter().any(|p|p.len()!=2){continue}
        let Ok(mac)=parts.iter().map(|p|u8::from_str_radix(p,16)).collect::<Result<Vec<_>,_>>()else{continue};
        if mac.iter().all(|x|*x==0)||mac[0]&1!=0{continue}
        rows.insert(ip,json!({"address":ip.to_string(),"mac":cols[3].to_ascii_lowercase(),"source":"arp_cache","verified":false}));
    }
    rows.into_values().collect()
}
fn neighbors(hosts:&[Ipv4Addr])->Option<Vec<Value>>{
    let mut f=std::fs::File::open("/proc/net/arp").ok()?.take(65537);let mut raw=String::new();f.read_to_string(&mut raw).ok()?;
    if raw.len()>65536{return None}Some(parse_neighbors(&raw,hosts))
}
pub(super) struct Scan {pub neighbors:Option<Vec<Value>>,pub rows:Vec<Value>,pub hosts:usize,pub skipped:usize,pub attempted:usize,pub planned:usize}
fn project(found:BTreeMap<Ipv4Addr,Vec<(u16,Kind)>>)->Vec<Value>{
    found.into_iter().map(|(ip,mut hints)|{
        hints.sort_by_key(|(p,_)|*p);
        let list=|kind:Kind|hints.iter().filter(|(_,k)|*k==kind).map(|(p,_)|*p).collect::<Vec<_>>();
        let rtsp=list(Kind::Rtsp);let rtsp_open=list(Kind::RtspPort);
        let mjpeg=list(Kind::Mjpeg);let http=list(Kind::HttpCamera);
        let rtmp=list(Kind::RtmpPort);let vendor=list(Kind::VendorPort);
        let protocol=if !rtsp.is_empty(){"rtsp"}else if !mjpeg.is_empty(){"mjpeg"}else if !http.is_empty(){"http_camera"}else{"lan_hint"};
        json!({"address":ip.to_string(),"protocol":protocol,"verified":false,"lan_scan":true,
            "rtsp_ports":rtsp,"rtsp_open_ports":rtsp_open,"mjpeg_ports":mjpeg,
            "http_camera_ports":http,"rtmp_open_ports":rtmp,"vendor_open_ports":vendor})
    }).collect()
}
pub(super) fn discover(nets:&[Network])->Scan{
    let (hosts,skipped)=hosts(nets);
    let end=Instant::now()+LIMIT;
    // Port-major order: standard RTSP first, across the whole permitted range.
    let jobs:Vec<_>=PORTS.iter().flat_map(|p|hosts.iter().map(move |ip|(*ip,*p))).collect();
    let next=AtomicUsize::new(0);let attempted=AtomicUsize::new(0);
    let results=std::thread::scope(|scope|{
        let mut workers=Vec::new();
        for _ in 0..WORKERS.min(jobs.len()){
            let jobs=&jobs;let next=&next;let attempted=&attempted;
            if let Ok(w)=std::thread::Builder::new().spawn_scoped(scope,move||{
                let mut rows=Vec::new();
                loop{
                    if Instant::now()>=end{break}
                    let Some(&(ip,p))=jobs.get(next.fetch_add(1,Ordering::Relaxed))else{break};
                    attempted.fetch_add(1,Ordering::Relaxed);
                    if let Some(kind)=probe(ip,p,end){rows.push((ip,p,kind))}
                }
                rows
            }){workers.push(w)}
        }
        workers.into_iter().filter_map(|w|w.join().ok()).flatten().collect::<Vec<_>>()
    });
    let mut found:BTreeMap<_,Vec<_>>=BTreeMap::new();
    for (ip,p,kind) in results{found.entry(ip).or_default().push((p,kind))}
    Scan{neighbors:neighbors(&hosts),rows:project(found),hosts:hosts.len(),skipped,attempted:attempted.load(Ordering::Relaxed),planned:jobs.len()}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn scoped_hosts(){
        let nets=[Network::parse("192.168.8.0/24").unwrap(),Network::parse("192.168.8.0/25").unwrap(),Network::parse("10.0.0.0/8").unwrap(),Network::parse("8.8.8.0/24").unwrap()];
        let (ips,skipped)=hosts(&nets);assert_eq!(ips.len(),254);assert_eq!(skipped,2);
        assert!(ips.iter().all(|ip|ip.is_private()));assert!(!ips.contains(&"192.168.8.255".parse().unwrap()));
    }
    #[test]fn arp_cache_only_permitted_valid_unicast(){
        let raw="IP address HW type Flags HW address Mask Device\n192.168.8.2 0x1 0x2 02:11:22:33:44:55 * eth0\n192.168.8.3 0x1 0x0 00:00:00:00:00:00 * eth0\n192.168.8.4 0x1 0x2 ff:ff:ff:ff:ff:ff * eth0\n192.168.9.2 0x1 0x2 02:11:22:33:44:66 * eth0\n";
        let hosts=["192.168.8.2".parse().unwrap(),"192.168.8.3".parse().unwrap(),"192.168.8.4".parse().unwrap()];
        let rows=parse_neighbors(raw,&hosts);assert_eq!(rows.len(),1);assert_eq!(rows[0]["source"],"arp_cache");assert_eq!(rows[0]["verified"],false);
    }
    #[test]fn protocol_evidence(){
        assert!(rtsp_reply(b"RTSP/1.0 401 Unauthorized\r\nCSeq: 1\r\n\r\n"));
        assert!(!rtsp_reply(b"RTSP/1.0 200 OK\r\nCSeq: 2\r\n\r\n"));
        assert!(!rtsp_reply(b"HTTP/1.1 200 OK\r\nCSeq: 1\r\n\r\n"));
        assert_eq!(http_reply(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<title>Network Camera</title>"),Some(Kind::HttpCamera));
        assert_eq!(http_reply(b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"IP Camera\"\r\n\r\n"),Some(Kind::HttpCamera));
        assert_eq!(http_reply(b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\n\r\n"),Some(Kind::Mjpeg));
        assert_eq!(http_reply(b"HTTP/1.1 200 OK\r\nServer: nginx\r\n\r\nHello"),None);
        assert_eq!(http_reply(b"HTTP/1.1 302 Found\r\nLocation: http://camera.example\r\n\r\nHikvision"),None);
    }
    #[test]fn actual_socket_http_fixture(){
        use std::net::TcpListener;
        let listener=TcpListener::bind((Ipv4Addr::LOCALHOST,0)).unwrap();let port=listener.local_addr().unwrap().port();
        // No LAN or camera contacted; fixture listens on a random loopback port.
        let server=std::thread::spawn(move||{
            let (mut stream,_)=listener.accept().unwrap();stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut request=Vec::new();let mut b=[0];while !request.ends_with(b"\r\n\r\n"){stream.read_exact(&mut b).unwrap();request.push(b[0]);assert!(request.len()<1024);}
            let text=String::from_utf8(request).unwrap();assert!(text.starts_with("GET / HTTP/1.1\r\n"));assert!(!text.contains("Authorization:"));
            stream.write_all(b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"IP Camera\"\r\n\r\n").unwrap();
        });
        // An OS-assigned ephemeral port will not normally collide with fixed video ports.
        assert!(!PORTS.contains(&port));assert_eq!(probe(Ipv4Addr::LOCALHOST,port,Instant::now()+Duration::from_secs(2)),Some(Kind::HttpCamera));server.join().unwrap();
    }
    #[test]fn hints_not_verified(){
        let ip="192.168.8.2".parse().unwrap();
        let rows=project(BTreeMap::from([(ip,vec![(8554,Kind::Rtsp),(37777,Kind::VendorPort),(554,Kind::RtspPort)])]));
        assert_eq!(rows[0]["protocol"],"rtsp");assert_eq!(rows[0]["rtsp_ports"],json!([8554]));assert_eq!(rows[0]["rtsp_open_ports"],json!([554]));assert_eq!(rows[0]["vendor_open_ports"],json!([37777]));assert_eq!(rows[0]["verified"],false);
    }
}
