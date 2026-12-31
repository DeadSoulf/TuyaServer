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
        let metric=|key|c.get(key).and_then(Value::as_f64).filter(|f|f.is_finite()&&*f>=0.0&&*f<=1000.0);
        let fps=metric("camera_fps");
        let detection_enabled=c.get("detection_enabled").and_then(|v|v.as_bool().or_else(||match v.as_u64(){Some(0)=>Some(false),Some(1)=>Some(true),_=>None}));
        json!({"id":name,"fps":fps,"state":match fps{Some(f) if f>0.0=>"receiving",Some(_)=>"no_frames",None=>"unknown"},
         "detection":{"enabled":detection_enabled,"fps":metric("detection_fps"),"process_fps":metric("process_fps"),"skipped_fps":metric("skipped_fps")}})
    }).collect())
}
// Only an allowlisted scalar projection from the existing loopback Frigate
// go2rtc endpoint. Never forward producer URLs, SDP, credentials or errors.
fn stream_info(v:Option<&Value>)->Value{
    let Some(v)=v else{return json!({"state":"not_configured","producers":0,"consumers":0,"codecs":[]})};
    let unknown=||json!({"state":"unknown","producers":null,"consumers":null,"codecs":[]});
    let Some(obj)=v.as_object()else{return unknown()};
    let entries=|key:&str|match obj.get(key){Some(Value::Null)|None=>Some(&[][..]),Some(Value::Array(a)) if a.len()<=64=>Some(a.as_slice()),_=>None};
    let (Some(producers),Some(consumers))=(entries("producers"),entries("consumers"))else{return unknown()};
    // Malformed values are not evidence of configuration or negotiated tracks.
    // Missing/null receiver lists are valid for an idle producer.
    if producers.iter().any(|p|!p.is_object())||consumers.iter().any(|c|!c.is_object()){return unknown()}
    let mut codecs=std::collections::BTreeSet::new();
    let mut unrecognized=false;
    for p in producers{
        let receivers=match p.get("receivers"){
            None|Some(Value::Null)=>continue,
            Some(Value::Array(a)) if a.len()<=64=>a,
            _=>return unknown()
        };
        for r in receivers{
            if let Some(name)=r.pointer("/codec/codec_name").and_then(Value::as_str){
                // Fixed tokens only; even malformed upstream data cannot project a URL.
                if let Some(codec)=match name.to_ascii_lowercase().as_str(){
                    "h264"|"avc"=>Some("H264"),"h265"|"hevc"=>Some("H265"),"mjpeg"|"jpeg"=>Some("MJPEG"),"vp8"=>Some("VP8"),"vp9"=>Some("VP9"),"av1"=>Some("AV1"),"aac"=>Some("AAC"),"opus"=>Some("OPUS"),"pcma"=>Some("PCMA"),"pcmu"=>Some("PCMU"),"pcm_alaw"=>Some("PCMA"),"pcm_mulaw"=>Some("PCMU"),_=>None
                }{codecs.insert(codec);}else{unrecognized=true}
            }else{unrecognized=true}
        }
    }
    let state=if !codecs.is_empty(){"negotiated"}else if unrecognized{"unknown"}else if !producers.is_empty(){"configured"}else{"no_producer"};
    json!({"state":state,"producers":producers.len(),"consumers":consumers.len(),"codecs":codecs})
}
fn attach_go2rtc(result:&mut Value,raw:Option<&Value>){
    let streams=raw.and_then(Value::as_object).filter(|o|o.len()<=512);
    result["go2rtc"]=json!({"state":if streams.is_some(){"available"}else{"unavailable"},"read_only":true});
    let Some(rows)=result["cameras"].as_array_mut()else{return};
    let Some(streams)=streams else{return};
    for row in rows{
        let Some(id)=row["id"].as_str().filter(|id|camera_id(id))else{continue};
        let main=stream_info(streams.get(id));
        let sub=stream_info(streams.get(&format!("{id}_sub")));
        row["go2rtc"]=json!({"main":main,"sub":sub});
    }
}
fn read(c:&reqwest::blocking::Client,port:u16,path:&str,max:usize)->anyhow::Result<Vec<u8>>{
    let r=c.get(format!("http://127.0.0.1:{port}/api/{path}")).send()?;
    if r.status()!=reqwest::StatusCode::OK||r.headers().contains_key(reqwest::header::CONTENT_RANGE){anyhow::bail!("upstream status")}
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
    let raw=read(&client,port,"go2rtc/streams",MAX_STATS).ok().map(zeroize::Zeroizing::new).and_then(|bytes|serde_json::from_slice::<Value>(&bytes).ok());
    let mut output=result("available",Some(ver),cameras);
    attach_go2rtc(&mut output,raw.as_ref());
    output
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn local_port_only(){assert_eq!(port("5000"),Some(5000));for s in ["0","80","http://other:5000","65536","5000/path",""]{assert_eq!(port(s),None)}}
    #[test]fn fixed_projection(){let v=json!({"cameras":{"front":{"camera_fps":5.0,"pid":12,"secret":"x"},"yard":{"camera_fps":0},"garage":{},"../bad":{"camera_fps":7}},"other":"private"});let rows=camera_rows(&v).unwrap();assert_eq!(rows.len(),3);assert!(rows.iter().any(|v|v["id"]=="front"&&v["fps"]==5.0&&v["state"]=="receiving"));assert!(rows.iter().any(|v|v["id"]=="garage"&&v["fps"].is_null()&&v["state"]=="unknown"));assert!(rows.iter().any(|c|c["id"]=="yard"&&c["state"]=="no_frames"));assert!(camera_rows(&json!({})).is_none());}
    #[test]fn detection_metrics_are_bounded_and_not_inferred(){
     let v=json!({"cameras":{"front":{"camera_fps":5,"detection_enabled":1,"detection_fps":2.0,"process_fps":5,"skipped_fps":0.5,"pid":123,"secret":"private"},"bad":{"detection_enabled":2,"detection_fps":-1,"process_fps":1001,"skipped_fps":"7"}}});
     let rows=camera_rows(&v).unwrap();let front=rows.iter().find(|r|r["id"]=="front").unwrap();
     assert_eq!(front["detection"],json!({"enabled":true,"fps":2.0,"process_fps":5.0,"skipped_fps":0.5}));
     let bad=rows.iter().find(|r|r["id"]=="bad").unwrap();assert_eq!(bad["detection"],json!({"enabled":null,"fps":null,"process_fps":null,"skipped_fps":null}));
     assert!(!json!(rows).to_string().contains("private"));
    }
    #[test]fn go2rtc_diagnostics_project_only_fixed_fields(){
        let mut out=result("available",None,vec![json!({"id":"front","fps":5.0})]);
        let upstream=json!({"front":{"producers":[{"url":"rtsp://user:private@camera/stream","receivers":[{"codec":{"codec_name":"h264"}},{"codec":{"codec_name":"SECRET"}}]}],"consumers":[{"url":"private"}]},"front_sub":{"producers":[{"url":"private"}],"consumers":null},"unrelated":{"producers":[{"url":"private"}]}});
        attach_go2rtc(&mut out,Some(&upstream));assert_eq!(out["go2rtc"]["state"],"available");assert_eq!(out["cameras"][0]["go2rtc"]["main"],json!({"state":"negotiated","producers":1,"consumers":1,"codecs":["H264"]}));
        assert_eq!(out["cameras"][0]["go2rtc"]["sub"]["state"],"configured");
        for secret in ["private","rtsp://","SECRET","unrelated"]{assert!(!out.to_string().contains(secret))}
        assert_eq!(stream_info(None)["state"],"not_configured");assert_eq!(stream_info(Some(&json!({"producers":null,"consumers":null})))["state"],"no_producer");
        assert_eq!(stream_info(Some(&json!({"producers":vec![json!({});65]})))["state"],"unknown");
        let mut bad=result("available",None,vec![json!({"id":"front"})]);attach_go2rtc(&mut bad,Some(&json!([])));assert_eq!(bad["go2rtc"]["state"],"unavailable");assert!(bad["cameras"][0].get("go2rtc").is_none());
    }
    #[test]fn malformed_go2rtc_cannot_report_negotiated_or_unconfigured(){
        for raw in [
            json!(null),json!("private"),
            json!({"producers":[null]}),json!({"consumers":[null]}),
            json!({"producers":[{"receivers":"private"}]}),
            json!({"producers":[{"receivers":vec![Value::Null;65]}]}),
            json!({"producers":[{"receivers":[null]}]}),
            json!({"producers":[{"receivers":[{}]}]}),
            json!({"producers":[{"receivers":[{"codec":{"codec_name":"private"}}]}]})
        ]{
            let summary=stream_info(Some(&raw));assert_eq!(summary["state"],"unknown");assert_eq!(summary["codecs"],json!([]));
            assert!(!summary.to_string().contains("private"));
        }
        for receiver_list in [Value::Null,json!([])]{
            let summary=stream_info(Some(&json!({"producers":[{"receivers":receiver_list}]})));
            assert_eq!(summary["state"],"configured");
        }
        assert_eq!(stream_info(None)["state"],"not_configured");
        let v=json!({"producers":[{"receivers":[{},{"codec":{"codec_name":"aac"}}]}]});
        let summary=stream_info(Some(&v));assert_eq!(summary["state"],"negotiated");assert_eq!(summary["codecs"],json!(["AAC"]));
    }
    #[test]fn only_complete_frigate_http_representations_are_used(){
        use std::{io::{BufRead,BufReader,Write},net::TcpListener};
        let _=rustls::crypto::ring::default_provider().install_default();
        let client=reqwest::blocking::Client::builder().no_proxy().timeout(Duration::from_secs(2)).build().unwrap();
        for (status,range,ok) in [
            ("200 OK","",true),
            ("206 Partial Content","Content-Range: bytes 0-1/8\r\n",false),
            ("200 OK","Content-Range: bytes 0-1/8\r\n",false),
        ]{
            let listener=TcpListener::bind("127.0.0.1:0").unwrap();let port=listener.local_addr().unwrap().port();
            let server=std::thread::spawn(move||{
                let (mut sock,_)=listener.accept().unwrap();
                sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut reader=BufReader::new(&mut sock);
                loop{let mut line=String::new();if reader.read_line(&mut line).unwrap()==0||line=="\r\n"{break}}
                drop(reader);
                write!(sock,"HTTP/1.1 {status}\r\nContent-Length: 2\r\n{range}Connection: close\r\n\r\n{{}}").unwrap();
            });
            assert_eq!(read(&client,port,"stats",16).is_ok(),ok);server.join().unwrap();
        }
    }
    #[test]fn frame_validation(){for s in ["","../x","a/b","a?x","%2f","a.b"]{assert!(!camera_id(s));}assert!(camera_id("front_01"));assert!(!jpeg(b"<html>"));assert!(jpeg(&[0xff,0xd8,0xff,0xd9]));assert!(matches!(frame(false,"front"),Err(FrameError::Disabled)));assert!(matches!(frame(true,"../x"),Err(FrameError::Invalid)));}
    #[test]fn version_safe(){assert_eq!(version(b"0.18.2-abcdef\n").as_deref(),Some("0.18.2-abcdef"));assert!(version(b"<html>").is_none());assert_eq!(probe(false)["state"],"preview_disabled");}
}

