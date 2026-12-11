//! Read-only ONVIF Media1 discovery. No redirects, arbitrary hosts or URI credentials.
use super::*;
use base64ct::{Base64,Encoding};
use std::{io::Read,time::{Duration,Instant},net::Ipv4Addr,sync::Mutex};
const SOAP:&str="http://www.w3.org/2003/05/soap-envelope";
const DEV:&str="http://www.onvif.org/ver10/device/wsdl";
const MEDIA:&str="http://www.onvif.org/ver10/media/wsdl";
const TT:&str="http://www.onvif.org/ver10/schema";
static PROBE:Mutex<Option<Instant>>=Mutex::new(None);
#[derive(Deserialize,zeroize::ZeroizeOnDrop)]#[serde(deny_unknown_fields)]
pub(in crate::http) struct Probe{address:String,onvif_port:u16,#[serde(default)]username:String,#[serde(default)]password:String}
#[derive(Clone,Debug)]
struct Profile{token:String,source:String,width:u32,height:u32,bitrate:u32,fps:u32,codec:String}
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
 let request=zeroize::Zeroizing::new(format!(r#"<s:Envelope xmlns:s="{SOAP}" xmlns:m="{ns}" xmlns:tt="{TT}" xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd" xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd"><s:Header>{header}</s:Header><s:Body><m:{op}>{content}</m:{op}></s:Body></s:Envelope>"#));
 let r=c.post(endpoint).timeout(left).header("Content-Type",format!("application/soap+xml; charset=utf-8; action=\"{ns}/{op}\"")).body(request.as_bytes().to_vec()).send().map_err(|_|anyhow::anyhow!("ONVIF connection failed"))?;
 if !r.status().is_success(){anyhow::bail!("ONVIF request rejected")}
 let mut raw=zeroize::Zeroizing::new(String::new());r.take(262145).read_to_string(&mut raw)?;if raw.len()>262144{anyhow::bail!("oversized XML")}Ok(raw)
}
fn safe_media(raw:&str,ip:Ipv4Addr,port:u16)->Option<String>{
 let d=parse(raw).ok()?;let n=body(&d,DEV,"GetCapabilitiesResponse")?.children().find(|n|n.has_tag_name((DEV,"Capabilities")))?;
 let uri=text_of(n.children().find(|n|n.has_tag_name((TT,"Media")))?,TT,"XAddr")?;
 let u=reqwest::Url::parse(uri).ok()?;
 if u.scheme()!="http"||u.host_str()!=Some(ip.to_string().as_str())||u.port_or_known_default()!=Some(port)||!u.username().is_empty()||u.password().is_some()||u.query().is_some()||u.fragment().is_some()||!super::path_ok(u.path()){return None}
 Some(u.to_string())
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
  out.push(Profile{token:token.into(),source,width,height,bitrate:rate.map(|n|number(n,"BitrateLimit")).unwrap_or(0),fps:rate.map(|n|number(n,"FrameRateLimit")).unwrap_or(0),codec});
 }
 out.sort_by_key(|p|std::cmp::Reverse((u64::from(p.width)*u64::from(p.height),p.bitrate,p.fps)));
 Ok(out)
}
fn rtsp(raw:&str,ip:Ipv4Addr)->Option<(u16,String)>{
 let d=parse(raw).ok()?;let n=body(&d,MEDIA,"GetStreamUriResponse")?.children().find(|n|n.has_tag_name((MEDIA,"MediaUri")))?;
 let uri=zeroize::Zeroizing::new(text_of(n,TT,"Uri")?.to_string());let u=reqwest::Url::parse(&uri).ok()?;
 if u.scheme()!="rtsp"||u.host_str()!=Some(ip.to_string().as_str())||!u.username().is_empty()||u.password().is_some()||u.fragment().is_some(){return None}
 let port=u.port().unwrap_or(554);if port==0{return None}
 // Query parameters can contain opaque credentials; reject suspicious secret-bearing keys.
 if u.query_pairs().any(|(k,_)|{let k=k.to_ascii_lowercase();["pass","auth","token","secret","key","user"].iter().any(|s|k.contains(s))}){return None}
 let path=if let Some(q)=u.query(){format!("{}?{}",u.path(),q)}else{u.path().to_owned()};
 super::path_ok(&path).then_some((port,path))
}
fn probe(p:&Probe,ip:Ipv4Addr)->anyhow::Result<Value>{
 let _=rustls::crypto::ring::default_provider().install_default();
 let c=reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(3)).build()?;
 let end=Instant::now()+Duration::from_secs(20);let device=format!("http://{ip}:{}/onvif/device_service",p.onvif_port);
 let media=soap(&c,&device,DEV,"GetCapabilities","<m:Category>Media</m:Category>",p,end).ok().and_then(|v|safe_media(&v,ip,p.onvif_port)).unwrap_or_else(||format!("http://{ip}:{}/onvif/media_service",p.onvif_port));
 let raw=soap(&c,&media,MEDIA,"GetProfiles","",p,end)?;let profiles=profiles(&raw)?;if profiles.is_empty(){anyhow::bail!("no video profiles")}
 let mut found=vec![];
 for pr in profiles.iter().take(8){
  let content=format!("<m:StreamSetup><tt:Stream>RTP-Unicast</tt:Stream><tt:Transport><tt:Protocol>RTSP</tt:Protocol></tt:Transport></m:StreamSetup><m:ProfileToken>{}</m:ProfileToken>",esc(&pr.token));
  if let Ok(raw)=soap(&c,&media,MEDIA,"GetStreamUri",&content,p,end){if let Some((port,path))=rtsp(&raw,ip){found.push((pr,port,path));}}
 }
 let Some((main,port,path))=found.first()else{anyhow::bail!("no safe RTSP URI")};
 let sub=found.iter().rev().find(|(pr,pt,pa)|!main.source.is_empty()&&pr.source==main.source&&pt==port&&pa!=path&&(u64::from(pr.width)*u64::from(pr.height)<u64::from(main.width)*u64::from(main.height)||pr.bitrate>0&&main.bitrate>pr.bitrate));
 let describe=|pr:&Profile|json!({"width":pr.width,"height":pr.height,"bitrate":pr.bitrate,"fps":pr.fps,"codec":pr.codec});
 Ok(json!({"port":port,"main_path":path,"main":describe(main),"sub_path":sub.map(|(_,_,path)|path.as_str()).unwrap_or(""),"sub":sub.map(|(pr,_,_)|describe(pr)),"verified_stream":false}))
}
pub(in crate::http) fn probe_in(app:&App,p:Probe,authorized:impl Fn()->std::result::Result<bool,ApiError>)->ApiResult{
 if !app.production||!authorized()?{return Err(super::denied())}
 let nets=super::super::registry::networks().map_err(|_|super::invalid())?;
 if !super::address_ok(&p.address,&nets)||p.onvif_port==0||p.username.len()>128||p.password.len()>256||p.username.chars().any(char::is_control)||p.password.chars().any(char::is_control)||p.username.is_empty()&&!p.password.is_empty(){return Err(super::invalid())}
 let mut g=PROBE.try_lock().map_err(|_|super::conflict())?;if g.is_some_and(|t|t.elapsed()<Duration::from_secs(3)){return Err(super::conflict())}
 *g=Some(Instant::now());let result=probe(&p,p.address.parse().map_err(|_|super::invalid())?);*g=Some(Instant::now());
 if !authorized()?{return Err(super::denied())}result.map(Json).map_err(|_|ApiError(StatusCode::BAD_GATEWAY,"ONVIF не вернул доступные потоки. Проверьте порт, учётную запись ONVIF или укажите RTSP вручную."))
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn stream_uri_policy(){let ip="192.168.1.2".parse().unwrap();let fixture=|u:&str|format!(r#"<s:Envelope xmlns:s="{SOAP}" xmlns:m="{MEDIA}" xmlns:t="{TT}"><s:Body><m:GetStreamUriResponse><m:MediaUri><t:Uri>{}</t:Uri></m:MediaUri></m:GetStreamUriResponse></s:Body></s:Envelope>"#,esc(u));assert_eq!(rtsp(&fixture("rtsp://192.168.1.2:554/Streaming/Channels/101"),ip),Some((554,"/Streaming/Channels/101".into())));for u in ["rtsp://127.0.0.1/x","http://192.168.1.2/x","rtsp://a:b@192.168.1.2/x","rtsp://192.168.1.2/x?token=abc"]{assert!(rtsp(&fixture(u),ip).is_none())}}
 #[test]fn ranked_profiles(){let p=|token:&str,w:u32,h:u32|format!(r#"<m:Profiles token="{token}"><t:VideoSourceConfiguration><t:SourceToken>sensor1</t:SourceToken></t:VideoSourceConfiguration><t:VideoEncoderConfiguration><t:Resolution><t:Width>{w}</t:Width><t:Height>{h}</t:Height></t:Resolution><t:Encoding>H264</t:Encoding></t:VideoEncoderConfiguration></m:Profiles>"#);let f=format!(r#"<s:Envelope xmlns:s="{SOAP}" xmlns:m="{MEDIA}" xmlns:t="{TT}"><s:Body><m:GetProfilesResponse>{}{}</m:GetProfilesResponse></s:Body></s:Envelope>"#,p("sub",640,360),p("main",1920,1080));let a=profiles(&f).unwrap();assert_eq!(a[0].token,"main");assert_eq!(a[1].token,"sub");}
}

