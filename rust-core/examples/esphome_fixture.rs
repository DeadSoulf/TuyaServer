//! Synthetic, time-bounded local ESPHome responder for regression tests only.
//! The fixture rejects non-local peers and never connects to real equipment.
use anyhow::{bail,Result};
use esphome_client::types::{self as t,EspHomeMessage as M};
use std::{io::{Read,Write},net::{Ipv4Addr,TcpListener,TcpStream,SocketAddr},time::{Duration,Instant}};
fn frame(s:&mut TcpStream)->Result<Vec<u8>>{
    let mut h=[0;3];s.read_exact(&mut h)?;
    if h[0]!=1{bail!("bad frame")}
    let mut b=vec![0;u16::from_be_bytes([h[1],h[2]]) as usize];s.read_exact(&mut b)?;Ok(b)
}
fn put(s:&mut TcpStream,b:&[u8])->Result<()>{
    let n=u16::try_from(b.len())?.to_be_bytes();s.write_all(&[1,n[0],n[1]])?;s.write_all(b)?;Ok(())
}
fn read(s:&mut TcpStream,c:&mut snow::TransportState)->Result<M>{
    let b=frame(s)?;let mut out=vec![0;b.len()];let n=c.read_message(&b,&mut out)?;out.truncate(n);
    M::try_from(out).map_err(|_|anyhow::anyhow!("fixture invalid message"))
}
fn send(s:&mut TcpStream,c:&mut snow::TransportState,m:M)->Result<()>{
    let b:Vec<u8>=m.into();let mut out=vec![0;b.len()+16];let n=c.write_message(&b,&mut out)?;put(s,&out[..n])
}
fn peer(mut s:TcpStream,success:&mut u32)->Result<()>{
    s.set_read_timeout(Some(Duration::from_secs(3)))?;s.set_write_timeout(Some(Duration::from_secs(3)))?;
    if !frame(&mut s)?.is_empty(){bail!("bad hello")}
    let p=frame(&mut s)?;if p.first()!=Some(&0){bail!("bad handshake")}
    let mut hs=snow::Builder::new("Noise_NNpsk0_25519_ChaChaPoly_SHA256".parse()?).prologue(b"NoiseAPIInit\0\0")?.psk(0,&[7u8;32])?.build_responder()?;
    let mut out=[0;256];hs.read_message(&p[1..],&mut out)?;
    *success+=1;
    // Deliberately fail the first background connection, then permit recovery.
    if *success==2{return Ok(())}
    put(&mut s,b"\x01fixture\0aabbccddee01\0")?;
    let mut out=[0;256];let n=hs.write_message(&[],&mut out[1..])?;put(&mut s,&out[..n+1])?;
    let mut c=hs.into_transport_mode()?;
    if !matches!(read(&mut s,&mut c)?,M::HelloRequest(_)){bail!("unexpected request")}
    send(&mut s,&mut c,M::HelloResponse(t::HelloResponse{name:"fixture".into(),server_info:"fixture".into(),api_version_major:1,api_version_minor:16}))?;
    if !matches!(read(&mut s,&mut c)?,M::DeviceInfoRequest(_)){bail!("unexpected request")}
    if !matches!(read(&mut s,&mut c)?,M::ListEntitiesRequest(_)){bail!("unexpected request")}
    send(&mut s,&mut c,M::DeviceInfoResponse(t::DeviceInfoResponse{name:"fixture".into(),mac_address:"AA:BB:CC:DD:EE:01".into(),esphome_version:"test".into(),..Default::default()}))?;
    send(&mut s,&mut c,M::ListEntitiesSensorResponse(t::ListEntitiesSensorResponse{object_id:"power".into(),name:"Power".into(),key:42,unit_of_measurement:"W".into(),device_class:"power".into(),..Default::default()}))?;
    send(&mut s,&mut c,M::ListEntitiesDoneResponse(t::ListEntitiesDoneResponse{}))?;
    if !matches!(read(&mut s,&mut c)?,M::SubscribeStatesRequest(_)){bail!("unexpected request")}
    send(&mut s,&mut c,M::SensorStateResponse(t::SensorStateResponse{key:42,state:100.+*success as f32,missing_state:false,device_id:0}))?;
    Ok(())
}
fn main()->Result<()>{
    let ip:Ipv4Addr=std::env::args().nth(1).ok_or_else(||anyhow::anyhow!("fixture interface required"))?.parse()?;
    if !ip.is_private(){bail!("private fixture interface required")}
    let l=TcpListener::bind(SocketAddr::from((ip,0)))?;l.set_nonblocking(true)?;
    println!("{}",l.local_addr()?.port());std::io::stdout().flush()?;
    let end=Instant::now()+Duration::from_secs(100);let mut success=0;
    while Instant::now()<end{
        match l.accept(){
            Ok((s,a)) if a.ip()==std::net::IpAddr::V4(ip)=>{let _=peer(s,&mut success);},
            Ok(_)=>{},
            Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>std::thread::sleep(Duration::from_millis(50)),
            Err(e)=>return Err(e.into())
        }
    }Ok(())
}