// Read only aggregate stats. Never hold a SQLite write transaction during HTTP.
pub(crate) fn alert_stats(db:&rusqlite::Connection)->Option<Vec<Value>> {
    let port=port(&std::env::var("TUYA_FRIGATE_PORT").ok()?)?;
    let enabled=|sql| db.query_row(sql,[],|r|r.get::<_,bool>(0)).unwrap_or(false);
    if !enabled("SELECT EXISTS(SELECT 1 FROM alert_rules WHERE enabled=1 AND source LIKE 'camera:%')")
        && !enabled("SELECT EXISTS(SELECT 1 FROM compound_alert_rules WHERE enabled=1 AND instr(definition,'camera:')>0)") {return None}
    let _guard=PROBE.try_lock().ok()?;
    let client=reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never()).timeout(Duration::from_millis(750)).build().ok()?;
    let raw=read(&client,port,"stats",MAX_STATS).ok()?;
    camera_rows(&serde_json::from_slice(&raw).ok()?)
}

pub(crate) fn live_registered(c:&rusqlite::Connection,id:&str)->rusqlite::Result<bool>{
    if !camera_id(id) || !c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='camera_registry')",[],|r|r.get::<_,bool>(0))?{return Ok(false)}
    c.query_row("SELECT EXISTS(SELECT 1 FROM camera_registry WHERE id=?1 AND enabled=1 AND archived=0)",[id],|r|r.get(0))
}

#[test]
fn frame_requires_live_registry_entry(){
    let c=rusqlite::Connection::open_in_memory().unwrap();
    assert!(!live_registered(&c,"front").unwrap());
    c.execute_batch("CREATE TABLE camera_registry(id,enabled,archived); INSERT INTO camera_registry VALUES('front',1,0),('old',1,1),('off',0,0)").unwrap();
    for id in ["missing","old","off","../front"]{assert!(!live_registered(&c,id).unwrap());}
    assert!(live_registered(&c,"front").unwrap());
    c.execute("UPDATE camera_registry SET enabled=0 WHERE id='front'",[]).unwrap();
    assert!(!live_registered(&c,"front").unwrap());
}
