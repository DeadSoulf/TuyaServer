//! Local Station diagnostic only. No authentication, commands or audio.
use super::*;
use crate::control::Network;
use std::{io::Read,net::{Ipv4Addr,SocketAddr,SocketAddrV4,TcpStream,UdpSocket},path::Path,time::{Duration,Instant},os::unix::fs::MetadataExt};
const SERVICE:&[u8]=b"\x09_yandexio\x04_tcp\x05local\x00";
fn load(path:&Path,nets:&[Network])->Result<Ipv4Addr>{
    let file=std::fs::File::from(rustix::fs::open(path,rustix::fs::OFlags::RDONLY|rustix::fs::OFlags::NOFOLLOW|rustix::fs::OFlags::NONBLOCK|rustix::fs::OFlags::CLOEXEC,rustix::fs::Mode::empty())?);
    let m=file.metadata()?;
    if !m.is_file()||m.nlink()!=1||m.uid()!=rustix::process::getuid().as_raw()||m.mode()&0o077!=0||m.len()>4096{anyhow::bail!("private station config required")}
    let mut bytes=Vec::new();file.take(4097).read_to_end(&mut bytes)?;
    if bytes.len()>4096{anyhow::bail!("station config too large")}
    let v:Value=serde_json::from_slice(&bytes)?;
    let addr:Ipv4Addr=v["host"].as_str().ok_or_else(||anyhow::anyhow!("host missing"))?.parse()?;
    if !nets.iter().any(|n|n.contains(addr)){anyhow::bail!("station outside allowlist")}
    Ok(addr)
}
pub(in crate::http) fn config(app:&App)->Option<Ipv4Addr>{
    let parent=app.db.parent()?;
    let net=super::registry::networks().ok()?;
    // Explicit isolated copy only, not the running Python data directory.
    if !app.production&&app.db.file_name()?.to_str()? != "rust-pilot.sqlite"{return None}
    load(&parent.join("yandex_station.json"),&net).ok()
}
pub(in crate::http) fn description(addr:Option<Ipv4Addr>)->Value{
    match addr{Some(ip)=>json!({"configured":true,"host":ip.to_string(),"name":"Яндекс Станция","port":1961,"control":false}),None=>json!({"configured":false,"control":false})}
}
fn response(data:&[u8])->bool{
    data.len()>=12&&data[2]&0x80!=0&&data[3]&0x0f==0&&u16::from_be_bytes([data[6],data[7]])>0&&data.windows(SERVICE.len()).any(|x|x.eq_ignore_ascii_case(SERVICE))
}
fn mdns(addr:Ipv4Addr)->Result<bool>{
    let socket=UdpSocket::bind("0.0.0.0:0")?;socket.set_multicast_ttl_v4(1)?;
    let mut query=vec![0,0,0,0,0,1,0,0,0,0,0,0];query.extend(SERVICE);query.extend([0,12,0x80,1]);
    socket.send_to(&query,("224.0.0.251",5353))?;
    let end=Instant::now()+Duration::from_secs(3);let mut buf=[0u8;8192];
    for _ in 0..128{
        let left=end.saturating_duration_since(Instant::now());if left.is_zero(){break}
        socket.set_read_timeout(Some(left))?;
        match socket.recv_from(&mut buf){
            Ok((n,SocketAddr::V4(src))) if *src.ip()==addr&&src.port()==5353&&response(&buf[..n])=>return Ok(true),
            Ok(_)=>continue,
            Err(e) if matches!(e.kind(),std::io::ErrorKind::TimedOut|std::io::ErrorKind::WouldBlock)=>break,
            Err(e)=>return Err(e.into()),
        }
    }Ok(false)
}
fn admin(app:&App,c:&rusqlite::Connection,h:&HeaderMap)->std::result::Result<(),ApiError>{
    if super::principal(app,c,h)?.ok_or_else(super::unauth)?.role!="admin"{return Err(super::denied())}Ok(())
}
async fn info(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    work(app,move|app,db|{admin(app,db.connection(),&h)?;Ok(Json(description(config(app))))}).await
}
pub(in crate::http) fn probe(app:&App)->ApiResult{
        if !(std::env::var("TUYA_RUST_STATION_DIAGNOSTICS").as_deref()==Ok("1")||app.production&&app.db.parent().is_some_and(crate::yandex::live_enabled))||app.diagnostics.is_none(){return Err(super::denied())}
        let Some(ip)=config(app)else{return Err(ApiError(StatusCode::BAD_REQUEST,"Станция не настроена"))};
        let _guard=app.station_lock.try_lock().map_err(|_|ApiError(StatusCode::CONFLICT,"Проверка уже выполняется"))?;
        let tcp=TcpStream::connect_timeout(&SocketAddr::V4(SocketAddrV4::new(ip,1961)),Duration::from_secs(2)).is_ok();
        let mdns=mdns(ip).unwrap_or(false);let mut v=description(Some(ip));
        v["tcp_reachable"]=json!(tcp);v["mdns_reply"]=json!(mdns);v["checked_at"]=json!(jiff::Timestamp::now().to_string());v["authenticated"]=json!(false);v["zigbee_access"]=json!(false);
        Ok(Json(v))
}
async fn check(State(app):State<Shared>,h:HeaderMap,Json(_):Json<super::Empty>)->ApiResult{
    work(app,move|app,db|{admin(app,db.connection(),&h)?;probe(app)}).await
}
pub(super) fn routes()->Router<Shared>{Router::new().route("/api/yandex",get(info)).route("/api/yandex/check",post(check))}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn mdns_answer_marker(){
        let mut v=vec![0;12];v[2]=0x80;v[7]=1;v.extend(SERVICE);assert!(response(&v));v[2]=0;assert!(!response(&v));
        assert!(!response(SERVICE));
    }
}
