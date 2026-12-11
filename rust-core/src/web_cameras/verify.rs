//! Explicit, read-only verification for a new HTTP MJPEG camera. No secret in decoder argv,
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
fn decode(data:&[u8])->std::result::Result<(u16,u16),ApiError>{
 let dims=jpeg_dimensions(data).ok_or_else(failed)?;
 let mut random=[0u8;16];getrandom::getrandom(&mut random).map_err(internal)?;
 let dir=std::env::temp_dir().join(format!("tuya-mjpeg-{}",hex::encode(random)));
 fs::DirBuilder::new().mode(0o700).create(&dir).map_err(internal)?;
 let _scratch=Scratch(dir.clone());let input=dir.join("frame.jpg");let output=dir.join("frame.raw");
 fs::write(&input,data).map_err(internal)?;
 let mut child=Command::new("/usr/bin/ffmpeg").env_clear().env("PATH","/usr/bin:/bin")
  .args(["-nostdin","-hide_banner","-loglevel","error","-xerror","-max_alloc","33554432","-threads","1","-filter_threads","1","-protocol_whitelist","file,pipe","-f","mjpeg","-i"])
  .arg(&input).args(["-map","0:v:0","-frames:v","1","-vf","scale=1:1","-pix_fmt","gray","-c:v","rawvideo","-threads","1","-fs","16","-f","rawvideo"]).arg(&output)
  .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|_|ApiError(StatusCode::SERVICE_UNAVAILABLE,"Декодер FFmpeg недоступен"))?;
 let end=Instant::now()+Duration::from_secs(4);
 loop{match child.try_wait(){
  Ok(Some(s)) if s.success()=>break,
  Ok(Some(_))=>return Err(failed()),
  Ok(None) if Instant::now()<end=>std::thread::sleep(Duration::from_millis(50)),
  _=>{let _=child.kill();let _=child.wait();return Err(failed())}
 }}
 if fs::metadata(output).map_err(|_|failed())?.len()!=1{return Err(failed())}
 Ok(dims)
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
#[cfg(test)]mod tests{
 use super::*;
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
