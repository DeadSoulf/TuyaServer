//! Administrator-only video: fixed loopback go2rtc MSE and recorded MP4 segments.
use super::*;
use axum::{extract::{Path as AxPath,Query,ws::{WebSocketUpgrade,WebSocket,Message}},body::Body};
use futures_util::{SinkExt,StreamExt};
use std::{io::Read,time::Duration};
use tokio::{sync::Semaphore,time::{timeout,Instant}};
use tokio_tungstenite::{connect_async_with_config,tungstenite::{Message as UpMessage,protocol::WebSocketConfig}};
static LIVE:Semaphore=Semaphore::const_new(16);
static ARCHIVE:Semaphore=Semaphore::const_new(4);
static TRANSCODE:Semaphore=Semaphore::const_new(1);
static EXPORT:Semaphore=Semaphore::const_new(1);
const MAX_EXPORT:usize=16*1024*1024;
const MAX_EXPORT_SECONDS:i64=60;
const MAX_SEGMENT:usize=64*1024*1024;
fn unavailable()->ApiError{ApiError(StatusCode::BAD_GATEWAY,"Видеоданные недоступны")}
fn invalid()->ApiError{ApiError(StatusCode::BAD_REQUEST,"Некорректные параметры видео")}
fn busy()->ApiError{ApiError(StatusCode::TOO_MANY_REQUESTS,"Лимит видеопотоков")}
fn camera(s:&str)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))}
fn port()->std::result::Result<u16,ApiError>{std::env::var("TUYA_FRIGATE_PORT").ok().and_then(|v|v.parse().ok()).filter(|p:&u16|*p>=1024).ok_or_else(unavailable)}
async fn authorize(app:Shared,h:HeaderMap,id:String,live:bool)->std::result::Result<(),ApiError>{
 // Video uses the same auth/storage worker pool but waits briefly so a grid's
 // simultaneous requests do not spuriously reject all but two tiles.
 let permit=timeout(Duration::from_secs(2),app.workers.clone().acquire_owned()).await.map_err(|_|busy())?.map_err(internal)?;
 tokio::task::spawn_blocking(move||{
  let _permit=permit;let db=Storage::open(&app.db).map_err(internal)?;
  if !app.production||principal(&app,db.connection(),&h)?.ok_or_else(unauth)?.role!="admin"{return Err(denied())}
  let c=db.connection();
  let table:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='camera_registry')",[],|r|r.get(0)).map_err(internal)?;
  if !table{return Err(ApiError(StatusCode::NOT_FOUND,"Камера не зарегистрирована"))}
  let found:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM camera_registry WHERE id=?1 AND (?2=0 OR (enabled=1 AND archived=0)))",rusqlite::params![id,live],|r|r.get(0)).map_err(internal)?;
  if !found{return Err(ApiError(StatusCode::NOT_FOUND,"Камера недоступна"))}
  Ok(())
 }).await.map_err(internal)?
}
fn client()->std::result::Result<reqwest::blocking::Client,ApiError>{
 let _=rustls::crypto::ring::default_provider().install_default();
 reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(15)).build().map_err(|_|unavailable())
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Window{after:i64,before:i64}
fn valid_time(t:i64)->bool{(946684800..=jiff::Timestamp::now().as_second().saturating_add(86400)).contains(&t)}
fn valid_window(q:&Window)->bool{valid_time(q.after)&&valid_time(q.before)&&q.before>q.after&&q.before-q.after<=90000}
fn archive_interval(start:f64,end:f64,after:i64,before:i64)->bool{
 start.is_finite()&&end.is_finite()&&end>start&&end-start<=120.0&&start<before as f64&&end>after as f64
}
fn timeline(raw:&Value,q:&Window)->Option<Value>{
 let rows=raw.as_array()?;if rows.len()>12000{return None}
 let mut result=Vec::new();
 for row in rows{
  let start=row.get("start_time")?.as_f64()?;let end=row.get("end_time")?.as_f64()?;
  if !archive_interval(start,end,q.after,q.before)||!valid_time(start.floor() as i64){continue}
  result.push(json!({"start":start,"end":end,"file":start.floor() as i64,"motion":row.get("motion").and_then(Value::as_u64).unwrap_or(0)>0}));
 }
 result.sort_by(|a,b|a["start"].as_f64().unwrap().total_cmp(&b["start"].as_f64().unwrap()));
 Some(json!({"segments":result}))
}
async fn recordings(State(app):State<Shared>,h:HeaderMap,AxPath(id):AxPath<String>,Query(q):Query<Window>)->ApiResult{
 if !camera(&id)||!valid_window(&q){return Err(invalid())}
 authorize(app.clone(),h.clone(),id.clone(),false).await?;let p=port()?;
 let permit=ARCHIVE.try_acquire().map_err(|_|busy())?;
 let check_id=id.clone();let result=tokio::task::spawn_blocking(move||->ApiResult{
  let r=client()?.get(format!("http://127.0.0.1:{p}/api/{id}/recordings?after={}&before={}",q.after,q.before)).send().map_err(|_|unavailable())?;
  if !r.status().is_success(){return Err(unavailable())}
  let mut bytes=Vec::new();r.take(8*1024*1024+1).read_to_end(&mut bytes).map_err(|_|unavailable())?;
  if bytes.len()>8*1024*1024{return Err(unavailable())}
  let raw=serde_json::from_slice(&bytes).map_err(|_|unavailable())?;
  timeline(&raw,&q).map(Json).ok_or_else(unavailable)
 }).await.map_err(internal)?;
 drop(permit);authorize(app,h,check_id,false).await?;result
}
fn export_path(id:&str,q:&Window)->Option<String>{
 if !camera(id)||!valid_window(q)||q.before-q.after>MAX_EXPORT_SECONDS||q.before>jiff::Timestamp::now().as_second(){return None}
 Some(format!("api/{id}/start/{}/end/{}/clip.mp4",q.after,q.before))
}
// Reject malformed or cut-off top-level MP4 boxes, including ftyp-only replies.
// This is structural validation, not a codec or exact time-range guarantee.
fn complete_mp4(data:&[u8])->bool{
 let mut pos=0usize;let(mut ftyp,mut moov,mut mdat)=(false,false,false);
 while pos<data.len(){
  let Some(head)=data.get(pos..pos.saturating_add(8))else{return false};
  let size=u32::from_be_bytes(head[..4].try_into().unwrap());
  let(kind,header,n)=if size==1{
   let Some(ext)=data.get(pos+8..pos+16)else{return false};
   (&head[4..8],16usize,u64::from_be_bytes(ext.try_into().unwrap()))
  }else if size==0{return false}else{(&head[4..8],8usize,u64::from(size))};
  let Ok(n)=usize::try_from(n)else{return false};
  if n<header||n>data.len()-pos{return false}
  if pos==0&&kind!=b"ftyp"{return false}
  match kind{b"ftyp"=>ftyp=n>=header+8,b"moov"=>moov=n>header,b"mdat"=>mdat|=n>header,_=>{}}
  pos+=n;
 }
 ftyp&&moov&&mdat
}
async fn export(State(app):State<Shared>,h:HeaderMap,AxPath(id):AxPath<String>,Query(q):Query<Window>)->std::result::Result<Response,ApiError>{
 let path=export_path(&id,&q).ok_or_else(invalid)?;
 authorize(app.clone(),h.clone(),id.clone(),false).await?;
 let p=port()?;let permit=EXPORT.try_acquire().map_err(|_|busy())?;
 let bytes=tokio::task::spawn_blocking(move||->std::result::Result<Vec<u8>,ApiError>{
  let _permit=permit;
  let r=client()?.get(format!("http://127.0.0.1:{p}/{path}")).send().map_err(|_|unavailable())?;
  if r.status()==StatusCode::NOT_FOUND||r.status()==StatusCode::BAD_REQUEST{return Err(ApiError(StatusCode::NOT_FOUND,"Запись за указанный период не найдена"))}
  if r.status()!=StatusCode::OK||r.headers().get(header::CONTENT_TYPE).and_then(|v|v.to_str().ok())!=Some("video/mp4"){return Err(unavailable())}
  let expected=r.content_length();if expected.is_some_and(|n|n==0||n>MAX_EXPORT as u64){return Err(unavailable())}
  let mut bytes=Vec::new();r.take(MAX_EXPORT as u64+1).read_to_end(&mut bytes).map_err(|_|unavailable())?;
  if bytes.len()>MAX_EXPORT||expected.is_some_and(|n|n!=bytes.len() as u64)||!complete_mp4(&bytes){return Err(unavailable())}
  Ok(bytes)
 }).await.map_err(internal)??;
 let filename=format!("attachment; filename=\"{id}-{}-{}.mp4\"",q.after,q.before);
 authorize(app,h,id,false).await?;
 Response::builder().status(StatusCode::OK).header(header::CONTENT_TYPE,"video/mp4").header(header::CONTENT_DISPOSITION,filename).header(header::CACHE_CONTROL,"no-store").header(header::X_CONTENT_TYPE_OPTIONS,"nosniff").body(Body::from(bytes)).map_err(internal)
}
fn segment_path(id:&str,ts:i64)->Option<String>{
 if !camera(id)||!valid_time(ts){return None}
 let t=jiff::Timestamp::from_second(ts).ok()?;
 Some(format!("recordings/{}/{id}/{}.mp4",t.strftime("%Y-%m-%d/%H"),t.strftime("%M.%S")))
}
fn valid_range(s:&str)->bool{
 let Some((a,b))=s.strip_prefix("bytes=").and_then(|s|s.split_once('-'))else{return false};
 let val=|x:&str|x.is_empty()||x.len()<=12&&x.bytes().all(|b|b.is_ascii_digit())&&x.parse::<u64>().is_ok();
 (!a.is_empty()||!b.is_empty())&&val(a)&&val(b)&&(a.is_empty()||b.is_empty()||a.parse::<u64>().unwrap()<=b.parse::<u64>().unwrap())
}
async fn segment(State(app):State<Shared>,h:HeaderMap,AxPath((id,ts)):AxPath<(String,i64)>)->std::result::Result<Response,ApiError>{
 let path=segment_path(&id,ts).ok_or_else(invalid)?;
 let range=h.get(header::RANGE).map(|v|v.to_str().ok().filter(|v|valid_range(v)).map(str::to_owned).ok_or_else(invalid)).transpose()?;
 authorize(app.clone(),h.clone(),id.clone(),false).await?;let p=port()?;
 let permit=ARCHIVE.try_acquire().map_err(|_|busy())?;
 let _=rustls::crypto::ring::default_provider().install_default();
 let client=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(20)).build().map_err(|_|unavailable())?;
 let mut r=client.get(format!("http://127.0.0.1:{p}/{path}"));if let Some(range)=range{r=r.header(header::RANGE,range)}
 let r=r.send().await.map_err(|_|unavailable())?;let status=r.status();
 if status==StatusCode::NOT_FOUND{return Err(ApiError(StatusCode::NOT_FOUND,"Фрагмент не найден"))}
 if status==StatusCode::RANGE_NOT_SATISFIABLE{return Err(ApiError(StatusCode::RANGE_NOT_SATISFIABLE,"Диапазон недоступен"))}
 if !matches!(status,StatusCode::OK|StatusCode::PARTIAL_CONTENT)||r.headers().get(header::CONTENT_TYPE).and_then(|v|v.to_str().ok())!=Some("video/mp4"){return Err(unavailable())}
 let len=r.content_length().filter(|n|*n>0&&*n<=MAX_SEGMENT as u64).ok_or_else(unavailable)?;
 let range=r.headers().get(header::CONTENT_RANGE).cloned();
 if status==StatusCode::PARTIAL_CONTENT&&range.is_none(){return Err(unavailable())}
 authorize(app,h,id,false).await?;
 // Keep the semaphore permit for the entire HTTP response (including slow clients).
 let stream=futures_util::stream::unfold((r,permit,len),|(mut r,permit,left)|async move{
  if left==0{return None}
  match r.chunk().await{
   Ok(Some(b)) if b.len() as u64<=left=>{let remain=left-b.len() as u64;Some((Ok::<_,std::io::Error>(b),(r,permit,remain)))},
   _=>Some((Err(std::io::Error::other("recording interrupted")),(r,permit,0)))
  }
 });
 let mut out=Response::builder().status(status).header(header::CONTENT_TYPE,"video/mp4").header(header::CONTENT_LENGTH,len).header(header::ACCEPT_RANGES,"bytes");
 if let Some(v)=range{out=out.header(header::CONTENT_RANGE,v)}
 out.body(Body::from_stream(stream)).map_err(internal)
}
struct Scratch(std::path::PathBuf);
impl Drop for Scratch{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
fn compatible_file(path:&str,p:u16)->std::result::Result<Vec<u8>,ApiError>{
 use std::{fs,os::unix::fs::DirBuilderExt,process::{Command,Stdio},io::Write};
 let mut random=[0u8;16];getrandom::getrandom(&mut random).map_err(internal)?;
 let dir=std::env::temp_dir().join(format!("tuya-video-{}",hex::encode(random)));
 fs::DirBuilder::new().mode(0o700).create(&dir).map_err(internal)?;
 let _cleanup=Scratch(dir.clone());let input=dir.join("source.mp4");let output=dir.join("compatible.mp4");
 let r=client()?.get(format!("http://127.0.0.1:{p}/{path}")).send().map_err(|_|unavailable())?;
 if r.status()==StatusCode::NOT_FOUND{return Err(ApiError(StatusCode::NOT_FOUND,"Фрагмент не найден"))}
 if !r.status().is_success()||r.headers().get(header::CONTENT_TYPE).and_then(|v|v.to_str().ok())!=Some("video/mp4"){return Err(unavailable())}
 let len=r.content_length().filter(|n|*n>0&&*n<=MAX_SEGMENT as u64).ok_or_else(unavailable)?;
 let mut file=fs::File::create(&input).map_err(internal)?;
 let n=std::io::copy(&mut r.take(len+1),&mut file).map_err(|_|unavailable())?;
 if n!=len{return Err(unavailable())}file.flush().map_err(internal)?;drop(file);
 let mut child=Command::new("/usr/bin/ffmpeg").env_clear().env("PATH","/usr/bin:/bin")
  .args(["-nostdin","-hide_banner","-loglevel","error","-max_alloc","67108864","-threads","2","-filter_threads","1","-protocol_whitelist","file,pipe","-f","mov","-enable_drefs","0","-use_absolute_path","0","-i"])
  .arg(&input).args(["-map","0:v:0","-map","0:a:0?","-t","120","-vf","scale=1280:720:force_original_aspect_ratio=decrease:force_divisible_by=2","-c:v","libx264","-threads","2","-preset","ultrafast","-crf","24","-pix_fmt","yuv420p","-c:a","aac","-b:a","96k","-movflags","+faststart","-fs","16777216","-f","mp4"])
  .arg(&output).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|_|ApiError(StatusCode::SERVICE_UNAVAILABLE,"FFmpeg для совместимого архива недоступен"))?;
 let end=std::time::Instant::now()+Duration::from_secs(35);
 loop{match child.try_wait(){Ok(Some(status)) if status.success()=>break,Ok(Some(_))=>return Err(unavailable()),Ok(None) if std::time::Instant::now()<end=>std::thread::sleep(Duration::from_millis(100)),_=>{let _=child.kill();let _=child.wait();return Err(unavailable())}}}
 let size=fs::metadata(&output).map_err(|_|unavailable())?.len();if size<16||size>=16*1024*1024{return Err(unavailable())}
 let data=fs::read(output).map_err(|_|unavailable())?;if data.get(4..8)!=Some(b"ftyp"){return Err(unavailable())}Ok(data)
}
async fn compatible(State(app):State<Shared>,h:HeaderMap,AxPath((id,ts)):AxPath<(String,i64)>)->std::result::Result<Response,ApiError>{
 let path=segment_path(&id,ts).ok_or_else(invalid)?;authorize(app.clone(),h.clone(),id.clone(),false).await?;
 let p=port()?;let permit=TRANSCODE.try_acquire().map_err(|_|busy())?;
 let bytes=tokio::task::spawn_blocking(move||{let _permit=permit;compatible_file(&path,p)}).await.map_err(internal)??;
 authorize(app,h,id,false).await?;
 Ok(([(header::CONTENT_TYPE,"video/mp4"),(header::CACHE_CONTROL,"no-store"),(header::X_CONTENT_TYPE_OPTIONS,"nosniff")],bytes).into_response())
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct LiveQuery{#[serde(default)]hevc:bool,#[serde(default)]stream:StreamChoice}
#[derive(Deserialize,Default,Clone,Copy)]#[serde(rename_all="lowercase")]enum StreamChoice{#[default]Main,Sub}
async fn live(State(app):State<Shared>,h:HeaderMap,AxPath(id):AxPath<String>,Query(q):Query<LiveQuery>,ws:WebSocketUpgrade)->std::result::Result<Response,ApiError>{
 if !camera(&id){return Err(invalid())}
 // Browser WebSockets carry cookies; require the exact same HTTPS Origin.
 let origin=h.get(header::ORIGIN).and_then(|v|v.to_str().ok());
 let host=h.get(header::HOST).and_then(|v|v.to_str().ok()).ok_or_else(denied)?;
 if origin!=Some(format!("https://{host}").as_str()){return Err(denied())}
 authorize(app.clone(),h.clone(),id.clone(),true).await?;
 let p=port()?;let permit=LIVE.try_acquire().map_err(|_|busy())?;
 let source=match q.stream{StreamChoice::Main=>id.clone(),StreamChoice::Sub=>{
  let check=id.clone();
  let _=work(app.clone(),move|_,db|{
   let available:bool=db.connection().query_row("SELECT EXISTS(SELECT 1 FROM camera_registry WHERE id=?1 AND sub_path<>'' AND enabled=1 AND archived=0)",[check],|r|r.get(0)).map_err(internal)?;
   if !available{return Err(ApiError(StatusCode::NOT_FOUND,"Дополнительный поток не настроен"))}Ok(Json(json!(true)))
  }).await?;
  format!("{id}_sub")
 }};

 Ok(ws.max_message_size(1024).max_frame_size(1024).on_upgrade(move|socket|async move{
  let _permit=permit;live_socket(socket,app,h,id,source,p,q.hevc).await;
 }))
}
async fn send(socket:&mut WebSocket,m:Message)->bool{matches!(timeout(Duration::from_secs(5),socket.send(m)).await,Ok(Ok(())))}
async fn live_socket(mut socket:WebSocket,app:Shared,h:HeaderMap,id:String,source:String,p:u16,hevc:bool){
 let config=WebSocketConfig::default().max_message_size(Some(4*1024*1024)).max_frame_size(Some(4*1024*1024));
 let endpoint=format!("ws://127.0.0.1:{p}/live/mse/api/ws?src={source}");
 let Ok(Ok((mut upstream,_)))=timeout(Duration::from_secs(5),connect_async_with_config(endpoint,Some(config),false)).await else{
  let _=send(&mut socket,Message::Text(r#"{"type":"error","value":"Поток go2rtc недоступен"}"#.into())).await;return
 };
 let codecs=if hevc{"hvc1.1.6.L153.B0,avc1.640029,avc1.64002A,avc1.640033"}else{"avc1.640029,avc1.64002A,avc1.640033"};
 let request=json!({"type":"mse","value":codecs}).to_string();
 if !matches!(timeout(Duration::from_secs(5),upstream.send(UpMessage::Text(request.into()))).await,Ok(Ok(()))){return}
 let deadline=Instant::now()+Duration::from_secs(300);
 let mut check=tokio::time::interval(Duration::from_secs(15));check.tick().await;
 loop{
  tokio::select!{
   _=tokio::time::sleep_until(deadline)=>break,
   _=check.tick()=>{if authorize(app.clone(),h.clone(),id.clone(),true).await.is_err(){break}},
   msg=socket.recv()=>match msg{Some(Ok(Message::Ping(b)))=>{if !send(&mut socket,Message::Pong(b)).await{break}},Some(Ok(Message::Pong(_)))=>{},_=>break},
   msg=upstream.next()=>match msg{
    Some(Ok(UpMessage::Binary(b)))=>{if b.len()>4*1024*1024||!send(&mut socket,Message::Binary(b)).await{break}},
    Some(Ok(UpMessage::Text(t)))=>{
     if t.len()>1024{break}
     let Ok(v)=serde_json::from_str::<Value>(&t)else{break};
     if v["type"]=="mse"{
      let Some(m)=v["value"].as_str().filter(|s|s.len()<256&&s.starts_with("video/mp4;")&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b"/;=.,\" -_".contains(&b)))else{break};
      if !send(&mut socket,Message::Text(json!({"type":"mse","value":m}).to_string().into())).await{break}
     }else if v["type"]=="error"{let _=send(&mut socket,Message::Text(r#"{"type":"error","value":"go2rtc не может открыть поток"}"#.into())).await;break}
    },
    Some(Ok(UpMessage::Ping(b)))=>{if !matches!(timeout(Duration::from_secs(5),upstream.send(UpMessage::Pong(b))).await,Ok(Ok(()))){break}},
    Some(Ok(UpMessage::Pong(_)))=>{},
    _=>break
   }
  }
 }
 let _=timeout(Duration::from_secs(1),upstream.close(None)).await;
}
fn archive_mount(root_dev:u64,archive_dev:u64,frigate_dev:u64,archive_dir:bool,frigate_dir:bool)->bool{
 archive_dir&&frigate_dir&&root_dev!=archive_dev&&archive_dev==frigate_dev
}
fn storage_warning(pct:u64)->&'static str{if pct>=95{"critical"}else if pct>=85{"high"}else{"ok"}}
async fn storage_status(State(app):State<Shared>,h:HeaderMap)->ApiResult{
 work(app,move|a,db|{
  if !a.production||principal(a,db.connection(),&h)?.ok_or_else(unauth)?.role!="admin"{return Err(denied())}
  let path=std::path::Path::new("/mnt/video-archive");
  use std::os::unix::fs::MetadataExt;
  let mounted=std::fs::symlink_metadata(path).ok().zip(std::fs::metadata("/").ok()).zip(std::fs::symlink_metadata(path.join("frigate")).ok()).is_some_and(|((a,b),f)|archive_mount(b.dev(),a.dev(),f.dev(),a.is_dir(),f.is_dir()));
  if !mounted{return Ok(Json(json!({"mounted":false,"warning":"archive_unavailable"})))}
  let Ok(s)=rustix::fs::statvfs(path)else{return Ok(Json(json!({"mounted":false,"warning":"archive_unavailable"})))};
  let total=s.f_blocks.checked_mul(s.f_frsize).ok_or_else(unavailable)?;
  let free=s.f_bavail.checked_mul(s.f_frsize).ok_or_else(unavailable)?;
  let used=total.saturating_sub(s.f_bfree.checked_mul(s.f_frsize).ok_or_else(unavailable)?);
  let usable=used.saturating_add(free);if usable==0{return Ok(Json(json!({"mounted":false,"warning":"archive_unavailable"})))}let pct=(u128::from(used)*100/u128::from(usable)) as u64;
  Ok(Json(json!({"mounted":true,"total_bytes":total,"available_bytes":free,"used_bytes":used,"used_percent":pct,"warning":storage_warning(pct)})))
 }).await
}
pub(super) fn routes()->Router<Shared>{Router::new().route("/api/video/storage",get(storage_status)).route("/api/video/{id}/live",get(live)).route("/api/video/{id}/recordings",get(recordings)).route("/api/video/{id}/export",get(export)).route("/api/video/{id}/segment/{ts}",get(segment)).route("/api/video/{id}/compatible/{ts}",get(compatible))}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn export_bounds_and_mp4(){
  let q=Window{after:1577836800,before:1577836860};
  assert_eq!(export_path("fixture_cam",&q).as_deref(),Some("api/fixture_cam/start/1577836800/end/1577836860/clip.mp4"));
  assert!(export_path("../bad",&q).is_none());
  assert!(export_path("fixture_cam",&Window{after:q.after,before:q.before+1}).is_none());
  assert!(export_path("fixture_cam",&Window{after:q.before,before:q.after}).is_none());
  let mut data=vec![];
  for (name,payload) in [(b"ftyp",b"isom0000".as_slice()),(b"moov",b"x".as_slice()),(b"mdat",b"x".as_slice())]{
   data.extend_from_slice(&((8+payload.len()) as u32).to_be_bytes());data.extend_from_slice(name);data.extend_from_slice(payload);
  }
  assert!(complete_mp4(&data));assert!(!complete_mp4(&data[..data.len()-1]));assert!(!complete_mp4(&data[..16]));
  data[..4].copy_from_slice(&0u32.to_be_bytes());assert!(!complete_mp4(&data));
 }
 #[test]fn archive_mount_missing_or_wrong_device(){
  assert!(archive_mount(1,2,2,true,true));
  for (r,a,f,ad,fd) in [(1,1,1,true,true),(1,2,3,true,true),(1,2,2,false,true),(1,2,2,true,false)]{assert!(!archive_mount(r,a,f,ad,fd))}
 }
 #[test]fn safe_segment_and_range(){assert_eq!(segment_path("front",1577836835).as_deref(),Some("recordings/2020-01-01/00/front/00.35.mp4"));assert!(segment_path("../x",1577836835).is_none());for s in ["bytes=0-","bytes=1-9","bytes=-1024"]{assert!(valid_range(s))}for s in ["bytes=1-0","bytes=1-2,4-5","bytes=-","bytes=abc-1"]{assert!(!valid_range(s))}}
 #[test]fn archive_interval_boundaries(){
  assert!(!archive_interval(90.0,100.0,100,200));
  assert!(!archive_interval(200.0,210.0,100,200));
  assert!(archive_interval(99.5,100.5,100,200));
  assert!(archive_interval(199.5,200.5,100,200));
  assert!(!archive_interval(f64::NAN,150.0,100,200));
  assert!(!archive_interval(120.0,120.0,100,200));
  assert!(!archive_interval(100.0,221.0,100,300));
 }
 #[test]fn archive_projection_order_and_edges(){
  let q=Window{after:1577836800,before:1577836900};
  let v=json!([
   {"start_time":1577836900,"end_time":1577836910},
   {"start_time":1577836895,"end_time":1577836905},
   {"start_time":1577836790,"end_time":1577836800},
   {"start_time":1577836805,"end_time":1577836815}
  ]);
  let r=timeline(&v,&q).unwrap();
  let rows=r["segments"].as_array().unwrap();
  assert_eq!(rows.len(),2);
  assert_eq!(rows[0]["file"],1577836805);
  assert_eq!(rows[1]["file"],1577836895);
 }
 #[test]fn archive_storage_warning_thresholds(){
  for (pct,expected) in [(0,"ok"),(84,"ok"),(85,"high"),(94,"high"),(95,"critical"),(100,"critical")]{assert_eq!(storage_warning(pct),expected)}
 }
 #[test]fn bounded_projection(){let q=Window{after:1577836800,before:1577836900};let v=json!([{"start_time":1577836835,"end_time":1577836845.1,"motion":1,"id":"secret","path":"/private"}]);let r=timeline(&v,&q).unwrap();assert_eq!(r["segments"][0]["file"],1577836835);assert!(!r.to_string().contains("secret"));assert!(valid_window(&q));assert!(!valid_window(&Window{after:1577836800,before:1577936800}));}
}

