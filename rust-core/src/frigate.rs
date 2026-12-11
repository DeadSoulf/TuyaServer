//! Optional read-only Frigate adapter. Explicit loopback-only endpoint.
use serde_json::{json,Value};
use std::{io::Read,sync::Mutex,time::Duration};
static PROBE:Mutex<()>=Mutex::new(());
const MAX_STATS:usize=1024*1024;
const MAX_FRAME:usize=2*1024*1024;
static FRAME:Mutex<()>=Mutex::new(());
fn camera_id(s:&str)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))}
fn jpeg(data:&[u8])->bool{data.len()>=4&&data.len()<=MAX_FRAME&&data.starts_with(&[0xff,0xd8])&&data.ends_with(&[0xff,0xd9])}
pub(crate) enum FrameError{Invalid,Disabled,Busy,Unavailable}
pub(crate) fn frame(production:bool,id:&str)->Result<Vec<u8>,FrameError>{
    let _=rustls::crypto::ring::default_provider().install_default();
    if !camera_id(id){return Err(FrameError::Invalid)}
    if !production{return Err(FrameError::Disabled)}
    let port=std::env::var("TUYA_FRIGATE_PORT").ok().and_then(|s|port(&s)).ok_or(FrameError::Disabled)?;
    let _guard=FRAME.try_lock().map_err(|_|FrameError::Busy)?;
    let c=reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(3)).build().map_err(|_|FrameError::Unavailable)?;
    let bytes=read(&c,port,&format!("{id}/latest.jpg?height=480&quality=70"),MAX_FRAME).map_err(|_|FrameError::Unavailable)?;
    if !jpeg(&bytes){return Err(FrameError::Unavailable)}Ok(bytes)
}
fn port(raw:&str)->Option<u16>{raw.parse::<u16>().ok().filter(|p|*p>=1024)}
fn result(state:&str,version:Option<String>,cameras:Vec<Value>)->Value{
    json!({"state":state,"version":version,"cameras":cameras,"read_only":true})
}
fn camera_rows(v:&Value)->Option<Vec<Value>>{
    let obj=v.get("cameras")?.as_object()?;
    if obj.len()>256{return None}
    Some(obj.iter().filter(|(name,_)|camera_id(name)).map(|(name,c)|{
        let fps=c.get("camera_fps").and_then(Value::as_f64).filter(|f|f.is_finite()&&*f>=0.0&&*f<=1000.0);
        json!({"id":name,"fps":fps,"state":match fps{Some(f) if f>0.0=>"receiving",Some(_)=>"no_frames",None=>"unknown"}})
    }).collect())
}
fn read(c:&reqwest::blocking::Client,port:u16,path:&str,max:usize)->anyhow::Result<Vec<u8>>{
    let r=c.get(format!("http://127.0.0.1:{port}/api/{path}")).send()?;
    if !r.status().is_success(){anyhow::bail!("upstream status")}
    let mut buf=Vec::new();r.take((max+1) as u64).read_to_end(&mut buf)?;
    if buf.len()>max{anyhow::bail!("upstream response too large")}
    Ok(buf)
}
fn version(raw:&[u8])->Option<String>{
    let s=std::str::from_utf8(raw).ok()?.trim().trim_matches('"');
    if s.is_empty()||s.len()>80||!s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'.'|b'-'|b'_'|b'+')){return None}
    Some(s.to_owned())
}
pub(crate) fn probe(production:bool)->Value{
    let _=rustls::crypto::ring::default_provider().install_default();
    if !production{return result("preview_disabled",None,vec![])}
    let raw=match std::env::var("TUYA_FRIGATE_PORT"){Ok(v)=>v,Err(std::env::VarError::NotPresent)=>return result("not_configured",None,vec![]),Err(_)=>return result("config_invalid",None,vec![])};
    let Some(port)=port(&raw)else{return result("config_invalid",None,vec![])};
    let Ok(_guard)=PROBE.try_lock()else{return result("busy",None,vec![])};
    let Ok(client)=reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(3)).build()else{return result("offline",None,vec![])};
    let Some(ver)=read(&client,port,"version",256).ok().and_then(|b|version(&b))else{return result("offline",None,vec![])};
    let Some(cameras)=read(&client,port,"stats",MAX_STATS).ok().and_then(|b|serde_json::from_slice::<Value>(&b).ok()).and_then(|v|camera_rows(&v))else{return result("stats_unavailable",Some(ver),vec![])};
    result("available",Some(ver),cameras)
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn local_port_only(){assert_eq!(port("5000"),Some(5000));for s in ["0","80","http://other:5000","65536","5000/path",""]{assert_eq!(port(s),None)}}
    #[test]fn fixed_projection(){let v=json!({"cameras":{"front":{"camera_fps":5.0,"pid":12,"secret":"x"},"yard":{"camera_fps":0},"garage":{},"../bad":{"camera_fps":7}},"other":"private"});let rows=camera_rows(&v).unwrap();assert_eq!(rows.len(),3);assert!(rows.contains(&json!({"id":"front","fps":5.0,"state":"receiving"})));assert!(rows.contains(&json!({"id":"garage","fps":null,"state":"unknown"})));assert!(rows.iter().any(|c|c["id"]=="yard"&&c["state"]=="no_frames"));assert!(camera_rows(&json!({})).is_none());}
    #[test]fn frame_validation(){for s in ["","../x","a/b","a?x","%2f","a.b"]{assert!(!camera_id(s));}assert!(camera_id("front_01"));assert!(!jpeg(b"<html>"));assert!(jpeg(&[0xff,0xd8,0xff,0xd9]));assert!(matches!(frame(false,"front"),Err(FrameError::Disabled)));assert!(matches!(frame(true,"../x"),Err(FrameError::Invalid)));}
    #[test]fn version_safe(){assert_eq!(version(b"0.18.2-abcdef\n").as_deref(),Some("0.18.2-abcdef"));assert!(version(b"<html>").is_none());assert_eq!(probe(false)["state"],"preview_disabled");}
}
