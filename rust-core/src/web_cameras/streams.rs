//! ONVIF Media1 discovery and opt-in, bounded, exact-profile RelativeMove. No redirects or arbitrary endpoints.
use super::*;
use base64ct::{Base64,Encoding};
use std::{io::Read,time::{Duration,Instant},net::Ipv4Addr,sync::Mutex};
const SOAP:&str="http://www.w3.org/2003/05/soap-envelope";
const DEV:&str="http://www.onvif.org/ver10/device/wsdl";
const MEDIA:&str="http://www.onvif.org/ver10/media/wsdl";
const TT:&str="http://www.onvif.org/ver10/schema";
const PTZ:&str="http://www.onvif.org/ver20/ptz/wsdl";
static PROBE:Mutex<Option<Instant>>=Mutex::new(None);
#[derive(Deserialize,zeroize::ZeroizeOnDrop)]#[serde(deny_unknown_fields)]
pub(in crate::http) struct Probe{address:String,onvif_port:u16,#[serde(default)]username:String,#[serde(default)]password:String}
#[derive(Clone,Debug)]
struct Profile{token:String,source:String,width:u32,height:u32,bitrate:u32,fps:u32,codec:String,ptz:Option<String>}
fn esc(s:&str)->String{s.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;").replace('"',"&quot;").replace('\'',"&apos;")}
fn text_of<'a,'i>(n:roxmltree::Node<'a,'i>,ns:&str,tag:&str)->Option<&'a str>{n.children().find(|c|c.has_tag_name((ns,tag)))?.text()}
fn parse(raw:&str)->anyhow::Result<roxmltree::Document<'_>>{
 let d=roxmltree::Document::parse_with_options(raw,roxmltree::ParsingOptions{allow_dtd:false,nodes_limit:8192,..Default::default()})?;
 if !d.root_element().has_tag_name((SOAP,"Envelope")){anyhow::bail!("invalid SOAP")}
 Ok(d)
}
fn body<'a,'i>(d:&'a roxmltree::Document<'i>,ns:&str,tag:&str)->Option<roxmltree::Node<'a,'i>>{d.root_element().children().find(|n|n.has_tag_name((SOAP,"Body")))?.children().find(|n|n.has_tag_name((ns,tag)))}
fn soap(c:&reqwest::blocking::Client,endpoint:&str,ns:&str,op:&str,content:&str,p:&Probe,end:Instant)->anyhow::Result<zeroize::Zeroizing<String>>{
 let left=end.saturating_duration_since(Instant::now()).min(Duration::from_secs(3));if left.is_zero(){anyhow::bail!("deadline")}
 let header=if p.username.is_empty(){String::new()}else{
  let mut nonce=[0u8;16];getrandom::getrandom(&mut nonce).map_err(|_|anyhow::anyhow!("random unavailable"))?;
  let created=jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
  let mut h=ring::digest::Context::new(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY);h.update(&nonce);h.update(created.as_bytes());h.update(p.password.as_bytes());
  format!(r#"<wsse:Security s:mustUnderstand="1"><wsse:UsernameToken><wsse:Username>{}</wsse:Username><wsse:Password Type="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordDigest">{}</wsse:Password><wsse:Nonce EncodingType="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary">{}</wsse:Nonce><wsu:Created>{}</wsu:Created></wsse:UsernameToken></wsse:Security>"#,esc(&p.username),Base64::encode_string(h.finish().as_ref()),Base64::encode_string(&nonce),created)
 };
 let envelope=|header:&str|zeroize::Zeroizing::new(format!(r#"<s:Envelope xmlns:s="{SOAP}" xmlns:m="{ns}" xmlns:tt="{TT}" xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd" xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd"><s:Header>{header}</s:Header><s:Body><m:{op}>{content}</m:{op}></s:Body></s:Envelope>"#));
 let send=|request:&str,auth:Option<&str>|->anyhow::Result<reqwest::blocking::Response>{
  let left=end.saturating_duration_since(Instant::now()).min(Duration::from_secs(3));if left.is_zero(){anyhow::bail!("deadline")}
  let mut r=c.post(endpoint).timeout(left).header("Content-Type",format!("application/soap+xml; charset=utf-8; action=\"{ns}/{op}\"")).body(request.as_bytes().to_vec());
  if let Some(a)=auth{r=r.header("Authorization",a)}
  r.send().map_err(|_|anyhow::anyhow!("ONVIF connection failed"))
 };
 let request=envelope("");
 let mut r=send(&request,None)?;
 if r.status()==reqwest::StatusCode::UNAUTHORIZED&&!p.username.is_empty(){
  let challenge=r.headers().get_all("www-authenticate").iter().filter_map(|v|v.to_str().ok()).find(|v|v.len()<=4096&&v.get(..7).is_some_and(|x|x.eq_ignore_ascii_case("Digest "))).ok_or_else(||anyhow::anyhow!("unsupported ONVIF auth"))?;
  let mut prompt=digest_auth::parse(challenge).map_err(|_|anyhow::anyhow!("invalid Digest challenge"))?;
  let u=reqwest::Url::parse(endpoint)?;let context=digest_auth::AuthContext::new_post(p.username.as_str(),p.password.as_str(),u.path(),Some(request.as_bytes()));
  let auth=zeroize::Zeroizing::new(prompt.respond(&context).map_err(|_|anyhow::anyhow!("Digest failed"))?.to_string());
  r=send(&request,Some(&auth))?;
 }else if !r.status().is_success()&&!header.is_empty(){
  r=send(&envelope(&header),None)?;
 }
 if !r.status().is_success(){anyhow::bail!("ONVIF request rejected")}
 let mut raw=zeroize::Zeroizing::new(String::new());r.take(262145).read_to_string(&mut raw)?;if raw.len()>262144{anyhow::bail!("oversized XML")}
 if !header.is_empty()&&parse(&raw).ok().is_some_and(|d|body(&d,SOAP,"Fault").is_some()){
  let r=send(&envelope(&header),None)?;if !r.status().is_success(){anyhow::bail!("ONVIF request rejected")}
  raw.clear();r.take(262145).read_to_string(&mut raw)?;if raw.len()>262144{anyhow::bail!("oversized XML")}
 }
 Ok(raw)
}
fn safe_service(raw:&str,ip:Ipv4Addr,port:u16,service:&str)->Option<String>{
 let d=parse(raw).ok()?;let n=body(&d,DEV,"GetCapabilitiesResponse")?.children().find(|n|n.has_tag_name((DEV,"Capabilities")))?;
 let uri=text_of(n.children().find(|n|n.has_tag_name((TT,service)))?,TT,"XAddr")?;
 let u=reqwest::Url::parse(uri).ok()?;
 if u.scheme()!="http"||u.host_str()!=Some(ip.to_string().as_str())||u.port_or_known_default()!=Some(port)||!u.username().is_empty()||u.password().is_some()||u.query().is_some()||u.fragment().is_some()||!super::path_ok(u.path()){return None}
 Some(u.to_string())
}
fn safe_media(raw:&str,ip:Ipv4Addr,port:u16)->Option<String>{safe_service(raw,ip,port,"Media")}
fn ptz_options(raw:&str)->Option<Value>{
 let d=parse(raw).ok()?;let n=body(&d,PTZ,"GetConfigurationOptionsResponse")?.children().find(|n|n.has_tag_name((PTZ,"PTZConfigurationOptions")))?;
 let spaces=n.children().find(|n|n.has_tag_name((TT,"Spaces")))?;
 let range=|space:roxmltree::Node<'_, '_>,tag:&str|{
  let Some(r)=space.children().find(|n|n.has_tag_name((TT,tag)))else{return false};
  let min=text_of(r,TT,"Min").and_then(|s|s.parse::<f64>().ok());
  let max=text_of(r,TT,"Max").and_then(|s|s.parse::<f64>().ok());
  matches!((min,max),(Some(a),Some(b)) if a.is_finite()&&b.is_finite()&&a>=-1.0&&b<=1.0&&a<=-0.1&&b>=0.1)
 };
 let pan=spaces.children().filter(|n|n.has_tag_name((TT,"ContinuousPanTiltVelocitySpace"))).any(|s|text_of(s,TT,"URI")==Some("http://www.onvif.org/ver10/tptz/PanTiltSpaces/VelocityGenericSpace")&&range(s,"XRange")&&range(s,"YRange"));
 let zoom=spaces.children().filter(|n|n.has_tag_name((TT,"ContinuousZoomVelocitySpace"))).any(|s|text_of(s,TT,"URI")==Some("http://www.onvif.org/ver10/tptz/ZoomSpaces/VelocityGenericSpace")&&range(s,"XRange"));
 Some(json!({"configuration_present":true,"continuous_pan_tilt":pan,"continuous_zoom":zoom,"control_available":false}))
}
#[derive(Deserialize,zeroize::ZeroizeOnDrop)]#[serde(deny_unknown_fields)]
pub(super) struct PtzMove{id:String,revision:i64,onvif_port:u16,username:String,password:String,direction:String,confirmed:bool,#[serde(default)] phase:String,#[serde(default)] hold_id:String}
struct HoldLease {
 id:String, camera:String, direction:String, revision:i64, owner:[u8;32],
 last:Instant, stopped:bool, confirmed:bool,
}
static HOLD:Mutex<Option<HoldLease>>=Mutex::new(None);
// Stop can overtake Start over separate Noise connections. Retire completed
// and cancelled gesture IDs for longer than the request deadline.
static RETIRED:Mutex<Vec<(String,Instant)>>=Mutex::new(Vec::new());
fn retire(key:&str)->std::result::Result<(),ApiError>{
 let mut ids=RETIRED.lock().map_err(internal)?;
 ids.retain(|(_,t)|t.elapsed()<Duration::from_secs(120));
 if ids.iter().any(|(s,_)|s==key)||ids.len()>=1024{return Err(super::conflict())}
 ids.push((key.to_owned(),Instant::now()));
 Ok(())
}
impl HoldLease {
 // Allow handshake latency only before movement. Active motion always
 // requires a recent heartbeat, even if the first one arrived late.
 fn expired(&self)->bool{
  self.last.elapsed()>=Duration::from_millis(if self.confirmed{1200}else{2500})
 }
}
impl PtzMove {
 pub(super) fn is_hold_signal(&self)->bool{matches!(self.phase.as_str(),"keep"|"stop")}
 fn valid_hold(&self)->bool{
  self.hold_id.len()==36 && self.hold_id.bytes().enumerate().all(|(i,c)|
   if matches!(i,8|13|18|23){c==b'-'}else{c.is_ascii_hexdigit()})
 }
 pub(super) fn signal(&self,owner:[u8;32])->ApiResult{
  if !self.valid_hold(){return Err(super::invalid())}
  let mut guard=HOLD.lock().map_err(internal)?;
  let Some(h)=guard.as_mut().filter(|h|h.id==self.hold_id&&h.camera==self.id&&h.owner==owner&&h.revision==self.revision&&h.direction==self.direction) else{
   if self.phase=="stop"{let _=retire(&self.hold_id);}
   return Err(super::conflict())
  };
  if self.phase=="stop"{h.stopped=true;}
  else if !h.stopped&&!h.expired(){h.last=Instant::now();h.confirmed=true;}
  else{return Err(super::conflict())}
  Ok(Json(json!({"acknowledged":true})))
 }
}
struct HoldCleanup;
impl Drop for HoldCleanup{fn drop(&mut self){if let Ok(mut h)=HOLD.lock(){*h=None;}}}
static PTZ_MOVE:Mutex<Option<Instant>>=Mutex::new(None);
pub(super) fn ptz_enabled(app:&App)->bool{app.production&&app.admin_write&&app.writes_allowed()&&std::env::var("TUYA_CAMERA_PTZ").as_deref()==Ok("1")}
// Capability hint only. Never launch an SDK process during camera listing.
// Older step-only installations have no protocol marker.
pub(super) fn native_hold_available()->bool{
 use std::io::Read;
 let Some(path)=std::env::var_os("TUYA_HIKVISION_PTZ_HELPER").map(std::path::PathBuf::from) else{return false};
 if !path.is_absolute()||!path.is_file(){return false}
 let Ok(file)=std::fs::File::open(path) else{return false};
 let mut bytes=Vec::new();
 let marker=b"ptz-hold-v1";
 file.take(512*1024).read_to_end(&mut bytes).is_ok()&&bytes.windows(marker.len()).any(|w|w==marker)
}
fn relative_translation(direction:&str)->Option<(&'static str,&'static str)>{
 Some(match direction{
  "left"=>("pan",r#"<tt:PanTilt x="-0.1" y="0" space="http://www.onvif.org/ver10/tptz/PanTiltSpaces/TranslationGenericSpace"/>"#),
  "right"=>("pan",r#"<tt:PanTilt x="0.1" y="0" space="http://www.onvif.org/ver10/tptz/PanTiltSpaces/TranslationGenericSpace"/>"#),
  "up"=>("pan",r#"<tt:PanTilt x="0" y="0.1" space="http://www.onvif.org/ver10/tptz/PanTiltSpaces/TranslationGenericSpace"/>"#),
  "down"=>("pan",r#"<tt:PanTilt x="0" y="-0.1" space="http://www.onvif.org/ver10/tptz/PanTiltSpaces/TranslationGenericSpace"/>"#),
  "zoom_in"=>("zoom",r#"<tt:Zoom x="0.1" space="http://www.onvif.org/ver10/tptz/ZoomSpaces/TranslationGenericSpace"/>"#),
  "zoom_out"=>("zoom",r#"<tt:Zoom x="-0.1" space="http://www.onvif.org/ver10/tptz/ZoomSpaces/TranslationGenericSpace"/>"#),
  _=>return None
 })
}
fn relative_supported(raw:&str,kind:&str)->bool{
 let Some(d)=parse(raw).ok()else{return false};
 let Some(options)=body(&d,PTZ,"GetConfigurationOptionsResponse").and_then(|n|n.children().find(|n|n.has_tag_name((PTZ,"PTZConfigurationOptions")))).and_then(|n|n.children().find(|n|n.has_tag_name((TT,"Spaces"))))else{return false};
 let range=|node:roxmltree::Node<'_, '_>,name:&str|node.children().find(|n|n.has_tag_name((TT,name))).is_some_and(|n|{
  matches!((text_of(n,TT,"Min").and_then(|s|s.parse::<f64>().ok()),text_of(n,TT,"Max").and_then(|s|s.parse::<f64>().ok())),(Some(a),Some(b)) if a.is_finite()&&b.is_finite()&&a>=-1.0&&b<=1.0&&a<=-0.1&&b>=0.1)
 });
 let (tag,uri)=if kind=="pan"{("RelativePanTiltTranslationSpace","http://www.onvif.org/ver10/tptz/PanTiltSpaces/TranslationGenericSpace")}else if kind=="zoom"{("RelativeZoomTranslationSpace","http://www.onvif.org/ver10/tptz/ZoomSpaces/TranslationGenericSpace")}else{return false};
 options.children().filter(|n|n.has_tag_name((TT,tag))).any(|n|text_of(n,TT,"URI")==Some(uri)&&range(n,"XRange")&&(kind=="zoom"||range(n,"YRange")))
}
// One non-retried WS-Security request. A timeout/unknown reply is never
// interpreted as a rejected command: the operator must visually check first.
fn relative_once(c:&reqwest::blocking::Client,endpoint:&str,p:&Probe,profile:&str,translation:&str,end:Instant)->anyhow::Result<()>{
 let left=end.saturating_duration_since(Instant::now()).min(Duration::from_secs(3));if left.is_zero(){anyhow::bail!("deadline")}
 let mut nonce=[0u8;16];getrandom::getrandom(&mut nonce).map_err(|_|anyhow::anyhow!("random unavailable"))?;
 let created=jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
 let mut hash=ring::digest::Context::new(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY);hash.update(&nonce);hash.update(created.as_bytes());hash.update(p.password.as_bytes());
 let envelope=zeroize::Zeroizing::new(format!(r#"<s:Envelope xmlns:s="{SOAP}" xmlns:m="{PTZ}" xmlns:tt="{TT}" xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd" xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd"><s:Header><wsse:Security s:mustUnderstand="1"><wsse:UsernameToken><wsse:Username>{}</wsse:Username><wsse:Password Type="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordDigest">{}</wsse:Password><wsse:Nonce EncodingType="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary">{}</wsse:Nonce><wsu:Created>{}</wsu:Created></wsse:UsernameToken></wsse:Security></s:Header><s:Body><m:RelativeMove><m:ProfileToken>{}</m:ProfileToken><m:Translation>{translation}</m:Translation></m:RelativeMove></s:Body></s:Envelope>"#,esc(&p.username),Base64::encode_string(hash.finish().as_ref()),Base64::encode_string(&nonce),created,esc(profile)));
 let r=c.post(endpoint).timeout(left).header("Content-Type",format!("application/soap+xml; charset=utf-8; action=\"{PTZ}/RelativeMove\"")).body(envelope.as_bytes().to_vec()).send().map_err(|_|anyhow::anyhow!("move response unknown"))?;
 if !r.status().is_success(){anyhow::bail!("move response unknown")}
 let mut raw=zeroize::Zeroizing::new(String::new());r.take(262145).read_to_string(&mut raw)?;if raw.len()>262144{anyhow::bail!("oversized XML")}
 let d=parse(&raw)?;if body(&d,PTZ,"RelativeMoveResponse").is_none(){anyhow::bail!("move response unknown")}Ok(())
}
pub(super) fn ptz_move_in(app:&App,db:&Connection,b:PtzMove,owner:[u8;32],authorized:impl Fn()->std::result::Result<bool,ApiError>)->ApiResult{
 if !ptz_enabled(app)||!authorized()?{return Err(super::denied())}
 if !b.phase.is_empty()&&(b.phase!="start"||!b.valid_hold()||std::env::var("TUYA_HIKVISION_PTZ_CAMERA_ID").ok().as_deref()!=Some(b.id.as_str())){return Err(super::invalid())}
 if b.phase=="start"&&!native_hold_available(){return Err(super::conflict())}
 let native_diagonal=std::env::var("TUYA_HIKVISION_PTZ_CAMERA_ID").ok().as_deref()==Some(b.id.as_str())&&matches!(b.direction.as_str(),"up_left"|"up_right"|"down_left"|"down_right");
 let (kind,translation)=if native_diagonal {("pan","")}else{relative_translation(&b.direction).ok_or_else(super::invalid)?};
 if !b.confirmed||!super::id_ok(&b.id)||b.onvif_port==0||b.username.len()>128||b.password.len()>256||b.username.chars().any(char::is_control)||b.password.chars().any(char::is_control){return Err(super::invalid())}
 let row=super::get_row(db,&b.id).map_err(internal)?.filter(|r|r.revision==b.revision&&r.saved_revision==r.revision&&r.enabled&&!r.archived&&r.transport.starts_with("rtsp_")).ok_or_else(super::conflict)?;
 let nets=super::super::registry::networks().map_err(|_|super::invalid())?;
 if !super::address_ok(&row.address,&nets){return Err(super::invalid())}
 let expected=super::resolve_path(app,&row.address,row.port,&row.main_path)?;
 let (username,password)=if b.username.is_empty()&&b.password.is_empty(){let token:Vec<u8>=db.query_row("SELECT secret FROM camera_registry WHERE id=?1",[&row.id],|r|r.get(0)).map_err(internal)?;let raw=super::vault(app)?.camera_secret(&token).map_err(internal)?;let secret:super::Secret=serde_json::from_slice(&raw).map_err(internal)?;if !super::credentials(&secret)||secret.username.is_empty(){return Err(super::invalid())}(secret.username.clone(),secret.password.clone())}else{if b.username.is_empty(){return Err(super::invalid())}(b.username.clone(),b.password.clone())};
 let p=Probe{address:row.address.clone(),onvif_port:b.onvif_port,username,password};
 let ip=p.address.parse::<Ipv4Addr>().map_err(|_|super::invalid())?;
 let mut lock=PTZ_MOVE.try_lock().map_err(|_|super::conflict())?;
 if b.phase.is_empty()&&lock.is_some_and(|last|last.elapsed()<Duration::from_secs(3)){return Err(super::conflict())}
 *lock=Some(Instant::now());
 let _=rustls::crypto::ring::default_provider().install_default();
 let c=reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(3)).build().map_err(internal)?;
 let end=Instant::now()+Duration::from_secs(25);
 if std::env::var("TUYA_HIKVISION_PTZ_CAMERA_ID").ok().as_deref()==Some(row.id.as_str()) {
  let _serial=app.camera_write_guard()?;let _camera_lock=super::LOCK.try_lock().map_err(|_|super::conflict())?;
  if !ptz_enabled(app)||!authorized()?{return Err(super::denied())}
  let current=super::get_row(db,&b.id).map_err(internal)?.ok_or_else(super::conflict)?;
  if current.revision!=row.revision||current.saved_revision!=row.saved_revision||!current.enabled||current.archived||current.address!=row.address||current.main_path!=row.main_path{return Err(super::conflict())}
  let result=if b.phase=="start"{
   {let mut h=HOLD.lock().map_err(internal)?;retire(&b.hold_id)?;*h=Some(HoldLease{owner,revision:b.revision,direction:b.direction.clone(),confirmed:false,id:b.hold_id.clone(),camera:b.id.clone(),last:Instant::now(),stopped:false});}
   let _cleanup=HoldCleanup;
   loop {
    let ready={
     let guard=HOLD.lock().map_err(internal)?;
     let lease=guard.as_ref().ok_or_else(super::conflict)?;
     if lease.stopped||lease.expired(){eprintln!("PTZ start cancelled or confirmation expired");return Err(super::conflict())}
     lease.confirmed
    };
    if ready{break}
    std::thread::sleep(Duration::from_millis(15));
   }
   if !authorized()?||!ptz_enabled(app){return Err(super::denied())}
   hikvision_hold(ip,&p,&b.direction,||authorized().unwrap_or(false)&&ptz_enabled(app))
  }else{hikvision_native(ip,&p,&b.direction)};*lock=Some(Instant::now());
  if result.is_err(){return Err(ApiError(StatusCode::BAD_GATEWAY,"HCNetSDK PTZ не подтверждён; проверьте положение камеры, не повторяйте команду автоматически."))}
  if !authorized()?{return Err(super::denied())}
  return Ok(Json(json!({"acknowledged":true,"position_verified":false,"protocol":"hcnetsdk"})))
 }
 let device=format!("http://{ip}:{}/onvif/device_service",p.onvif_port);
 let unsupported=||ApiError(StatusCode::CONFLICT,"PTZ не подтверждён для точного профиля и относительного перемещения");
 let cap=soap(&c,&device,DEV,"GetCapabilities","<m:Category>All</m:Category>",&p,end).map_err(|_|unsupported())?;
 let media=safe_service(&cap,ip,p.onvif_port,"Media").ok_or_else(unsupported)?;
 let ptz=safe_service(&cap,ip,p.onvif_port,"PTZ").ok_or_else(unsupported)?;
 let raw=soap(&c,&media,MEDIA,"GetProfiles","",&p,end).map_err(|_|unsupported())?;
 let prof=profiles(&raw).map_err(|_|unsupported())?;
 let document=parse(&raw).map_err(|_|unsupported())?;
 let count=body(&document,MEDIA,"GetProfilesResponse").ok_or_else(unsupported)?.children().filter(|n|n.has_tag_name((MEDIA,"Profiles"))).count();
 if prof.is_empty()||prof.len()>8||count!=prof.len(){return Err(unsupported())}
 let mut matched=vec![];
 for pr in &prof{
  let content=format!("<m:StreamSetup><tt:Stream>RTP-Unicast</tt:Stream><tt:Transport><tt:Protocol>RTSP</tt:Protocol></tt:Transport></m:StreamSetup><m:ProfileToken>{}</m:ProfileToken>",esc(&pr.token));
  let raw=soap(&c,&media,MEDIA,"GetStreamUri",&content,&p,end).map_err(|_|unsupported())?;
  let (port,path)=rtsp(&raw,ip).ok_or_else(unsupported)?;
  if port==row.port&&path==expected.as_str(){matched.push(pr)}
 }
 if matched.len()!=1{return Err(unsupported())}
 let pr=matched[0];if pr.source.is_empty(){return Err(unsupported())}let config=pr.ptz.as_deref().ok_or_else(unsupported)?;
 let raw=soap(&c,&ptz,PTZ,"GetConfigurationOptions",&format!("<m:ConfigurationToken>{}</m:ConfigurationToken>",esc(config)),&p,end).map_err(|_|unsupported())?;
 if !relative_supported(&raw,kind){return Err(unsupported())}
 // Serial camera writes cannot race the final revision check or the move.
 let _serial=app.camera_write_guard()?;
 let _camera_lock=super::LOCK.try_lock().map_err(|_|super::conflict())?;
 if !ptz_enabled(app)||!authorized()?{return Err(super::denied())}
 let current=super::get_row(db,&b.id).map_err(internal)?.ok_or_else(super::conflict)?;
 if current.revision!=row.revision||current.saved_revision!=row.saved_revision||!current.enabled||current.archived||current.address!=row.address||current.main_path!=row.main_path{return Err(super::conflict())}
 let result=relative_once(&c,&ptz,&p,&pr.token,translation,end);
 *lock=Some(Instant::now());
 if result.is_err(){return Err(ApiError(StatusCode::BAD_GATEWAY,"Результат PTZ неизвестен. Проверьте положение камеры, не повторяйте команду автоматически."))}
 if !authorized()?{return Err(super::denied())}
 Ok(Json(json!({"acknowledged":true,"position_verified":false,"relative_step":0.1})))
}
// Credentials are delivered only via a private pipe; no protocol fallback after a move.
fn hikvision_native(ip:Ipv4Addr,p:&Probe,direction:&str)->anyhow::Result<()>{
 use std::io::Write;
 use std::process::{Command,Stdio};
 if p.username.is_empty()||p.username.len()>63||p.password.len()>63||p.username.chars().any(char::is_control)||p.password.chars().any(char::is_control){anyhow::bail!("invalid SDK credentials")}
 let executable=std::env::var("TUYA_HIKVISION_PTZ_HELPER")?;
 if !std::path::Path::new(&executable).is_absolute(){anyhow::bail!("helper path must be absolute")}
 let mut child=Command::new(executable).env_clear().arg(ip.to_string()).arg(direction).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
 let written=(||->std::io::Result<()>{let mut input=child.stdin.take().ok_or_else(||std::io::Error::other("missing pipe"))?;writeln!(input,"{}",p.username)?;writeln!(input,"{}",p.password)?;Ok(())})();
 if written.is_err(){let _=child.wait();anyhow::bail!("SDK credential pipe failed")}
 let status=child.wait()?;if !status.success(){eprintln!("PTZ SDK step exit={:?}",status.code());anyhow::bail!("SDK command unconfirmed")}
 Ok(())
}
fn hikvision_hold(ip:Ipv4Addr,p:&Probe,direction:&str,authorized:impl Fn()->bool)->anyhow::Result<()>{
 use std::io::Write;use std::process::{Command,Stdio};
 if p.username.is_empty()||p.username.len()>63||p.password.len()>63||p.username.chars().any(char::is_control)||p.password.chars().any(char::is_control){anyhow::bail!("invalid SDK credentials")}
 let executable=std::env::var("TUYA_HIKVISION_PTZ_HELPER")?;
 if !std::path::Path::new(&executable).is_absolute(){anyhow::bail!("helper path must be absolute")}
 let mut child=Command::new(executable).env_clear().arg(ip.to_string()).arg(direction).arg("hold").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
 let mut input=child.stdin.take().ok_or_else(||anyhow::anyhow!("missing pipe"))?;
 let result=(||->anyhow::Result<()>{writeln!(input,"{}",p.username)?;writeln!(input,"{}",p.password)?;
  let end=Instant::now()+Duration::from_secs(30);
  while Instant::now()<end&&authorized(){
   if let Some(status)=child.try_wait()?{if status.success(){return Ok(())}anyhow::bail!("SDK command unconfirmed")}
   let alive=HOLD.lock().ok().and_then(|h|h.as_ref().map(|h|!h.stopped&&h.last.elapsed()<Duration::from_millis(1200))).unwrap_or(false);
   if !alive{break}input.write_all(b"H")?;
   for _ in 0..10{
    std::thread::sleep(Duration::from_millis(10));
    if HOLD.lock().map_or(true,|g|g.as_ref().is_none_or(|h|h.stopped)){return Ok(())}
   }
  }Ok(())})();
 drop(input);let status=child.wait()?;result?;if !status.success(){eprintln!("PTZ SDK hold exit={:?}",status.code());anyhow::bail!("SDK command unconfirmed")}Ok(())
}
fn profiles(raw:&str)->anyhow::Result<Vec<Profile>>{
 let d=parse(raw)?;let n=body(&d,MEDIA,"GetProfilesResponse").ok_or_else(||anyhow::anyhow!("no profiles response"))?;
 let mut out=vec![];
 for p in n.children().filter(|n|n.has_tag_name((MEDIA,"Profiles"))).take(32){
  let Some(token)=p.attribute("token").filter(|t|!t.is_empty()&&t.len()<=128&&!t.chars().any(char::is_control))else{continue};
  let Some(enc)=p.children().find(|n|n.has_tag_name((TT,"VideoEncoderConfiguration")))else{continue};
  let Some(res)=enc.children().find(|n|n.has_tag_name((TT,"Resolution")))else{continue};
  let number=|n,tag|text_of(n,TT,tag).and_then(|s|s.parse::<u32>().ok()).unwrap_or(0);
  let (width,height)=(number(res,"Width"),number(res,"Height"));if !(1..=16384).contains(&width)||!(1..=16384).contains(&height){continue}
  let rate=enc.children().find(|n|n.has_tag_name((TT,"RateControl")));
  let source=p.children().find(|n|n.has_tag_name((TT,"VideoSourceConfiguration"))).and_then(|n|text_of(n,TT,"SourceToken")).filter(|s|s.len()<=128&&!s.chars().any(char::is_control)).unwrap_or("").to_owned();
  let codec=text_of(enc,TT,"Encoding").filter(|s|matches!(*s,"H264"|"H265"|"JPEG"|"MPEG4")).unwrap_or("").to_owned();
  let ptz=p.children().find(|n|n.has_tag_name((TT,"PTZConfiguration"))).and_then(|n|n.attribute("token")).filter(|s|!s.is_empty()&&s.len()<=128&&!s.chars().any(char::is_control)).map(str::to_owned);
  out.push(Profile{token:token.into(),source,width,height,bitrate:rate.map(|n|number(n,"BitrateLimit")).unwrap_or(0),fps:rate.map(|n|number(n,"FrameRateLimit")).unwrap_or(0),codec,ptz});
 }
 out.sort_by_key(|p|std::cmp::Reverse((u64::from(p.width)*u64::from(p.height),p.bitrate,p.fps)));
 Ok(out)
}
fn rtsp(raw:&str,ip:Ipv4Addr)->Option<(u16,String)>{
 let d=parse(raw).ok()?;let n=body(&d,MEDIA,"GetStreamUriResponse")?.children().find(|n|n.has_tag_name((MEDIA,"MediaUri")))?;
 let uri=zeroize::Zeroizing::new(text_of(n,TT,"Uri")?.to_string());let u=reqwest::Url::parse(&uri).ok()?;
 if u.scheme()!="rtsp"||u.host_str()!=Some(ip.to_string().as_str())||!u.username().is_empty()||u.password().is_some()||u.fragment().is_some(){return None}
 let port=u.port().unwrap_or(554);if port==0{return None}
 // All discovered paths, including proprietary credential-bearing queries, are sealed before projection.
 let path=if let Some(q)=u.query(){format!("{}?{}",u.path(),q)}else{u.path().to_owned()};
 super::path_ok(&path).then_some((port,path))
}
fn device_info(raw:&str)->Option<Value>{
 let d=parse(raw).ok()?;let n=body(&d,DEV,"GetDeviceInformationResponse")?;
 let value=|tag|{
  let mut nodes=n.children().filter(|c|c.has_tag_name((DEV,tag)));
  let Some(node)=nodes.next()else{return String::new()};
  if nodes.next().is_some()||node.children().any(|c|c.is_element()){return String::new()}
  node.text().map(str::trim).filter(|v|v.len()<=128&&!v.chars().any(char::is_control)).unwrap_or("").to_owned()
 };
 Some(json!({"manufacturer":value("Manufacturer"),"model":value("Model"),"firmware":value("FirmwareVersion")}))
}
// Prefer the highest quality profile from each distinct known video source
// before spending the remaining bounded URI budget on secondary profiles.
fn probe_order(profiles:&[Profile])->Vec<&Profile>{
 let mut seen=std::collections::BTreeSet::new();let mut first=vec![];let mut rest=vec![];
 for p in profiles{
  if !p.source.is_empty()&&seen.insert(p.source.as_str()){first.push(p)}else{rest.push(p)}
 }
 first.extend(rest);first
}
fn probe(app:&App,p:&Probe,ip:Ipv4Addr)->anyhow::Result<Value>{
 let _=rustls::crypto::ring::default_provider().install_default();
 let c=reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(3)).build()?;
 let end=Instant::now()+Duration::from_secs(28);let device=format!("http://{ip}:{}/onvif/device_service",p.onvif_port);
 let media=soap(&c,&device,DEV,"GetCapabilities","<m:Category>Media</m:Category>",p,end).ok().and_then(|v|safe_media(&v,ip,p.onvif_port)).unwrap_or_else(||format!("http://{ip}:{}/onvif/media_service",p.onvif_port));
 let raw=soap(&c,&media,MEDIA,"GetProfiles","",p,end).map_err(|_|anyhow::anyhow!("profiles request failed"))?;let profiles=profiles(&raw)?;if profiles.is_empty(){anyhow::bail!("no video profiles")}
 let mut found=vec![];
 for pr in probe_order(&profiles).into_iter().take(8){
  let content=format!("<m:StreamSetup><tt:Stream>RTP-Unicast</tt:Stream><tt:Transport><tt:Protocol>RTSP</tt:Protocol></tt:Transport></m:StreamSetup><m:ProfileToken>{}</m:ProfileToken>",esc(&pr.token));
  if let Ok(raw)=soap(&c,&media,MEDIA,"GetStreamUri",&content,p,end){if let Some((port,path))=rtsp(&raw,ip){found.push((pr,port,path));}}
 }
 let Some((main,_,_))=found.first()else{anyhow::bail!("no safe RTSP URI")};
 let describe=|pr:&Profile|json!({"width":pr.width,"height":pr.height,"bitrate":pr.bitrate,"fps":pr.fps,"codec":pr.codec});
 // Distinct ONVIF video source tokens, not profile count, represent candidate
 // channels. Unknown source tokens stay separate rather than pairing cameras.
 let mut channels=Vec::new();let mut seen=std::collections::BTreeSet::new();
 for (pr,port,path) in &found{
  let key=if pr.source.is_empty(){format!("profile:{}",pr.token)}else{format!("source:{}",pr.source)};
  if !seen.insert(key){continue}
  let sub=found.iter().rev().find(|(other,pt,pa)|!pr.source.is_empty()&&other.source==pr.source&&pt==port&&pa!=path&&(u64::from(other.width)*u64::from(other.height)<u64::from(pr.width)*u64::from(pr.height)||other.bitrate>0&&pr.bitrate>other.bitrate));
  let main_path=super::seal_path(app,&p.address,*port,path).map_err(|_|anyhow::anyhow!("seal failed"))?;
  let sub_path=match sub{Some((_,_,pa))=>super::seal_path(app,&p.address,*port,pa).map_err(|_|anyhow::anyhow!("seal failed"))?,None=>String::new()};
  channels.push(json!({"number":channels.len()+1,"source_known":!pr.source.is_empty(),"port":port,"main_path":main_path,"sub_path":sub_path,"main":describe(pr),"sub":sub.map(|(pr,_,_)|describe(pr)),"verified_stream":false}));
 }
 let primary=channels.first().cloned().ok_or_else(||anyhow::anyhow!("no safe RTSP URI"))?;
 let info=soap(&c,&device,DEV,"GetDeviceInformation","",p,end).ok().and_then(|raw|device_info(&raw)).unwrap_or(Value::Null);
 let ptz=main.ptz.as_deref().and_then(|token|{
  let raw=soap(&c,&device,DEV,"GetCapabilities","<m:Category>PTZ</m:Category>",p,end).ok()?;
  let endpoint=safe_service(&raw,ip,p.onvif_port,"PTZ")?;
  let request=format!("<m:ConfigurationToken>{}</m:ConfigurationToken>",esc(token));
  let raw=soap(&c,&endpoint,PTZ,"GetConfigurationOptions",&request,p,end).ok()?;ptz_options(&raw)
 }).unwrap_or_else(||json!({"configuration_present":main.ptz.is_some(),"continuous_pan_tilt":null,"continuous_zoom":null,"control_available":false}));
 let mut result=primary;result["reported_sources"]=json!(profiles.iter().filter(|p|!p.source.is_empty()).map(|p|p.source.as_str()).collect::<std::collections::BTreeSet<_>>().len());result["channels"]=json!(channels);result["partial"]=json!(profiles.len()>8||found.len()<profiles.len());result["sealed_paths"]=json!(true);result["device"]=info;result["ptz"]=ptz;Ok(result)
}
pub(in crate::http) fn probe_in(app:&App,p:Probe,authorized:impl Fn()->std::result::Result<bool,ApiError>)->ApiResult{
 if !app.production||!authorized()?{return Err(super::denied())}
 let nets=super::super::registry::networks().map_err(|_|super::invalid())?;
 if !super::address_ok(&p.address,&nets)||p.onvif_port==0||p.username.len()>128||p.password.len()>256||p.username.chars().any(char::is_control)||p.password.chars().any(char::is_control)||p.username.is_empty()&&!p.password.is_empty(){return Err(super::invalid())}
 let mut g=PROBE.try_lock().map_err(|_|super::conflict())?;if g.is_some_and(|t|t.elapsed()<Duration::from_secs(3)){return Err(super::conflict())}
 *g=Some(Instant::now());let result=probe(app,&p,p.address.parse().map_err(|_|super::invalid())?);*g=Some(Instant::now());
 if !authorized()?{return Err(super::denied())}result.map(Json).map_err(|e|ApiError(StatusCode::BAD_GATEWAY,match e.to_string().as_str(){
  "profiles request failed"=>"ONVIF GetProfiles: камера не приняла запрос. Проверьте ONVIF-порт и учётные данные.",
  "no video profiles"=>"ONVIF: ответ получен, но совместимые видеопрофили отсутствуют.",
  "no safe RTSP URI"=>"ONVIF: профили получены, но камера не вернула допустимый RTSP URI.",
  _=>"ONVIF: не удалось получить или безопасно сохранить потоки."
 }))
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn relative_ptz_is_bounded_and_requires_advertised_space(){
  for d in ["left","right","up","down","zoom_in","zoom_out"]{let (k,x)=relative_translation(d).unwrap();assert!(matches!(k,"pan"|"zoom"));assert!(x.contains("0.1")&&!x.contains("ContinuousMove"))}
  assert!(relative_translation("stop; arbitrary").is_none());
  let xml=format!(r#"<s:Envelope xmlns:s="{SOAP}" xmlns:p="{PTZ}" xmlns:t="{TT}"><s:Body><p:GetConfigurationOptionsResponse><p:PTZConfigurationOptions><t:Spaces><t:RelativeZoomTranslationSpace><t:URI>http://www.onvif.org/ver10/tptz/ZoomSpaces/TranslationGenericSpace</t:URI><t:XRange><t:Min>-1</t:Min><t:Max>1</t:Max></t:XRange></t:RelativeZoomTranslationSpace></t:Spaces></p:PTZConfigurationOptions></p:GetConfigurationOptionsResponse></s:Body></s:Envelope>"#);
  assert!(relative_supported(&xml,"zoom"));assert!(!relative_supported(&xml,"pan"));assert!(!relative_supported(&xml.replace("<t:Max>1</t:Max>","<t:Max>0.05</t:Max>"),"zoom"));
 }
 #[test]fn ptz_capability_only(){
  let r=|min:&str,max:&str|format!(r#"<s:Envelope xmlns:s="{SOAP}" xmlns:p="{PTZ}" xmlns:t="{TT}"><s:Body><p:GetConfigurationOptionsResponse><p:PTZConfigurationOptions><t:Spaces><t:ContinuousPanTiltVelocitySpace><t:URI>http://www.onvif.org/ver10/tptz/PanTiltSpaces/VelocityGenericSpace</t:URI><t:XRange><t:Min>{min}</t:Min><t:Max>{max}</t:Max></t:XRange><t:YRange><t:Min>-1</t:Min><t:Max>1</t:Max></t:YRange></t:ContinuousPanTiltVelocitySpace></t:Spaces></p:PTZConfigurationOptions></p:GetConfigurationOptionsResponse></s:Body></s:Envelope>"#);
  assert_eq!(ptz_options(&r("-1","1")).unwrap()["continuous_pan_tilt"],true);
  assert_eq!(ptz_options(&r("0","1")).unwrap()["continuous_pan_tilt"],false);
  assert_eq!(ptz_options(&r("-1","NaN")).unwrap()["continuous_pan_tilt"],false);
  assert_eq!(ptz_options(&r("-1","1")).unwrap()["control_available"],false);
 }
 #[test]fn device_info_minimal_projection(){
  let f=|content:&str|format!(r#"<s:Envelope xmlns:s="{SOAP}" xmlns:d="{DEV}"><s:Body><d:GetDeviceInformationResponse>{content}</d:GetDeviceInformationResponse></s:Body></s:Envelope>"#);
  let raw=f("<d:Manufacturer> Hikvision </d:Manufacturer><d:Model>Fixture-1</d:Model><d:FirmwareVersion>1.0</d:FirmwareVersion><d:SerialNumber>private</d:SerialNumber>");
  assert_eq!(device_info(&raw),Some(json!({"manufacturer":"Hikvision","model":"Fixture-1","firmware":"1.0"})));
  let raw=f("<d:Manufacturer>Dahua</d:Manufacturer><d:Model>A</d:Model><d:Model>B</d:Model><d:FirmwareVersion><d:Nested>x</d:Nested></d:FirmwareVersion>");
  assert_eq!(device_info(&raw),Some(json!({"manufacturer":"Dahua","model":"","firmware":""})));
  assert!(device_info("<not-soap/>").is_none());
 }
 #[test]fn stream_uri_policy(){let ip="192.168.1.2".parse().unwrap();let fixture=|u:&str|format!(r#"<s:Envelope xmlns:s="{SOAP}" xmlns:m="{MEDIA}" xmlns:t="{TT}"><s:Body><m:GetStreamUriResponse><m:MediaUri><t:Uri>{}</t:Uri></m:MediaUri></m:GetStreamUriResponse></s:Body></s:Envelope>"#,esc(u));assert_eq!(rtsp(&fixture("rtsp://192.168.1.2:554/Streaming/Channels/101"),ip),Some((554,"/Streaming/Channels/101".into())));for u in ["rtsp://127.0.0.1/x","http://192.168.1.2/x","rtsp://a:b@192.168.1.2/x"]{assert!(rtsp(&fixture(u),ip).is_none())}}
 #[test]fn uri_budget_prefers_distinct_known_sources(){
  let p=|token:&str,source:&str|Profile{token:token.into(),source:source.into(),width:1920,height:1080,bitrate:1000,fps:15,codec:"H264".into(),ptz:None};
  let profiles=vec![p("a-main","a"),p("a-sub","a"),p("unknown",""),p("b-main","b"),p("b-sub","b")];
  assert_eq!(probe_order(&profiles).iter().map(|p|p.token.as_str()).collect::<Vec<_>>(),vec!["a-main","b-main","a-sub","unknown","b-sub"]);
 }
 #[test]fn ranked_profiles(){let p=|token:&str,w:u32,h:u32|format!(r#"<m:Profiles token="{token}"><t:VideoSourceConfiguration><t:SourceToken>sensor1</t:SourceToken></t:VideoSourceConfiguration><t:VideoEncoderConfiguration><t:Resolution><t:Width>{w}</t:Width><t:Height>{h}</t:Height></t:Resolution><t:Encoding>H264</t:Encoding></t:VideoEncoderConfiguration></m:Profiles>"#);let f=format!(r#"<s:Envelope xmlns:s="{SOAP}" xmlns:m="{MEDIA}" xmlns:t="{TT}"><s:Body><m:GetProfilesResponse>{}{}</m:GetProfilesResponse></s:Body></s:Envelope>"#,p("sub",640,360),p("main",1920,1080));let a=profiles(&f).unwrap();assert_eq!(a[0].token,"main");assert_eq!(a[1].token,"sub");}
}

