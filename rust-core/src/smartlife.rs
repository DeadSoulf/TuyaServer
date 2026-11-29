//! One-time Smart Life QR import, isolated admin preview only.
//! No persistent cloud token, no remote device writes, no automatic retry.
use anyhow::{bail,Result};
use serde_json::{json,Value};
use zeroize::{Zeroizing,Zeroize,ZeroizeOnDrop};
use std::{io::Read,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
use base64ct::{Base64,Encoding};
use ring::{aead,hmac};
use md5::{Md5,Digest};
const CLIENT:&str="HA_3y9q4ak7g4ephrvke";
const LOGIN:&str="https://apigw.iotbing.com/v1.0/m/life/home-assistant/qrcode/tokens";
const MAX:u64=4*1024*1024;
#[derive(Zeroize,ZeroizeOnDrop)]
struct Pending{owner:String,code:String,qr:String,#[zeroize(skip)]expires:Instant}
pub(crate) struct SmartLife{pending:Option<Pending>,last:Option<Instant>}
impl Default for SmartLife{fn default()->Self{Self{pending:None,last:None}}}
fn client()->Result<reqwest::blocking::Client>{
    let _=rustls::crypto::ring::default_provider().install_default();
    reqwest::blocking::Client::builder().https_only(true).no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(5)).timeout(Duration::from_secs(25)).build().map_err(|_|anyhow::anyhow!("TLS setup failed"))
}
fn request(r:reqwest::blocking::RequestBuilder)->Result<Value>{
    let res=r.send().map_err(|_|anyhow::anyhow!("Smart Life network error"))?;
    if !res.status().is_success(){bail!("Smart Life HTTP {}",res.status().as_u16())}
    let mut b=Zeroizing::new(Vec::new());res.take(MAX+1).read_to_end(&mut b)?;
    if b.len() as u64>MAX{bail!("response too large")}
    serde_json::from_slice(&b).map_err(|_|anyhow::anyhow!("invalid Smart Life response"))
}
fn valid(s:&str,max:usize)->bool{!s.is_empty()&&s.len()<=max&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))}
fn endpoint(s:&str)->Result<String>{
    let u=reqwest::Url::parse(&if s.contains("://"){s.to_owned()}else{format!("https://{s}")})?;
    let h=u.host_str().ok_or_else(||anyhow::anyhow!("missing cloud host"))?;
    if u.scheme()!="https"||!u.username().is_empty()||u.password().is_some()||u.port_or_known_default()!=Some(443)||u.path()!="/"||u.query().is_some()||u.fragment().is_some()||!["tuya.com","tuyaus.com","tuyaeu.com","tuyacn.com","tuyain.com","iotbing.com","tuyasmart.com"].iter().any(|d|h==*d||h.ends_with(&format!(".{d}"))){bail!("unknown cloud host")}
    Ok(format!("https://{h}"))
}
fn mac(k:&[u8],s:&[u8])->String{hex::encode(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,k),s).as_ref())}
fn derive(rid:&str,refresh:&str)->(Zeroizing<String>,Zeroizing<[u8;16]>){
    let mut h=Md5::new();h.update(rid.as_bytes());h.update(refresh.as_bytes());
    let hash=Zeroizing::new(hex::encode(h.finalize()));
    let secret=Zeroizing::new(mac(rid.as_bytes(),hash.as_bytes()));
    let mut key=[0;16];key.copy_from_slice(&secret.as_bytes()[..16]);(hash,Zeroizing::new(key))
}
fn nonce()->Result<[u8;12]>{
    let mut raw=[0u8;12];getrandom::getrandom(&mut raw).map_err(|_|anyhow::anyhow!("random source unavailable"))?;
    // Provider protocol uses ASCII nonce bytes. Use unbiased hexadecimal bytes.
    for b in &mut raw{*b=b"0123456789abcdef"[(*b&15) as usize]}Ok(raw)
}
fn encrypt(key:&[u8;16],n:[u8;12],raw:&[u8])->Result<String>{
    let k=aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM,key).map_err(|_|anyhow::anyhow!("AES key"))?);
    let mut buf=Zeroizing::new(raw.to_vec());k.seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(n),aead::Aad::empty(),&mut *buf).map_err(|_|anyhow::anyhow!("AES encryption"))?;
    Ok(format!("{}{}",Base64::encode_string(&n),Base64::encode_string(&buf)))
}
fn decrypt(key:&[u8;16],s:&str)->Result<Value>{
    if s.len()>MAX as usize{bail!("encrypted reply too large")}
    let mut buf=Zeroizing::new(Base64::decode_vec(s).map_err(|_|anyhow::anyhow!("invalid encrypted reply"))?);
    if buf.len()<28{bail!("short encrypted reply")}
    let n:[u8;12]=buf[..12].try_into()?;let k=aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM,key).map_err(|_|anyhow::anyhow!("AES key"))?);
    let p=k.open_in_place(aead::Nonce::assume_unique_for_key(n),aead::Aad::empty(),&mut buf[12..]).map_err(|_|anyhow::anyhow!("reply authentication failed"))?;
    serde_json::from_slice(p).map_err(|_|anyhow::anyhow!("invalid decrypted reply"))
}
fn rid()->Result<String>{
    let mut b=[0;16];getrandom::getrandom(&mut b).map_err(|_|anyhow::anyhow!("random source unavailable"))?;
    b[6]=(b[6]&15)|64;b[8]=(b[8]&63)|128;let s=hex::encode(b);
    Ok(format!("{}-{}-{}-{}-{}",&s[..8],&s[8..12],&s[12..16],&s[16..20],&s[20..]))
}
fn millis()->Result<u128>{Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())}
fn get(c:&reqwest::blocking::Client,host:&str,path:&str,access:&str,refresh:&str,params:Option<Value>)->Result<Vec<Value>>{
    let rid=rid()?;let (hash,key)=derive(&rid,refresh);
    let t=millis()?.to_string();
    let enc=if let Some(p)=params{encrypt(&key,nonce()?,&serde_json::to_vec(&p)?)?}else{String::new()};
    let sign=mac(hash.as_bytes(),format!("X-appKey={CLIENT}||X-requestId={rid}||X-time={t}||X-token={access}{enc}").as_bytes());
    let mut r=c.get(format!("{host}{path}")).header("X-appKey",CLIENT).header("X-requestId",rid).header("X-sid","").header("X-time",t).header("X-token",access).header("X-sign",sign);
    if !enc.is_empty(){let mut url=reqwest::Url::parse(&format!("{host}{path}"))?;url.query_pairs_mut().append_pair("encdata",&enc);r=r.build().map_err(|_|anyhow::anyhow!("invalid request")).map(|mut r|{*r.url_mut()=url;r}).and_then(|r|Ok(c.get(r.url().clone()).headers(r.headers().clone())))?;}
    let reply=request(r)?;
    if reply["success"]!=true{bail!("Smart Life request rejected")}
    let data=decrypt(&key,reply["result"].as_str().ok_or_else(||anyhow::anyhow!("missing encrypted result"))?)?;
    let rows=data.as_array().ok_or_else(||anyhow::anyhow!("expected device list"))?;
    if rows.len()>10000{bail!("too many records")}
    Ok(rows.clone())
}
impl SmartLife{
    pub(crate) fn start(&mut self,owner:&str,code:&str)->Result<Value>{
        if code.len()<3||!valid(code,64){bail!("invalid user code")}
        let now=Instant::now();
        if self.last.is_some_and(|t|now.duration_since(t)<Duration::from_secs(5)){bail!("wait five seconds")}
        self.last=Some(now);self.pending=None;
        let c=client()?;let url=format!("{LOGIN}?clientid={CLIENT}&usercode={code}&schema=haauthorize");
        let r=request(c.post(url))?;
        if r["success"]!=true{bail!("QR not issued")}
        let token=r["result"]["qrcode"].as_str().filter(|s|valid(s,1024)).ok_or_else(||anyhow::anyhow!("invalid QR token"))?;
        let qr=qrcode::QrCode::with_error_correction_level(format!("tuyaSmart--qrLogin?token={token}").as_bytes(),qrcode::EcLevel::M).map_err(|_|anyhow::anyhow!("QR encoding failed"))?;
        let w=qr.width();let colors=qr.to_colors();let mut matrix=vec![vec![false;w+8];w+8];
        for y in 0..w{for x in 0..w{matrix[y+4][x+4]=colors[y*w+x]==qrcode::Color::Dark}}
        self.pending=Some(Pending{owner:owner.into(),code:code.into(),qr:token.into(),expires:Instant::now()+Duration::from_secs(180)});
        Ok(json!({"matrix":matrix,"expires_in":180}))
    }
    pub(crate) fn cancel(&mut self,owner:&str){if self.pending.as_ref().is_some_and(|p|p.owner==owner){self.pending=None}}
    pub(crate) fn finish(&mut self,owner:&str)->Result<Option<Vec<Value>>>{
        let p=self.pending.as_ref().filter(|p|p.owner==owner&&Instant::now()<p.expires).ok_or_else(||anyhow::anyhow!("QR expired"))?;
        let c=client()?;
        let r=request(c.get(format!("{LOGIN}/{}?clientid={CLIENT}&usercode={}",p.qr,p.code)))?;
        if r["success"]!=true{return Ok(None)}
        self.pending=None; // One-time authorization; never persist or refresh this session.
        let info=&r["result"];
        let host=endpoint(info["endpoint"].as_str().or(info["end_point"].as_str()).ok_or_else(||anyhow::anyhow!("missing endpoint"))?)?;
        let access=Zeroizing::new(info["access_token"].as_str().filter(|s|!s.is_empty()&&s.len()<=8192&&s.bytes().all(|b|b.is_ascii_graphic())).ok_or_else(||anyhow::anyhow!("missing token"))?.to_owned());
        let refresh=Zeroizing::new(info["refresh_token"].as_str().filter(|s|!s.is_empty()&&s.len()<=8192&&s.bytes().all(|b|b.is_ascii_graphic())).ok_or_else(||anyhow::anyhow!("missing refresh token"))?.to_owned());
        let expiry=r["t"].as_u64().and_then(|t|info["expire_time"].as_u64().and_then(|x|x.checked_mul(1000)).and_then(|x|t.checked_add(x))).ok_or_else(||anyhow::anyhow!("invalid expiry"))? as u128;
        if expiry<=millis()?+60_000{bail!("session expires too soon")}
        let homes=get(&c,&host,"/v1.0/m/life/users/homes",&access,&refresh,None)?;
        if homes.len()>100{bail!("too many homes")}
        let mut items=std::collections::BTreeMap::new();
        for home in homes{
            if expiry<=millis()?+60_000{bail!("session expires too soon")}
            let hid=home["ownerId"].as_str().map(str::to_owned).or_else(||home["ownerId"].as_u64().map(|x|x.to_string())).filter(|s|valid(s,128)).ok_or_else(||anyhow::anyhow!("invalid home ID"))?;
            for d in get(&c,&host,"/v1.0/m/life/ha/home/devices",&access,&refresh,Some(json!({"homeId":hid})))?{
                if let Some(id)=d["id"].as_str().filter(|s|valid(s,128)){items.insert(id.to_owned(),d);}
                if items.len()>10000{bail!("too many devices")}
            }
        }
        Ok(Some(items.into_values().collect()))
    }
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn crypto_fixture_and_endpoint_policy(){
        let(h,k)=derive("12345678-1234-4234-9234-123456789012","synthetic-refresh");
        assert_eq!(&**h,"00d3cbbef009103511b57638b3d0688f");assert_eq!(std::str::from_utf8(&*k).unwrap(),"dfe6be06bab1b0e4");
        let enc=encrypt(&k,*b"123456789012",br#"{"homeId":"123"}"#).unwrap();
        assert_eq!(enc,"MTIzNDU2Nzg5MDEyKXC5wS0Mdbafz460WJSlBk1gU5goRaUL3lu0JvLiS6M=");assert_eq!(decrypt(&k,&enc).unwrap()["homeId"],"123");
        assert!(decrypt(&[0;16],&enc).is_err());
        assert_eq!(endpoint("openapi.tuyaeu.com").unwrap(),"https://openapi.tuyaeu.com");
        for bad in ["http://tuya.com","https://tuya.com.evil.test","https://user@tuya.com","https://tuya.com:444","https://tuya.com/path"]{assert!(endpoint(bad).is_err())}
    }
}
