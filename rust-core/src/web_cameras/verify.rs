//! Explicit, read-only verification for configured and proposed camera streams. No secret in decoder argv,
//! no persistent configuration, no automatic protocol fallback, no external network.
use super::*;
use std::{io::{BufReader,Read},time::Instant,fs,os::unix::fs::DirBuilderExt,process::{Command,Stdio}};
static VERIFY:Mutex<Option<Instant>>=Mutex::new(None);
const MAX_FRAME:usize=2*1024*1024;
#[derive(Deserialize,zeroize::ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
pub(super) struct Verify{address:String,port:u16,path:String,#[serde(default)]username:String,#[serde(default)]password:String,transport:String}
fn failed()->ApiError{ApiError(StatusCode::BAD_GATEWAY,"Камера не предоставила два декодируемых MJPEG-кадра")}
fn boundary(content_type:&str)->Option<String>{
 let mut parts=content_type.split(';');
 if !parts.next()?.trim().eq_ignore_ascii_case("multipart/x-mixed-replace"){return None}
 let mut result=None;
 for part in parts{
  let (key,value)=part.trim().split_once('=')?;
  if key.trim().eq_ignore_ascii_case("boundary"){
   let v=value.trim();let v=if let Some(v)=v.strip_prefix('"'){v.strip_suffix('"')?}else{v};
   if v.is_empty()||v.len()>70||!v.bytes().all(|b|b.is_ascii_alphanumeric()||b"-_.".contains(&b))||result.is_some(){return None}
   result=Some(format!("--{v}"));
  }
 }
 result
}
fn line(r:&mut impl Read)->Option<Vec<u8>>{
 let mut b=Vec::new();
 for _ in 0..1024{
  let mut next=[0];r.read_exact(&mut next).ok()?;b.push(next[0]);
  if next[0]==b'\n'{return b.ends_with(b"\r\n").then(||{b.truncate(b.len()-2);b})}
 }
 None
}
fn frame(r:&mut impl Read,delimiter:&str)->Option<zeroize::Zeroizing<Vec<u8>>>{
 let mut start=line(r)?;if start.is_empty(){start=line(r)?}
 if start!=delimiter.as_bytes(){return None}
 let(mut len,mut jpeg)=(None,false);
 for i in 0..=16{
  let raw=line(r)?;if raw.is_empty(){break}if i==16{return None}
  let s=std::str::from_utf8(&raw).ok()?;let(k,v)=s.split_once(':')?;
  if k.eq_ignore_ascii_case("Content-Length"){
   if len.is_some(){return None}
   len=Some(v.trim().parse::<usize>().ok().filter(|n|(4..=MAX_FRAME).contains(n))?);
  }else if k.eq_ignore_ascii_case("Content-Type"){
   if jpeg||!v.trim().eq_ignore_ascii_case("image/jpeg"){return None}
   jpeg=true;
  }
 }
 if !jpeg{return None}
 let mut data=zeroize::Zeroizing::new(vec![0;len?]);r.read_exact(&mut data).ok()?;
 if !data.starts_with(b"\xff\xd8")||!data.ends_with(b"\xff\xd9"){return None}
 Some(data)
}
// Bound dimensions before the decoder sees a compressed JPEG.
fn jpeg_dimensions(data:&[u8])->Option<(u16,u16)>{
 if !data.starts_with(b"\xff\xd8"){return None}
 let mut pos=2;
 while pos<data.len(){
  if *data.get(pos)?!=0xff{return None}
  while *data.get(pos)?==0xff{pos+=1}
  let marker=*data.get(pos)?;pos+=1;
  if marker==0xda||marker==0xd9||marker==0x00||marker==0xd8{return None}
  let len=usize::from(u16::from_be_bytes(data.get(pos..pos+2)?.try_into().ok()?));
  if len<2||len>data.len()-pos{return None}
  if matches!(marker,0xc0|0xc1|0xc2){
   if len<8||data[pos+2]!=8{return None}
   let h=u16::from_be_bytes(data[pos+3..pos+5].try_into().ok()?);
   let w=u16::from_be_bytes(data[pos+5..pos+7].try_into().ok()?);
   if w==0||h==0||w>4096||h>4096||u32::from(w)*u32::from(h)>8_388_608{return None}
   return Some((w,h))
  }
  pos+=len;
 }
 None
}
struct Scratch(std::path::PathBuf);
impl Drop for Scratch{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
const PREVIEW_BYTES:usize=320*180*3;
// Fixed-size, server-generated, uncompressed BMP; no upstream metadata,
// executable content, arbitrary URL, or decoder-controlled image header.
fn preview_bmp(pixels:&[u8])->Option<String>{
 use base64ct::{Base64,Encoding};
 if pixels.len()!=PREVIEW_BYTES{return None}
 let mut bmp=zeroize::Zeroizing::new(Vec::with_capacity(54+PREVIEW_BYTES));
 bmp.extend_from_slice(b"BM");bmp.extend_from_slice(&((54+PREVIEW_BYTES) as u32).to_le_bytes());
 bmp.extend_from_slice(&[0;4]);bmp.extend_from_slice(&54u32.to_le_bytes());
 bmp.extend_from_slice(&40u32.to_le_bytes());bmp.extend_from_slice(&320i32.to_le_bytes());bmp.extend_from_slice(&(-180i32).to_le_bytes());
 bmp.extend_from_slice(&1u16.to_le_bytes());bmp.extend_from_slice(&24u16.to_le_bytes());bmp.extend_from_slice(&0u32.to_le_bytes());
 bmp.extend_from_slice(&(PREVIEW_BYTES as u32).to_le_bytes());bmp.extend_from_slice(&[0;16]);bmp.extend_from_slice(pixels);
 Some(Base64::encode_string(&bmp))
}
fn decode(data:&[u8])->std::result::Result<(u16,u16),ApiError>{decode_frame(data,false).map(|(dims,_)|dims)}
fn decode_frame(data:&[u8],preview:bool)->std::result::Result<((u16,u16),Option<String>),ApiError>{
 let dims=jpeg_dimensions(data).ok_or_else(failed)?;
 let mut random=[0u8;16];getrandom::getrandom(&mut random).map_err(internal)?;
 let dir=std::env::temp_dir().join(format!("tuya-mjpeg-{}",hex::encode(random)));
 fs::DirBuilder::new().mode(0o700).create(&dir).map_err(internal)?;
 let _scratch=Scratch(dir.clone());let input=dir.join("frame.jpg");let output=dir.join("frame.raw");
 fs::write(&input,data).map_err(internal)?;
 let mut child=Command::new("/usr/bin/ffmpeg").env_clear().env("PATH","/usr/bin:/bin")
  .args(["-nostdin","-hide_banner","-loglevel","error","-xerror","-max_alloc","33554432","-threads","1","-filter_threads","1","-protocol_whitelist","file,pipe","-f","mjpeg","-i"])
  .arg(&input).args(["-map","0:v:0","-frames:v","1","-vf",if preview{"scale=320:180:force_original_aspect_ratio=decrease,pad=320:180:(ow-iw)/2:(oh-ih)/2"}else{"scale=1:1"},"-pix_fmt",if preview{"bgr24"}else{"gray"},"-c:v","rawvideo","-threads","1","-fs",if preview{"172800"}else{"16"},"-f","rawvideo"]).arg(&output)
  .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|_|ApiError(StatusCode::SERVICE_UNAVAILABLE,"Декодер FFmpeg недоступен"))?;
 let end=Instant::now()+Duration::from_secs(4);
 loop{match child.try_wait(){
  Ok(Some(s)) if s.success()=>break,
  Ok(Some(_))=>return Err(failed()),
  Ok(None) if Instant::now()<end=>std::thread::sleep(Duration::from_millis(50)),
  _=>{let _=child.kill();let _=child.wait();return Err(failed())}
 }}
 let expected=if preview{PREVIEW_BYTES}else{1};
 if fs::metadata(&output).map_err(|_|failed())?.len()!=expected as u64{return Err(failed())}
 let image=if preview{let mut raw=zeroize::Zeroizing::new(Vec::new());fs::File::open(&output).map_err(|_|failed())?.take((PREVIEW_BYTES+1) as u64).read_to_end(&mut raw).map_err(|_|failed())?;Some(preview_bmp(&raw).ok_or_else(failed)?)}else{None};
 Ok((dims,image))
}
pub(super) fn verify_in(app:&App,b:Verify,authorized:impl Fn()->std::result::Result<bool,ApiError>)->ApiResult{
 if !app.production||!authorized()?{return Err(denied())}
 if b.transport!="http_mjpeg"{return Err(ApiError(StatusCode::BAD_REQUEST,"Проверка кадров пока поддерживает только HTTP MJPEG"))}
 let nets=super::super::registry::networks().map_err(|_|invalid())?;
 if !address_ok(&b.address,&nets)||b.port==0||!path_ok(&b.path)||b.path.contains('%')||!credentials(&Secret{username:b.username.clone(),password:b.password.clone()}){return Err(invalid())}
 let mut guard=VERIFY.try_lock().map_err(|_|conflict())?;
 if guard.is_some_and(|t|t.elapsed()<Duration::from_secs(5)){return Err(conflict())}
 *guard=Some(Instant::now());
 let result=(||->ApiResult{
  let _=rustls::crypto::ring::default_provider().install_default();
  let client=reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(8)).build().map_err(|_|failed())?;
  let url=zeroize::Zeroizing::new(format!("http://{}:{}{}",b.address,b.port,b.path));
  let mut request=client.get(url.as_str());
  if !b.username.is_empty(){request=request.basic_auth(&b.username,Some(&b.password))}
  let response=request.send().map_err(|_|failed())?;
  if response.status()!=StatusCode::OK{return Err(failed())}
  let delimiter=response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v|v.to_str().ok()).and_then(boundary).ok_or_else(failed)?;
  let mut reader=BufReader::new(response.take((2*MAX_FRAME+64*1024) as u64));
  let a=frame(&mut reader,&delimiter).ok_or_else(failed)?;
  let b=frame(&mut reader,&delimiter).ok_or_else(failed)?;drop(reader);
  let (w,h)=decode(&a)?;if decode(&b)?!=(w,h){return Err(failed())}
  Ok(Json(json!({"verified_stream":true,"transport":"http_mjpeg","frames":2,"width":w,"height":h})))
 })();
 *guard=Some(Instant::now());
 if !authorized()?{return Err(denied())}result
}
// New API keeps the legacy MJPEG endpoint unchanged. Saved credentials and
// sealed ONVIF paths may be used only for the same registered endpoint.
#[derive(Deserialize,zeroize::ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct VerifyStreams{
 #[serde(default)]id:String,#[serde(default)]revision:i64,address:String,port:u16,
 transport:String,main_path:String,#[serde(default)]sub_path:String,
 #[serde(default)]username:Option<String>,#[serde(default)]password:Option<String>,
 #[serde(default)]preview:bool
}
fn state(state:&str,reachable:Option<bool>)->Value{
 json!({"state":state,"reachable":reachable,"verified_stream":false,"authorization":if state=="auth_error"{"rejected"}else{"unknown"}})
}
fn verified(w:u64,h:u64,codec:Option<&str>,fps:Option<f64>,nominal:Option<f64>)->Value{
 json!({"state":"verified","reachable":true,"verified_stream":true,"authorization":"stream_access_confirmed","frames":2,"width":w,"height":h,"codec":codec,"sample_fps":fps,"nominal_fps":nominal})
}
fn projection(raw:&Value,preview:bool)->Value{
 let reach=raw["reachable"].as_bool();
 let status=raw["state"].as_str().unwrap_or("");
 if status=="verified"&&raw["verified_stream"]==true&&raw["frames"]==2{
  if let (Some(w),Some(h))=(raw["width"].as_u64(),raw["height"].as_u64()){
   if (1..=4096).contains(&w)&&(1..=4096).contains(&h)&&w*h<=8_388_608&&reach==Some(true){
    let codec=raw["codec"].as_str().filter(|v|matches!(*v,"H264"|"H265"|"MJPEG"|"MPEG4"|"MPEG2"|"VP8"|"VP9"|"AV1"));
    let fps=raw["sample_fps"].as_f64().filter(|v|v.is_finite()&&(0.1..=250.0).contains(v));
    let nominal=raw["nominal_fps"].as_f64().filter(|v|v.is_finite()&&(0.1..=250.0).contains(v));
    let mut result=verified(w,h,codec,fps,nominal);
    if preview{
     use base64ct::{Base64,Encoding};
     if let Some(encoded)=raw["preview_bgr"].as_str().filter(|s|s.len()==PREVIEW_BYTES/3*4){
      if let Ok(pixels)=Base64::decode_vec(encoded){let pixels=zeroize::Zeroizing::new(pixels);if let Some(bmp)=preview_bmp(&pixels){result["preview_bmp"]=json!(bmp)}}
     }
    }
    return result
   }
  }
  return state("no_video",reach)
 }
 state(match status{
  "auth_error"=>"auth_error","unreachable"=>"unreachable","path_not_found"=>"path_not_found",
  "timeout"=>"timeout","transport_rejected"=>"transport_rejected","limit"=>"limit",
  "sandbox_unavailable"=>"sandbox_unavailable","unsupported"=>"unsupported",
  _=>"no_video"
 },reach)
}
fn relay_check(b:&VerifyStreams,path:&str,secret:&Secret)->Value{
 use std::io::Write;
 const SOURCE:&str=include_str!("verify_relay.py");
 let request=zeroize::Zeroizing::new(serde_json::to_vec(&json!({
   "address":b.address,"port":b.port,"transport":b.transport,"path":path,
   "username":secret.username,"password":secret.password,"preview":b.preview
 })).unwrap_or_default());
 if request.is_empty()||request.len()>16384{return state("limit",None)}
 // The helper source is a signed Core constant; credentials are stdin only.
 let Ok(mut proc)=Command::new("/usr/bin/python3").env_clear().env("PATH","/usr/bin:/bin").env("LC_ALL","C")
   .args(["-I","-S","-c",SOURCE,SOURCE]).current_dir("/")
   .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
 else{return state("sandbox_unavailable",None)};
 if proc.stdin.take().is_none_or(|mut input|input.write_all(&request).is_err()){
  let _=proc.kill();let _=proc.wait();return state("sandbox_unavailable",None)
 }
 // Drain while the helper runs; waiting first deadlocks on preview-sized pipes.
 let Some(stdout)=proc.stdout.take()else{let _=proc.kill();let _=proc.wait();return state("sandbox_unavailable",None)};
 let cap=if b.preview{240*1024}else{4096};
 let reader=std::thread::spawn(move||{let mut raw=zeroize::Zeroizing::new(Vec::new());stdout.take((cap+1) as u64).read_to_end(&mut raw).ok()?;if raw.len()>cap{return None}Some(raw)});
 let end=Instant::now()+Duration::from_secs(14);
 let ok=loop{match proc.try_wait(){
  Ok(Some(status))=>break status.success(),
  Ok(None) if Instant::now()<end=>std::thread::sleep(Duration::from_millis(40)),
  _=>{let _=proc.kill();let _=proc.wait();break false}
 }};
 let raw=reader.join().ok().flatten();
 if !ok{return state(if Instant::now()>=end{"timeout"}else{"sandbox_unavailable"},None)}
 let Some(raw)=raw else{return state("limit",None)};
 serde_json::from_slice::<Value>(&raw).ok().as_ref().map(|r|projection(r,b.preview)).unwrap_or_else(||state("sandbox_unavailable",None))
}
fn mjpeg_check(b:&VerifyStreams,path:&str,secret:&Secret)->Value{
 let _=rustls::crypto::ring::default_provider().install_default();
 let Ok(client)=reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(8)).build()else{return state("sandbox_unavailable",None)};
 let url=zeroize::Zeroizing::new(format!("http://{}:{}{}",b.address,b.port,path));
 let mut request=client.get(url.as_str());if !secret.username.is_empty(){request=request.basic_auth(&secret.username,Some(&secret.password))}
 let response=match request.send(){Ok(r)=>r,Err(e)=>return state(if e.is_connect(){"unreachable"}else if e.is_timeout(){"timeout"}else{"no_video"},if e.is_connect(){Some(false)}else{None})};
 let status=response.status();
 if status==StatusCode::UNAUTHORIZED||status==StatusCode::FORBIDDEN{return state("auth_error",Some(true))}
 if status==StatusCode::NOT_FOUND{return state("path_not_found",Some(true))}
 if status!=StatusCode::OK{return state("no_video",Some(true))}
 let Some(delimiter)=response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v|v.to_str().ok()).and_then(boundary)else{return state("no_video",Some(true))};
 let mut reader=BufReader::new(response.take((2*MAX_FRAME+64*1024) as u64));
 let Some(a)=frame(&mut reader,&delimiter)else{return state("no_video",Some(true))};
 let Some(second)=frame(&mut reader,&delimiter)else{return state("no_video",Some(true))};drop(reader);
 let Ok((w,h))=decode(&a)else{return state("no_video",Some(true))};
 let Ok((dims,image))=decode_frame(&second,b.preview)else{return state("no_video",Some(true))};
 if dims!=(w,h){return state("no_video",Some(true))}
 let mut result=verified(w.into(),h.into(),Some("MJPEG"),None,None);
 if let Some(image)=image{result["preview_bmp"]=json!(image)}
 result
}
fn check_path(v:&Vault,b:&VerifyStreams,prior:Option<&Row>,input:&str,main:bool)->std::result::Result<zeroize::Zeroizing<String>,ApiError>{
 if input.is_empty()&&!main{return Ok(zeroize::Zeroizing::new(String::new()))}
 if input=="stored:"{
  let r=prior.filter(|r|r.address==b.address&&r.port==b.port&&r.transport==b.transport).ok_or_else(invalid)?;
  let old=if main{&r.main_path}else{&r.sub_path};
  if old.is_empty(){return Err(invalid())}
  return resolve_path_with_vault(v,&b.address,b.port,old)
 }
 if input.starts_with("onvif:"){
  if !b.transport.starts_with("rtsp_"){return Err(invalid())}
  return resolve_path_with_vault(v,&b.address,b.port,input)
 }
 if !path_ok(input)||input.contains('%'){return Err(invalid())}
 Ok(zeroize::Zeroizing::new(input.to_owned()))
}
pub(in crate::http) fn verify_streams_in(app:&App,c:&Connection,b:VerifyStreams,authorized:impl Fn()->std::result::Result<bool,ApiError>)->ApiResult{
 if !app.production||!authorized()?{return Err(denied())}
 let nets=super::super::registry::networks().map_err(|_|invalid())?;
 if !address_ok(&b.address,&nets)||b.port==0||!transport_ok(&b.transport)||b.revision<0{return Err(invalid())}
 let mut guard=VERIFY.try_lock().map_err(|_|ApiError(StatusCode::TOO_MANY_REQUESTS,"Проверка видеопотоков уже выполняется"))?;
 if guard.is_some_and(|t|t.elapsed()<Duration::from_secs(5)){return Err(ApiError(StatusCode::TOO_MANY_REQUESTS,"Повторите проверку через несколько секунд"))}
 let prior=if b.id.is_empty(){if b.revision!=0{return Err(invalid())}None}else{
  if !id_ok(&b.id){return Err(invalid())}
  let r=get_row(c,&b.id).map_err(internal)?.ok_or_else(conflict)?;
  if r.revision!=b.revision{return Err(conflict())}Some(r)
 };
 let v=vault(app)?;
 let main=check_path(&v,&b,prior.as_ref(),&b.main_path,true)?;
 let sub=check_path(&v,&b,prior.as_ref(),&b.sub_path,false)?;
 let secret=match (&b.username,&b.password){
  (Some(username),Some(password))=>Secret{username:username.clone(),password:password.clone()},
  (None,None) if prior.is_some()=>{
   if !prior.as_ref().is_some_and(|r|r.address==b.address&&r.port==b.port&&r.transport==b.transport){return Err(invalid())}
   let token=c.query_row("SELECT secret FROM camera_registry WHERE id=?1",[&b.id],|r|r.get::<_,Vec<u8>>(0)).map_err(internal)?;
   serde_json::from_slice::<Secret>(&v.camera_secret(&token).map_err(internal)?).map_err(internal)?
  },
  (None,None)=>Secret{username:String::new(),password:String::new()},
  _=>return Err(invalid())
 };
 if !credentials(&secret){return Err(invalid())}
 // Resolve and recheck identity before opening either connection. No write
 // transaction, no temporary Frigate stream, no physical control commands.
 let current=||->std::result::Result<(),ApiError>{
  if !authorized()?{return Err(denied())}
  if !b.id.is_empty()&&get_row(c,&b.id).map_err(internal)?.is_none_or(|r|r.revision!=b.revision){return Err(conflict())}
  Ok(())
 };
 current()?;*guard=Some(Instant::now());
 let check=|path:&str|if b.transport=="http_mjpeg"{mjpeg_check(&b,path,&secret)}else{relay_check(&b,path,&secret)};
 let result=(||->ApiResult{
  let primary=check(&main);current()?;
  let secondary=if sub.is_empty(){state("not_configured",None)}else{let r=check(&sub);current()?;r};
  Ok(Json(json!({"transport":b.transport,"main":primary,"sub":secondary,"read_only":true,"saved":false})))
 })();
 *guard=Some(Instant::now());result
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn preview_is_opt_in_fixed_bmp(){
  use base64ct::{Base64,Encoding};
  let pixels=vec![17u8;PREVIEW_BYTES];let raw=json!({"state":"verified","reachable":true,"verified_stream":true,"frames":2,"width":160,"height":120,"preview_bgr":Base64::encode_string(&pixels)});
  assert!(projection(&raw,false).get("preview_bmp").is_none());
  let r=projection(&raw,true);let bmp=Base64::decode_vec(r["preview_bmp"].as_str().unwrap()).unwrap();
  assert_eq!(bmp.len(),54+PREVIEW_BYTES);assert_eq!(&bmp[..2],b"BM");assert_eq!(&bmp[54..],pixels.as_slice());
  assert!(preview_bmp(&pixels[..12]).is_none());
 }
 #[test]fn relay_projection_is_bounded_and_redacted(){
  let r=projection(&json!({"state":"verified","reachable":true,"verified_stream":true,"frames":2,"width":160,"height":120,"codec":"H264","sample_fps":5.0,"url":"private"}),false);
  assert_eq!(r["verified_stream"],true);assert_eq!(r["codec"],"H264");assert_eq!(r["sample_fps"],5.0);assert!(!r.to_string().contains("private"));
  let r=projection(&json!({"state":"verified","reachable":true,"verified_stream":true,"frames":2,"width":999999,"height":120}),false);assert_eq!(r["verified_stream"],false);
  let r=projection(&json!({"state":"rtsp://private","reachable":true}),false);assert_eq!(r["state"],"no_video");assert!(!r.to_string().contains("private"));
  assert_eq!(projection(&json!({"state":"auth_error","reachable":true}),false)["authorization"],"rejected");
 }
 #[test]fn multipart_bounded_and_exact(){
  assert_eq!(boundary("multipart/x-mixed-replace; boundary=\"frame\"").as_deref(),Some("--frame"));
  assert!(boundary("image/jpeg").is_none());assert!(boundary("multipart/x-mixed-replace; boundary=x; boundary=y").is_none());
  let mut input=Vec::new();for _ in 0..2{
   input.extend_from_slice(b"--frame\r\nContent-Type: image/jpeg\r\nContent-Length: 4\r\n\r\n\xff\xd8\xff\xd9\r\n");
  }
  let mut r=std::io::Cursor::new(input);
  assert!(frame(&mut r,"--frame").is_some());assert!(frame(&mut r,"--frame").is_some());assert!(frame(&mut r,"--frame").is_none());
  let mut r=&b"--frame\r\nContent-Type: image/jpeg\r\nContent-Length: 999999999\r\n\r\n"[..];assert!(frame(&mut r,"--frame").is_none());
  let mut r=&b"--frame\r\nContent-Type: image/jpeg\r\nContent-Length: 4\r\nContent-Length: 4\r\n\r\n\xff\xd8\xff\xd9"[..];assert!(frame(&mut r,"--frame").is_none());
 }
 #[test]fn jpeg_header_dimensions(){
  let image=[0xff,0xd8,0xff,0xc0,0,11,8,0,16,0,32,1,1,0x11,0];
  assert_eq!(jpeg_dimensions(&image),Some((32,16)));
  assert!(jpeg_dimensions(&image[..10]).is_none());
  let mut large=image;large[9]=0xff;assert!(jpeg_dimensions(&large).is_none());
 }
 // Synthetic 16x16 images generated with Pillow (quality=75, optimize=true).
 const JPEG_FIXTURES:[&str;3]=[
  "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/wAALCAAQABABAREA/8QAFAABAAAAAAAAAAAAAAAAAAAAAP/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AAP/Z",
  "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDRgyIRwhMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjL/wAARCAAQABADASIAAhEBAxEB/8QAFQABAQAAAAAAAAAAAAAAAAAAAAb/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/8QAFAEBAAAAAAAAAAAAAAAAAAAABv/EABQRAQAAAAAAAAAAAAAAAAAAAAD/2gAMAwEAAhEDEQA/AIgA/GH/2Q==",
  "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDRgyIRwhMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjL/wgARCAAQABADASIAAhEBAxEB/8QAFQABAQAAAAAAAAAAAAAAAAAAAAX/xAAUAQEAAAAAAAAAAAAAAAAAAAAF/9oADAMBAAIQAxAAAAGGHy//xAAUEAEAAAAAAAAAAAAAAAAAAAAg/9oACAEBAAEFAh//xAAUEQEAAAAAAAAAAAAAAAAAAAAA/9oACAEDAQE/AX//xAAUEQEAAAAAAAAAAAAAAAAAAAAA/9oACAECAQE/AX//xAAUEAEAAAAAAAAAAAAAAAAAAAAg/9oACAEBAAY/Ah//xAAUEAEAAAAAAAAAAAAAAAAAAAAg/9oACAEBAAE/IR//2gAMAwEAAgADAAAAEP8A/8QAFBEBAAAAAAAAAAAAAAAAAAAAAP/aAAgBAwEBPxB//8QAFBEBAAAAAAAAAAAAAAAAAAAAAP/aAAgBAgEBPxB//8QAFBABAAAAAAAAAAAAAAAAAAAAIP/aAAgBAQABPxAf/9k=",
 ];
 #[test]fn synthetic_jpeg_decoder(){
  use base64ct::{Base64,Encoding};
  for fixture in JPEG_FIXTURES{
   let data=Base64::decode_vec(fixture).unwrap();
   assert_eq!(jpeg_dimensions(&data),Some((16,16)));
   if std::path::Path::new("/usr/bin/ffmpeg").is_file(){assert!(decode(&data).is_ok_and(|v|v==(16,16)))}
  }
 }
 #[test]fn rejects_corrupted_quantization_table(){
  use base64ct::{Base64,Encoding};
  let mut data=Base64::decode_vec(JPEG_FIXTURES[1]).unwrap();
  // Reproduce the previous broken fixture: extra bytes after the declared DQT.
  assert_eq!(&data[158..160],&[0xff,0xc0]);
  data.splice(158..158,[0x3b,0x3b,0x3b]);
  assert_eq!(jpeg_dimensions(&data),None);
  assert!(decode(&data).is_err());
 }
}
