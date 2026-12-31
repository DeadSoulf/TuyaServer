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
// Noise v1 has a 5 MiB response ceiling. Leave room for its envelope.
const MAX_MOBILE_CLIP:usize=4*1024*1024;
fn unavailable()->ApiError{ApiError(StatusCode::BAD_GATEWAY,"Видеоданные недоступны")}
fn invalid()->ApiError{ApiError(StatusCode::BAD_REQUEST,"Некорректные параметры видео")}
fn busy()->ApiError{ApiError(StatusCode::TOO_MANY_REQUESTS,"Лимит видеопотоков")}
fn camera(s:&str)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))}
fn port()->std::result::Result<u16,ApiError>{std::env::var("TUYA_FRIGATE_PORT").ok().and_then(|v|v.parse().ok()).filter(|p:&u16|*p>=1024).ok_or_else(unavailable)}
async fn authorize(app:Shared,h:HeaderMap,id:String,live:bool)->std::result::Result<(),ApiError>{
 authorize_for(app,h,id,live,false).await
}
async fn authorize_for(app:Shared,h:HeaderMap,id:String,live:bool,mobile:bool)->std::result::Result<(),ApiError>{
 // Video uses the same auth/storage worker pool but waits briefly so a grid's
 // simultaneous requests do not spuriously reject all but two tiles.
 let permit=timeout(Duration::from_secs(2),app.workers.clone().acquire_owned()).await.map_err(|_|busy())?.map_err(internal)?;
 tokio::task::spawn_blocking(move||{
  let _permit=permit;let db=Storage::open(&app.db).map_err(internal)?;
  if !app.production{return Err(denied())}
  // Session, ACL and camera state must be read from the same SQLite snapshot.
  // Otherwise a replaced account could be authorized with its old session
  // and the new account's permissions. Validate again outside the snapshot.
  let authenticate=|c:&Connection|->std::result::Result<crate::auth::PublicAccount,ApiError>{
   if mobile{app.sessions.principal(c,&token(&h)?).map_err(internal)?.ok_or_else(unauthorized)}
   else{principal(&app,c,&h)?.ok_or_else(unauth)}
  };
  let c=db.connection();
  let tx=c.unchecked_transaction().map_err(internal)?;
  let u=authenticate(&tx)?;
  if !super::cameras::view_allowed(&tx,&u,&id).map_err(internal)?{return Err(denied())}
  let table:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='camera_registry')",[],|r|r.get(0)).map_err(internal)?;
  if !table{return Err(ApiError(StatusCode::NOT_FOUND,"Камера не зарегистрирована"))}
  let found:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM camera_registry WHERE id=?1 AND (?2=0 OR (enabled=1 AND archived=0)))",rusqlite::params![id,live],|r|r.get(0)).map_err(internal)?;
  if !found{return Err(ApiError(StatusCode::NOT_FOUND,"Камера недоступна"))}
  tx.commit().map_err(internal)?;
  if authenticate(c)?!=u{return Err(if mobile{unauthorized()}else{unauth()})}
  Ok(())
 }).await.map_err(internal)?
}
// Only an ordinary whole response can satisfy an archive request that did
// not ask for a range. A parseable partial response can otherwise look like
// a complete empty timeline or a valid but incomplete exported clip.
fn whole_archive_response(status:StatusCode,headers:&HeaderMap)->bool{
 status==StatusCode::OK&&!headers.contains_key(header::CONTENT_RANGE)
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
async fn recordings(State(app):State<Shared>,h:HeaderMap,AxPath(id):AxPath<String>,Query(q):Query<Window>)->ApiResult{recordings_for(app,h,id,q,false).await}
async fn mobile_recordings(State(app):State<Shared>,h:HeaderMap,AxPath(id):AxPath<String>,Query(q):Query<Window>)->ApiResult{recordings_for(app,h,id,q,true).await}
async fn recordings_for(app:Shared,h:HeaderMap,id:String,q:Window,mobile:bool)->ApiResult{
 if !camera(&id)||!valid_window(&q){return Err(invalid())}
 authorize_for(app.clone(),h.clone(),id.clone(),false,mobile).await?;let p=port()?;
 let permit=ARCHIVE.try_acquire().map_err(|_|busy())?;
 let check_id=id.clone();let result=tokio::task::spawn_blocking(move||->ApiResult{
  // Retain the concurrency slot even if the requesting client disconnects.
  let _permit=permit;
  let r=client()?.get(format!("http://127.0.0.1:{p}/api/{id}/recordings?after={}&before={}",q.after,q.before)).send().map_err(|_|unavailable())?;
  if !whole_archive_response(r.status(),r.headers()){return Err(unavailable())}
  let mut bytes=Vec::new();r.take(8*1024*1024+1).read_to_end(&mut bytes).map_err(|_|unavailable())?;
  if bytes.len()>8*1024*1024{return Err(unavailable())}
  let raw=serde_json::from_slice(&bytes).map_err(|_|unavailable())?;
  timeline(&raw,&q).map(Json).ok_or_else(unavailable)
 }).await.map_err(internal)?;
 authorize_for(app,h,check_id,false,mobile).await?;result
}
// Strict camera/window projection for Frigate object events. Motion intervals
// remain in recordings(); absence of object events is not proof of no motion.
fn object_events(raw:&Value,id:&str,q:&Window)->Option<Value>{
 let rows=raw.as_array()?;if rows.len()>100{return None}
 let mut events=Vec::new();
 for e in rows{
  if e["camera"].as_str()!=Some(id){continue}
  let Some(start)=e["start_time"].as_f64().filter(|t|t.is_finite()&&*t>=q.after as f64&&*t<q.before as f64)else{continue};
  let Some(label)=e["label"].as_str().filter(|s|!s.is_empty()&&s.len()<=64&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'||b==b'-'))else{continue};
  let end=e["end_time"].as_f64().filter(|t|t.is_finite()&&*t>=start&&*t<=jiff::Timestamp::now().as_second() as f64+60.0);
  let score=e.pointer("/data/top_score").or_else(||e.get("top_score")).and_then(Value::as_f64).filter(|n|n.is_finite()&&*n>=0.0&&*n<=1.0);
  events.push(json!({"start":start,"end":end,"label":label,"score":score,"recording":e["has_clip"].as_bool()}));
 }
 events.sort_by(|a,b|b["start"].as_f64().unwrap().total_cmp(&a["start"].as_f64().unwrap()));
 Some(json!({"events":events,"limited":rows.len()==100,"read_only":true}))
}
async fn web_object_events(State(app):State<Shared>,h:HeaderMap,AxPath(id):AxPath<String>,Query(q):Query<Window>)->ApiResult{events_for(app,h,id,q,false).await}
async fn mobile_object_events(State(app):State<Shared>,h:HeaderMap,AxPath(id):AxPath<String>,Query(q):Query<Window>)->ApiResult{events_for(app,h,id,q,true).await}
async fn events_for(app:Shared,h:HeaderMap,id:String,q:Window,mobile:bool)->ApiResult{
 if !camera(&id)||!valid_window(&q){return Err(invalid())}
 authorize_for(app.clone(),h.clone(),id.clone(),false,mobile).await?;
 let p=port()?;let permit=ARCHIVE.try_acquire().map_err(|_|busy())?;let camera=id.clone();
 let result=tokio::task::spawn_blocking(move||->ApiResult{
  let _permit=permit;
  let response=client()?.get(format!("http://127.0.0.1:{p}/api/events?camera={camera}&after={}&before={}&limit=100&include_thumbnails=0",q.after,q.before)).send().map_err(|_|unavailable())?;
  if !whole_archive_response(response.status(),response.headers()){return Err(unavailable())}
  let mut bytes=Vec::new();response.take(1024*1024+1).read_to_end(&mut bytes).map_err(|_|unavailable())?;
  if bytes.len()>1024*1024{return Err(unavailable())}
  let raw=serde_json::from_slice(&bytes).map_err(|_|unavailable())?;
  object_events(&raw,&camera,&q).map(Json).ok_or_else(unavailable)
 }).await.map_err(internal)?;
 authorize_for(app,h,id,false,mobile).await?;result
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
async fn export(State(app):State<Shared>,h:HeaderMap,AxPath(id):AxPath<String>,Query(q):Query<Window>)->std::result::Result<Response,ApiError>{export_for(app,h,id,q,false).await}
async fn mobile_export(State(app):State<Shared>,h:HeaderMap,AxPath(id):AxPath<String>,Query(q):Query<Window>)->std::result::Result<Response,ApiError>{export_for(app,h,id,q,true).await}
async fn export_for(app:Shared,h:HeaderMap,id:String,q:Window,mobile:bool)->std::result::Result<Response,ApiError>{
 let limit=if mobile{MAX_MOBILE_CLIP}else{MAX_EXPORT};
 let path=export_path(&id,&q).ok_or_else(invalid)?;
 authorize_for(app.clone(),h.clone(),id.clone(),false,mobile).await?;
 let p=port()?;let permit=EXPORT.try_acquire().map_err(|_|busy())?;
 let bytes=tokio::task::spawn_blocking(move||->std::result::Result<Vec<u8>,ApiError>{
  let _permit=permit;
  let r=client()?.get(format!("http://127.0.0.1:{p}/{path}")).send().map_err(|_|unavailable())?;
  if r.status()==StatusCode::NOT_FOUND||r.status()==StatusCode::BAD_REQUEST{return Err(ApiError(StatusCode::NOT_FOUND,"Запись за указанный период не найдена"))}
  if !whole_archive_response(r.status(),r.headers())||r.headers().get(header::CONTENT_TYPE).and_then(|v|v.to_str().ok())!=Some("video/mp4"){return Err(unavailable())}
  let expected=r.content_length();if expected.is_some_and(|n|n==0||n>limit as u64){return Err(unavailable())}
  let mut bytes=Vec::new();r.take(limit as u64+1).read_to_end(&mut bytes).map_err(|_|unavailable())?;
  if bytes.len()>limit||expected.is_some_and(|n|n!=bytes.len() as u64)||!complete_mp4(&bytes){return Err(unavailable())}
  Ok(bytes)
 }).await.map_err(internal)??;
 let filename=format!("attachment; filename=\"{id}-{}-{}.mp4\"",q.after,q.before);
 authorize_for(app,h,id,false,mobile).await?;
 Response::builder().status(StatusCode::OK).header(header::CONTENT_TYPE,"video/mp4").header(header::CONTENT_DISPOSITION,filename).header(header::CACHE_CONTROL,"no-store").header(header::X_CONTENT_TYPE_OPTIONS,"nosniff").body(Body::from(bytes)).map_err(internal)
}
fn segment_path(id:&str,ts:i64)->Option<String>{
 if !camera(id)||!valid_time(ts){return None}
 let t=jiff::Timestamp::from_second(ts).ok()?;
 Some(format!("recordings/{}/{id}/{}.mp4",t.strftime("%Y-%m-%d/%H"),t.strftime("%M.%S")))
}
fn parse_range(s:&str)->Option<(Option<u64>,Option<u64>)>{
 let (a,b)=s.strip_prefix("bytes=")?.split_once('-')?;
 let num=|x:&str|->Option<Option<u64>>{
  if x.is_empty(){return Some(None)}
  if x.len()>12||!x.bytes().all(|b|b.is_ascii_digit()){return None}
  Some(Some(x.parse().ok()?))
 };
 let (a,b)=(num(a)?,num(b)?);
 match (a,b){(None,None)|(None,Some(0))=>None,(Some(a),Some(b)) if a>b=>None,_=>Some((a,b))}
}
fn valid_range(s:&str)->bool{parse_range(s).is_some()}
// A mismatched upstream range corrupts the native/browser seek position.
// Validate the single-range representation before streaming any bytes.
fn matching_content_range(request:&str,response:&str,len:u64)->bool{
 let Some((a,b))=parse_range(request)else{return false};
 let Some((interval,total))=response.strip_prefix("bytes ").and_then(|s|s.split_once('/'))else{return false};
 let Some((first,last))=interval.split_once('-')else{return false};
 let number=|x:&str|->Option<u64>{if x.is_empty()||!x.bytes().all(|b|b.is_ascii_digit()){return None}x.parse().ok()};
 let (Some(first),Some(last),Some(total))=(number(first),number(last),number(total))else{return false};
 // len is bounded independently by the segment handler.
 if total==0||first>last||last>=total||last-first+1!=len{return false}
 let expected=match (a,b){
  (Some(start),Some(end))=>(start,end.min(total-1)),
  (Some(start),None)=>(start,total-1),
  (None,Some(suffix))=>(total.saturating_sub(suffix),total-1),
  (None,None)=>return false
 };
 (first,last)==expected
}
async fn segment(State(app):State<Shared>,h:HeaderMap,AxPath((id,ts)):AxPath<(String,i64)>)->std::result::Result<Response,ApiError>{
 let path=segment_path(&id,ts).ok_or_else(invalid)?;
 let range=h.get(header::RANGE).map(|v|v.to_str().ok().filter(|v|valid_range(v)).map(str::to_owned).ok_or_else(invalid)).transpose()?;
 authorize(app.clone(),h.clone(),id.clone(),false).await?;let p=port()?;
 let permit=ARCHIVE.try_acquire().map_err(|_|busy())?;
 let _=rustls::crypto::ring::default_provider().install_default();
 let client=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(20)).build().map_err(|_|unavailable())?;
 let mut r=client.get(format!("http://127.0.0.1:{p}/{path}"));if let Some(range)=range.as_deref(){r=r.header(header::RANGE,range)}
 let r=r.send().await.map_err(|_|unavailable())?;let status=r.status();
 if status==StatusCode::NOT_FOUND{return Err(ApiError(StatusCode::NOT_FOUND,"Фрагмент не найден"))}
 if status==StatusCode::RANGE_NOT_SATISFIABLE{return Err(ApiError(StatusCode::RANGE_NOT_SATISFIABLE,"Диапазон недоступен"))}
 if !matches!(status,StatusCode::OK|StatusCode::PARTIAL_CONTENT)||r.headers().get(header::CONTENT_TYPE).and_then(|v|v.to_str().ok())!=Some("video/mp4"){return Err(unavailable())}
 let len=r.content_length().filter(|n|*n>0&&*n<=MAX_SEGMENT as u64).ok_or_else(unavailable)?;
 let content_range=r.headers().get(header::CONTENT_RANGE).cloned();
 if status==StatusCode::PARTIAL_CONTENT{
  if !range.as_deref().zip(content_range.as_ref().and_then(|v|v.to_str().ok())).is_some_and(|(request,response)|matching_content_range(request,response,len)){return Err(unavailable())}
 }else if content_range.is_some(){return Err(unavailable())}
 authorize(app.clone(),h.clone(),id.clone(),false).await?;
 // Keep the semaphore permit for the entire HTTP response (including slow clients).
 // Recheck on both sides of a potentially slow upstream read; the client may
 // also pause consumption of the body between two chunks.
 let stream=futures_util::stream::unfold((r,permit,len,app,h,id,Instant::now()),|(mut r,permit,left,app,h,id,mut checked)|async move{
  if left==0{return None}
  if checked.elapsed()>=Duration::from_secs(15){
   if authorize(app.clone(),h.clone(),id.clone(),false).await.is_err(){return Some((Err(std::io::Error::other("recording authorization ended")),(r,permit,0,app,h,id,checked)))}
   checked=Instant::now();
  }
  let chunk=r.chunk().await;
  if checked.elapsed()>=Duration::from_secs(15){
   if authorize(app.clone(),h.clone(),id.clone(),false).await.is_err(){return Some((Err(std::io::Error::other("recording authorization ended")),(r,permit,0,app,h,id,checked)))}
   checked=Instant::now();
  }
  match chunk{
   Ok(Some(b)) if b.len() as u64<=left=>{let remain=left-b.len() as u64;Some((Ok::<_,std::io::Error>(b),(r,permit,remain,app,h,id,checked)))},
   _=>Some((Err(std::io::Error::other("recording interrupted")),(r,permit,0,app,h,id,checked)))
  }
 });
 let mut out=Response::builder().status(status).header(header::CONTENT_TYPE,"video/mp4").header(header::CONTENT_LENGTH,len).header(header::ACCEPT_RANGES,"bytes");
 if let Some(v)=content_range{out=out.header(header::CONTENT_RANGE,v)}
 out.body(Body::from_stream(stream)).map_err(internal)
}
async fn mobile_segment(State(app):State<Shared>,h:HeaderMap,AxPath((id,ts)):AxPath<(String,i64)>)->std::result::Result<Response,ApiError>{
 let path=segment_path(&id,ts).ok_or_else(invalid)?;
 authorize_for(app.clone(),h.clone(),id.clone(),false,true).await?;
 let p=port()?;let permit=ARCHIVE.try_acquire().map_err(|_|busy())?;
 let bytes=tokio::task::spawn_blocking(move||->std::result::Result<Vec<u8>,ApiError>{
  let _permit=permit;
  let r=client()?.get(format!("http://127.0.0.1:{p}/{path}")).send().map_err(|_|unavailable())?;
  if r.status()==StatusCode::NOT_FOUND{return Err(ApiError(StatusCode::NOT_FOUND,"Фрагмент не найден"))}
  if !whole_archive_response(r.status(),r.headers())||r.headers().get(header::CONTENT_TYPE).and_then(|v|v.to_str().ok())!=Some("video/mp4"){return Err(unavailable())}
  let len=r.content_length().filter(|n|*n>0).ok_or_else(unavailable)?;
  if len>MAX_MOBILE_CLIP as u64{return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE,"Фрагмент превышает 4 МиБ; выберите короткий клип"))}
  let mut bytes=Vec::new();r.take(len+1).read_to_end(&mut bytes).map_err(|_|unavailable())?;
  if bytes.len() as u64!=len||!complete_mp4(&bytes){return Err(unavailable())}
  Ok(bytes)
 }).await.map_err(internal)??;
 authorize_for(app,h,id,false,true).await?;
 Ok(([(header::CONTENT_TYPE,"video/mp4"),(header::CACHE_CONTROL,"no-store"),(header::X_CONTENT_TYPE_OPTIONS,"nosniff")],bytes).into_response())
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
 if !whole_archive_response(r.status(),r.headers())||r.headers().get(header::CONTENT_TYPE).and_then(|v|v.to_str().ok())!=Some("video/mp4"){return Err(unavailable())}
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
 let data=fs::read(output).map_err(|_|unavailable())?;if !complete_mp4(&data){return Err(unavailable())}Ok(data)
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
// Request AAC-LC on the same connection as video. Audio is optional and
// go2rtc can still return a video-only MIME for silent cameras.
fn live_codecs(hevc:bool)->&'static str{
 if hevc{"hvc1.1.6.L153.B0,avc1.640029,avc1.64002A,avc1.640033,mp4a.40.2"}
 else{"avc1.640029,avc1.64002A,avc1.640033,mp4a.40.2"}
}
async fn live_socket(mut socket:WebSocket,app:Shared,h:HeaderMap,id:String,source:String,p:u16,hevc:bool){
 let config=WebSocketConfig::default().max_message_size(Some(4*1024*1024)).max_frame_size(Some(4*1024*1024));
 let endpoint=format!("ws://127.0.0.1:{p}/live/mse/api/ws?src={source}");
 let Ok(Ok((mut upstream,_)))=timeout(Duration::from_secs(5),connect_async_with_config(endpoint,Some(config),false)).await else{
  let _=send(&mut socket,Message::Text(r#"{"type":"error","value":"Поток go2rtc недоступен"}"#.into())).await;return
 };
 let codecs=live_codecs(hevc);
 let request=json!({"type":"mse","value":codecs}).to_string();
 if !matches!(timeout(Duration::from_secs(5),upstream.send(UpMessage::Text(request.into()))).await,Ok(Ok(()))){return}
 // The upstream handshake may have taken several seconds. A revoked
 // browser session must not receive the first frame before the next tick.
 if authorize(app.clone(),h.clone(),id.clone(),true).await.is_err(){
  let _=timeout(Duration::from_secs(1),upstream.close(None)).await;return
 }
 let deadline=Instant::now()+Duration::from_secs(300);
 let mut check=tokio::time::interval(Duration::from_secs(15));check.tick().await;
 // Control frames cannot keep a stalled video subscription open forever.
 let mut media_deadline=Instant::now()+Duration::from_secs(12);
 let mut first_media=true;
 loop{
  tokio::select!{
   _=tokio::time::sleep_until(deadline)=>break,
   _=tokio::time::sleep_until(media_deadline)=>break,
   _=check.tick()=>{if authorize(app.clone(),h.clone(),id.clone(),true).await.is_err(){break}},
   msg=socket.recv()=>match msg{Some(Ok(Message::Ping(b)))=>{if !send(&mut socket,Message::Pong(b)).await{break}},Some(Ok(Message::Pong(_)))=>{},_=>break},
   msg=upstream.next()=>match msg{
    Some(Ok(UpMessage::Binary(b)))=>{
     if first_media{
      if authorize(app.clone(),h.clone(),id.clone(),true).await.is_err(){break}
      first_media=false;
     }
     if b.is_empty()||b.len()>4*1024*1024||!send(&mut socket,Message::Binary(b)).await{break}
     media_deadline=Instant::now()+Duration::from_secs(12);},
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
async fn mobile_live(State(app):State<Shared>,h:HeaderMap,AxPath(id):AxPath<String>,Query(q):Query<LiveQuery>)->std::result::Result<Response,ApiError>{mobile_live_for(app,h,id,q,false).await}
async fn mobile_live_clip(State(app):State<Shared>,h:HeaderMap,AxPath(id):AxPath<String>,Query(q):Query<LiveQuery>)->std::result::Result<Response,ApiError>{mobile_live_for(app,h,id,q,true).await}
async fn mobile_live_for(app:Shared,h:HeaderMap,id:String,q:LiveQuery,clip:bool)->std::result::Result<Response,ApiError>{
 if !camera(&id){return Err(invalid())}
 // Native player can request the initial byte range. No random access in live.
 if h.get(header::RANGE).is_some_and(|v|v!="bytes=0-"){return Err(ApiError(StatusCode::RANGE_NOT_SATISFIABLE,"Прямой эфир не поддерживает перемотку"))}
 authorize_for(app.clone(),h.clone(),id.clone(),true,true).await?;
 let p=port()?;let permit=LIVE.try_acquire().map_err(|_|busy())?;
 let source=match q.stream{StreamChoice::Main=>id.clone(),StreamChoice::Sub=>{
  let check=id.clone();
  let _=work(app.clone(),move|_,db|{
   let available:bool=db.connection().query_row("SELECT EXISTS(SELECT 1 FROM camera_registry WHERE id=?1 AND sub_path<>'' AND enabled=1 AND archived=0)",[check],|r|r.get(0)).map_err(internal)?;
   if !available{return Err(ApiError(StatusCode::NOT_FOUND,"Дополнительный поток не настроен"))}Ok(Json(json!(true)))
  }).await?;format!("{id}_sub")
 }};
 let config=WebSocketConfig::default().max_message_size(Some(4*1024*1024)).max_frame_size(Some(4*1024*1024));
 let endpoint=format!("ws://127.0.0.1:{p}/live/mse/api/ws?src={source}");
 let (mut upstream,_)=timeout(Duration::from_secs(5),connect_async_with_config(endpoint,Some(config),false)).await.map_err(|_|unavailable())?.map_err(|_|unavailable())?;
 let codecs=live_codecs(q.hevc);
 timeout(Duration::from_secs(5),upstream.send(UpMessage::Text(json!({"type":"mse","value":codecs}).to_string().into()))).await.map_err(|_|unavailable())?.map_err(|_|unavailable())?;
 // Confirm upstream MIME before sending headers; never forward arbitrary text.
 let negotiate=async{
  loop{match upstream.next().await{
   Some(Ok(UpMessage::Text(t))) if t.len()<=1024=>{
    let v:Value=serde_json::from_str(&t).map_err(|_|unavailable())?;
    if v["type"]=="mse"&&v["value"].as_str().is_some_and(|m|m.len()<256&&m.starts_with("video/mp4;")&&(m.contains("avc1")||(q.hevc&&m.contains("hvc1")))){return Ok(())}
    return Err(unavailable())
   },
   Some(Ok(UpMessage::Ping(b)))=>upstream.send(UpMessage::Pong(b)).await.map_err(|_|unavailable())?,
   Some(Ok(UpMessage::Pong(_)))=>{},
   _=>return Err(unavailable())
  }}
 };
 timeout(Duration::from_secs(8),negotiate).await.map_err(|_|unavailable())??;
 authorize_for(app.clone(),h.clone(),id.clone(),true,true).await?;
 // Bounded independent live MP4 bursts fit the existing Noise request/response
 // protocol. Collect whole upstream messages; never return a partial MP4.
 if clip{
  let start=Instant::now();let end=start+Duration::from_secs(6);
  let mut data=Vec::new();
  loop{
   let wait=end.saturating_duration_since(Instant::now());if wait.is_zero(){break}
   match timeout(wait,upstream.next()).await{
    Ok(Some(Ok(UpMessage::Binary(b)))) if !b.is_empty()=>{
     if data.len().saturating_add(b.len())>MAX_MOBILE_CLIP{break}
     if data.is_empty()&&b.get(4..8)!=Some(b"ftyp"){return Err(unavailable())}
     data.extend_from_slice(&b);
     if (data.len()>=MAX_MOBILE_CLIP/2||start.elapsed()>=Duration::from_secs(2))&&complete_mp4(&data){break}
    },
    Ok(Some(Ok(UpMessage::Ping(b))))=>{timeout(wait,upstream.send(UpMessage::Pong(b))).await.map_err(|_|unavailable())?.map_err(|_|unavailable())?;},
    Ok(Some(Ok(UpMessage::Pong(_))))=>{},
    Ok(Some(Ok(UpMessage::Close(_))))|Ok(None)|Err(_)=>break,
    _=>return Err(unavailable())
   }
  }
  if !complete_mp4(&data){return Err(unavailable())}
  authorize_for(app,h,id,true,true).await?;
  return Ok(([(header::CONTENT_TYPE,"video/mp4"),(header::CACHE_CONTROL,"no-store"),(header::X_CONTENT_TYPE_OPTIONS,"nosniff")],data).into_response())
 }
 let deadline=Instant::now()+Duration::from_secs(300);
 let stream=futures_util::stream::unfold(Some((upstream,permit,app,h,id,deadline,Instant::now(),true)),|state|async move{
  let (mut up,permit,app,h,id,deadline,mut checked,mut first)=state?;
  let media_deadline=deadline.min(Instant::now()+Duration::from_secs(12));
  let result=async{
   loop{
    if Instant::now()>=deadline{return Ok(None)}
    if checked.elapsed()>=Duration::from_secs(15){
     authorize_for(app.clone(),h.clone(),id.clone(),true,true).await.map_err(|_|std::io::Error::other("video authorization ended"))?;checked=Instant::now();
    }
    let wait=media_deadline.saturating_duration_since(Instant::now());
    if wait.is_zero(){return Err(std::io::Error::other("video stalled"))}
    match timeout(wait,up.next()).await{
     Ok(Some(Ok(UpMessage::Binary(b)))) if !b.is_empty()&&b.len()<=4*1024*1024=>{
      if checked.elapsed()>=Duration::from_secs(15){authorize_for(app.clone(),h.clone(),id.clone(),true,true).await.map_err(|_|std::io::Error::other("video authorization ended"))?;checked=Instant::now();}
      if first{if b.get(4..8)!=Some(b"ftyp"){return Err(std::io::Error::other("missing MP4 initialization"))}first=false}
      return Ok(Some(b))
     },
     Ok(Some(Ok(UpMessage::Ping(b))))=>{timeout(Duration::from_secs(3),up.send(UpMessage::Pong(b))).await.map_err(|_|std::io::Error::other("video timeout"))?.map_err(|_|std::io::Error::other("video upstream"))?;},
     Ok(Some(Ok(UpMessage::Pong(_))))=>{},
     Ok(None)|Ok(Some(Ok(UpMessage::Close(_))))=>return Ok(None),
     _=>return Err(std::io::Error::other("video interrupted"))
    }
   }
  }.await;
  match result{Ok(Some(b))=>Some((Ok::<_,std::io::Error>(b),Some((up,permit,app,h,id,deadline,checked,first)))),Err(e)=>Some((Err(e),None)),Ok(None)=>None}
 });
 Response::builder().status(StatusCode::OK).header(header::CONTENT_TYPE,"video/mp4").header(header::CACHE_CONTROL,"no-store").header(header::X_CONTENT_TYPE_OPTIONS,"nosniff").body(Body::from_stream(stream)).map_err(internal)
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
pub(super) fn routes()->Router<Shared>{Router::new().route("/api/video/storage",get(storage_status)).route("/api/video/{id}/live",get(live)).route("/api/video/{id}/recordings",get(recordings)).route("/api/video/{id}/events",get(web_object_events)).route("/api/video/{id}/export",get(export)).route("/api/video/{id}/segment/{ts}",get(segment)).route("/api/video/{id}/compatible/{ts}",get(compatible)).route("/api/v1/video/{id}/recordings",get(mobile_recordings)).route("/api/v1/video/{id}/events",get(mobile_object_events)).route("/api/v1/video/{id}/segment/{ts}",get(mobile_segment)).route("/api/v1/video/{id}/export",get(mobile_export)).route("/api/v1/video/{id}/live",get(mobile_live)).route("/api/v1/video/{id}/live-clip",get(mobile_live_clip))}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn audio_negotiation_preserves_video_fallback(){
  for hevc in [false,true]{
   let codecs=live_codecs(hevc);
   assert!(codecs.split(',').any(|c|c=="mp4a.40.2"));
   assert!(codecs.contains("avc1."));
   assert_eq!(codecs.contains("hvc1."),hevc);
  }
 }
 #[test]fn object_events_are_camera_bound_and_redacted(){
  let q=Window{after:1577836800,before:1577836900};
  let raw=json!([{"camera":"front","start_time":1577836810,"end_time":1577836820,"label":"person","data":{"top_score":0.87,"secret":"private"},"has_clip":true,"thumbnail":"private"},{"camera":"other","start_time":1577836810,"label":"person"},{"camera":"front","start_time":1577837000,"label":"person"},{"camera":"front","start_time":1577836810,"label":"http://private"}]);
  let result=object_events(&raw,"front",&q).unwrap();assert_eq!(result["events"].as_array().unwrap().len(),1);
  assert_eq!(result["events"][0]["label"],"person");assert!(!result.to_string().contains("private"));assert!(object_events(&json!(vec![json!({});101]),"front",&q).is_none());
 }
 #[test]fn whole_archive_rejects_partial_or_transformed_replies(){
  let mut h=HeaderMap::new();
  assert!(whole_archive_response(StatusCode::OK,&h));
  for code in [StatusCode::PARTIAL_CONTENT,StatusCode::NON_AUTHORITATIVE_INFORMATION,StatusCode::NO_CONTENT,StatusCode::NOT_FOUND]{assert!(!whole_archive_response(code,&h))}
  h.insert(header::CONTENT_RANGE,"bytes 0-9/20".parse().unwrap());
  assert!(!whole_archive_response(StatusCode::OK,&h));
  assert!(!whole_archive_response(StatusCode::PARTIAL_CONTENT,&h));
  h.insert(header::CONTENT_RANGE,"malformed".parse().unwrap());
  assert!(!whole_archive_response(StatusCode::OK,&h));
 }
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
 #[test]fn safe_segment_and_range(){assert_eq!(segment_path("front",1577836835).as_deref(),Some("recordings/2020-01-01/00/front/00.35.mp4"));assert!(segment_path("../x",1577836835).is_none());for s in ["bytes=0-","bytes=1-9","bytes=-1024"]{assert!(valid_range(s))}for s in ["bytes=1-0","bytes=1-2,4-5","bytes=-","bytes=-0","bytes=abc-1"]{assert!(!valid_range(s))}}
 #[test]fn range_response_matches_request(){
  for (req,res,len) in [
   ("bytes=0-99","bytes 0-99/1000",100),
   ("bytes=900-2000","bytes 900-999/1000",100),
   ("bytes=995-","bytes 995-999/1000",5),
   ("bytes=-5","bytes 995-999/1000",5),
   ("bytes=-2000","bytes 0-999/1000",1000),
  ]{assert!(matching_content_range(req,res,len))}
  for (req,res,len) in [
   ("bytes=0-99","bytes 1-100/1000",100),
   ("bytes=0-99","bytes 0-99/1000",99),
   ("bytes=0-99","bytes 0-99/99",100),
   ("bytes=0-99","bytes 0-99/*",100),
   ("bytes=0-99","bytes 99-0/1000",100),
   ("bytes=0-99","bytes 0-99/0",100),
   ("bytes=0-99","bytes +0-99/1000",100),
   ("bytes=0-99","bytes 0-99/18446744073709551616",100),
   ("bytes=-0","bytes 995-999/1000",5),
  ]{assert!(!matching_content_range(req,res,len))}
 }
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

