//! Read-only Yandex Smart Home API client and isolated OAuth sync.
use anyhow::{bail,Result};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::{io::Read,path::Path,time::{Duration,SystemTime,UNIX_EPOCH},thread};
use zeroize::{Zeroize,ZeroizeOnDrop};
use crate::{vault::Vault,cache::Cache};
const API:&str="https://api.iot.yandex.net/v1.0/user/info";
const TOKEN:&str="https://oauth.yandex.ru/token";
const MAX:usize=4*1024*1024;
#[derive(Deserialize,Serialize,Zeroize,ZeroizeOnDrop)]
struct TokenRecord{client_id:String,client_secret:String,access_token:String,refresh_token:Option<String>,#[zeroize(skip)]expires_at:f64,#[serde(default="view_scope")]scope:String}
fn view_scope()->String{"iot:view".into()}
fn scope(s:&str)->Result<String>{
    let parts:std::collections::BTreeSet<_>=s.split_whitespace().collect();
    if parts==std::collections::BTreeSet::from(["iot:view"]){Ok(view_scope())}
    else if parts==std::collections::BTreeSet::from(["iot:view","iot:control"]){Ok("iot:view iot:control".into())}
    else{bail!("unsupported OAuth scope")}
}
static CLOUD_IO:std::sync::Mutex<()>=std::sync::Mutex::new(());
pub(crate) fn live_enabled(dir:&Path)->bool{
    use std::os::unix::fs::MetadataExt;
    let p=dir.join("yandex-live.enabled");
    std::fs::symlink_metadata(&p).ok().is_some_and(|m|m.is_file()&&m.nlink()==1&&m.uid()==rustix::process::getuid().as_raw()&&m.mode()&0o077==0&&m.len()<=8)
      &&std::fs::read_to_string(&p).ok().is_some_and(|v|v.trim()=="1")
}
fn now()->Result<i64>{Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs().try_into()?)}
fn valid_id(s:&str)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))}
fn text(v:Option<&Value>,limit:usize)->String{v.and_then(Value::as_str).unwrap_or("").chars().filter(|c|!c.is_control()).take(limit).collect()}
fn token_str(s:&str)->bool{!s.is_empty()&&s.len()<=8192&&s.bytes().all(|b|b.is_ascii_graphic())}
impl TokenRecord{
    fn validate(&self)->Result<()>{
        if scope(&self.scope).is_err()||!valid_id(&self.client_id)||!token_str(&self.client_secret)||!token_str(&self.access_token)||self.refresh_token.as_ref().is_some_and(|v|!token_str(v))||!self.expires_at.is_finite(){bail!("invalid OAuth record")}
        Ok(())
    }
    fn refreshed(&self,v:&Value,now:i64)->Result<Self>{
        let new_scope=match v.get("scope"){Some(s)=>scope(s.as_str().unwrap_or(""))?,None=>scope(&self.scope)?};
        if new_scope.contains("iot:control")&&!self.scope.contains("iot:control"){bail!("unexpected OAuth scope")}
        let access=v.get("access_token").and_then(Value::as_str).filter(|s|token_str(s)).ok_or_else(||anyhow::anyhow!("missing access token"))?;
        let expires=v.get("expires_in").and_then(Value::as_i64).filter(|n|(1..=366*86400).contains(n)).ok_or_else(||anyhow::anyhow!("invalid expiry"))?;
        let refresh=match v.get("refresh_token"){Some(v) if !v.is_null()=>Some(v.as_str().filter(|s|token_str(s)).ok_or_else(||anyhow::anyhow!("invalid refresh token"))?.into()),_=>self.refresh_token.clone()};
        Ok(Self{client_id:self.client_id.clone(),client_secret:self.client_secret.clone(),access_token:access.into(),refresh_token:refresh,expires_at:now as f64+expires as f64,scope:new_scope})
    }
}
struct Client(reqwest::blocking::Client);
impl Client{
    fn new()->Result<Self>{
        let _=rustls::crypto::ring::default_provider().install_default();
        Ok(Self(reqwest::blocking::Client::builder().https_only(true).no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(5)).timeout(Duration::from_secs(25)).build().map_err(|_|anyhow::anyhow!("TLS client setup failed"))?))
    }
    fn response(r:reqwest::blocking::RequestBuilder)->Result<Value>{
        let r=r.send().map_err(|_|anyhow::anyhow!("Yandex network error"))?;
        if !r.status().is_success(){bail!("Yandex API HTTP {}",r.status().as_u16())}
        let mut buf=zeroize::Zeroizing::new(Vec::new());
        r.take((MAX+1) as u64).read_to_end(&mut buf).map_err(|_|anyhow::anyhow!("Yandex response read failed"))?;
        if buf.len()>MAX{bail!("Yandex response too large")}
        serde_json::from_slice(&buf).map_err(|_|anyhow::anyhow!("invalid Yandex response"))
    }
    fn fetch(&self,r:&TokenRecord)->Result<Value>{Self::response(self.0.get(API).bearer_auth(&r.access_token))}
    fn refresh(&self,r:&TokenRecord)->Result<TokenRecord>{
        let refresh=r.refresh_token.as_deref().ok_or_else(||anyhow::anyhow!("OAuth reauthorization required"))?;
        let mut reply=Self::response(self.0.post(TOKEN).basic_auth(&r.client_id,Some(&r.client_secret)).form(&[("grant_type","refresh_token"),("refresh_token",refresh)]))?;
        let result=r.refreshed(&reply,now()?);
        // No raw response or credential values are logged.
        for k in ["access_token","refresh_token"]{if let Some(Value::String(mut s))=reply.get_mut(k).map(std::mem::take){s.zeroize()}}
        result
    }
}
fn safe_value(v:&Value,depth:u8)->Value{
    if depth>5{return Value::Null}
    match v{
        Value::String(_)=>json!(text(Some(v),200)),
        Value::Array(a)=>json!(a.iter().take(100).map(|v|safe_value(v,depth+1)).collect::<Vec<_>>()),
        Value::Object(o)=>Value::Object(o.iter().filter(|(k,_)|!["token","secret","password","credential","cookie","authorization","api_key","local_key","quasar"].iter().any(|s|k.to_ascii_lowercase().contains(s))).take(80).map(|(k,v)|(k.chars().take(80).collect(),safe_value(v,depth+1))).collect()),
        _=>v.clone()
    }
}
pub(crate) fn normalize(raw:&Value,stamp:&str)->Result<Value>{
    if raw["status"]!="ok"{bail!("Yandex inventory not successful")}
    let rows=raw["devices"].as_array().ok_or_else(||anyhow::anyhow!("invalid inventory"))?;
    if rows.len()>10000{bail!("too many devices")}
    let rooms:std::collections::BTreeMap<_,_>=raw["rooms"].as_array().into_iter().flatten().take(10000).filter_map(|r|Some((r["id"].as_str()?,text(r.get("name"),128)))).collect();
    let mut out=std::collections::BTreeMap::new();
    for row in rows{
        let Some(id)=row["id"].as_str().filter(|s|valid_id(s))else{continue};
        let mut functions=vec![];let mut values=vec![];
        for kind in ["capabilities","properties"]{
            for item in row[kind].as_array().into_iter().flatten().take(256){
                let ty=text(item.get("type"),128);
                if ty.is_empty(){continue}
                let params=safe_value(item.get("parameters").unwrap_or(&Value::Null),0);
                let state=safe_value(item.get("state").unwrap_or(&Value::Null),0);
                let updated=item["last_updated"].as_f64().filter(|x|x.is_finite()&&*x>0.);
                functions.push(json!({"kind":kind,"type":ty,"parameters":params,"state":state,"retrievable":item["retrievable"].as_bool(),"reportable":item["reportable"].as_bool(),"last_updated":updated}));
                if !state["value"].is_null(){
                    let instance=state["instance"].as_str().or(params["instance"].as_str()).unwrap_or_else(||ty.rsplit('.').next().unwrap_or(""));
                    values.push(json!({"type":ty,"instance":instance.chars().take(80).collect::<String>(),"value":state["value"],"unit":params["unit"],"last_updated":updated}));
                }
            }
        }
        let info:serde_json::Map<String,Value>=["manufacturer","model","hw_version","sw_version"].into_iter().filter_map(|k|row["device_info"].get(k).and_then(Value::as_str).map(|s|(k.to_owned(),json!(s.chars().take(128).collect::<String>())))).collect();
        let name=text(row.get("name"),128);
        out.insert(id.to_owned(),json!({"id":id,"name":if name.is_empty(){"Без названия".into()}else{name},"type":text(row.get("type"),128),"room":row["room"].as_str().and_then(|r|rooms.get(r)).cloned().unwrap_or_default(),"state":match row["state"].as_str(){Some(s@("online"|"offline"))=>s,_=>"unknown"},"values":values,"functions":functions,"device_info":info}));
    }
    Ok(json!({"checked_at":stamp,"devices":out.into_values().collect::<Vec<_>>()}))
}
fn read_record(v:&Vault,path:&Path)->Result<TokenRecord>{
    let raw=v.read_json_bytes(path)?;
    let r:TokenRecord=serde_json::from_slice(&raw).map_err(|_|anyhow::anyhow!("invalid OAuth record"))?;
    r.validate()?;Ok(r)
}
fn fetch(client:&Client,r:&TokenRecord)->Result<Value>{
    let stamp=jiff::Timestamp::now().to_string();
    normalize(&client.fetch(r)?,&stamp)
}
/// Real read-only diagnostic: no refresh, no writes, no token output.
pub fn probe(key:&Path,record:&Path)->Result<Value>{
    let vault=Vault::open(key)?;let r=read_record(&vault,record)?;
    if r.expires_at<=now()? as f64+60.{bail!("token expiry too near; read-only probe refused")}
    let data=fetch(&Client::new()?,&r)?;
    Ok(json!({"status":"ok","devices":data["devices"].as_array().map_or(0,Vec::len),"refresh_performed":false}))
}
fn delay(failures:u32)->u64{if failures==0{120}else{(120u64<<failures.min(4)).min(1800)}}
/// Explicit isolated worker. Never run against copied refresh credentials while Python owns them.
pub fn run(dir:&Path,iterations:u32)->Result<()>{
    if std::env::var("TUYA_RUST_YANDEX_SYNC").as_deref()!=Ok("1")||dir.file_name().and_then(|s|s.to_str())!=Some("rust-yandex-pilot"){bail!("explicit isolated Yandex pilot required")}
    if iterations>100{bail!("invalid iteration limit")}
    let _lock=crate::permanent::lock_private(dir)?;
    let vault=Vault::open(&dir.join("master.key"))?;
    let mut cache=Cache::open(&dir.join("rust-pilot.sqlite"))?;
    let client=Client::new()?;
    let path=dir.join("yandex_oauth.enc");let mut failures=0u32;let mut count=0u32;
    loop{
        let result=(||->Result<(usize,usize)>{
            let mut r=read_record(&vault,&path)?;
            if r.expires_at<=now()? as f64+60.{
                if std::env::var("TUYA_RUST_YANDEX_REFRESH").as_deref()!=Ok("1"){bail!("OAuth refresh explicitly disabled")}
                // A failed refresh can have an ambiguous outcome (remote rotation).
                // Require operator recovery rather than repeating it automatically.
                r=client.refresh(&r).map_err(|_|anyhow::anyhow!("fatal OAuth refresh failure"))?;
                // Persist rotated refresh token before the next remote call.
                // Stop on persistence failure: never reuse a potentially rotated refresh token.
                if vault.write_json(&path,&r).is_err(){return Err(anyhow::anyhow!("fatal OAuth persistence failure"))}
            }
            let data=fetch(&client,&r)?;
            vault.write_json(&dir.join("yandex_inventory.enc"),&data)?;
            let tx=cache.writer().transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let n=crate::cloud_cache::capture_climate(&tx,&data,now()?)?;
            tx.commit()?;
            Ok((data["devices"].as_array().map_or(0,Vec::len),n))
        })();
        match result{
            Ok((devices,samples))=>{failures=0;println!("{}",json!({"status":"ok","devices":devices,"new_climate_samples":samples,"next_seconds":delay(0)}));},
            Err(e) if matches!(e.to_string().as_str(),"fatal OAuth persistence failure"|"fatal OAuth refresh failure")=>bail!("OAuth refresh or persistence failed; manual recovery required"),
            Err(_)=>{failures=failures.saturating_add(1);println!("{}",json!({"status":"error","failures":failures,"next_seconds":delay(failures)}));}
        }
        count+=1;if iterations!=0&&count>=iterations{if failures>0{bail!("sync did not complete")}return Ok(())}
        thread::sleep(Duration::from_secs(delay(failures)));
    }
}
/// Background cloud reads owned by the combined private pilot. Never refresh
/// copied OAuth credentials; the original controller may still own them.
pub(crate) type SyncReply=std::sync::mpsc::SyncSender<std::result::Result<(usize,usize),&'static str>>;
fn manual_allowed(failures:u32,elapsed:Duration)->bool{
    elapsed>=Duration::from_secs(if failures==0{30}else{delay(failures)})
}
pub(crate) fn combined_readonly(db:&Path,key:&Path,dir:&Path,stop:&std::sync::atomic::AtomicBool,requests:std::sync::mpsc::Receiver<SyncReply>,status:&std::sync::Mutex<Value>,production:bool)->Result<()>{
    use std::sync::{atomic::Ordering,mpsc::RecvTimeoutError};
    let vault=Vault::open(key)?;let mut cache=Cache::open(db)?;let client=Client::new()?;
    let mut failures=0u32;let mut pending:Option<SyncReply>=None;
    let refresh=production&&(std::env::var("TUYA_RUST_YANDEX_REFRESH").as_deref()==Ok("1")||live_enabled(dir));
    while !stop.load(Ordering::Acquire){
        *status.lock().map_err(|_|anyhow::anyhow!("sync status lock"))?=json!({"result":"syncing","interval":120,"error":null});
        let result=(||->Result<(usize,usize,bool)>{
            let _guard=CLOUD_IO.lock().map_err(|_|anyhow::anyhow!("cloud lock"))?;
            let path=dir.join("yandex_oauth.enc");
            let mut r=read_record(&vault,&path).map_err(|_|anyhow::anyhow!("OAuth record unavailable"))?;
            if r.expires_at<=now()? as f64+60.{
                if !refresh{bail!("OAuth refresh required")}
                let marker=dir.join("yandex_refresh_pending.enc");
                if marker.exists(){bail!("OAuth recovery required")}
                // Write a durable marker BEFORE the remote rotation. No blind retry after an ambiguous outcome.
                vault.write_json(&marker,&json!({"started_at":now()?})).map_err(|_|anyhow::anyhow!("OAuth recovery required"))?;
                r=client.refresh(&r).map_err(|_|anyhow::anyhow!("OAuth recovery required"))?;
                vault.write_json(&path,&r).map_err(|_|anyhow::anyhow!("OAuth recovery required"))?;
                std::fs::remove_file(&marker).map_err(|_|anyhow::anyhow!("OAuth recovery required"))?;
                std::fs::File::open(dir)?.sync_all()?;
            }
            let data=fetch_live(&client,&r,cache.writer())?;
            vault.write_json(&dir.join("yandex_inventory.enc"),&data)?;
            let tx=cache.writer().transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let n=crate::cloud_cache::capture_climate(&tx,&data,now()?)?;tx.commit()?;
            Ok((data["devices"].as_array().map_or(0,Vec::len),n,r.scope.contains("iot:control")))
        })();
        let at=now()?;
        let state=match result{
            Ok((n,s,control))=>{
                failures=0;if let Some(r)=pending.take(){let _=r.try_send(Ok((n,s)));}
                json!({"result":"ok","count":n,"new_climate_samples":s,"interval":120,"checked_at":at,"error":null,"control_scope":control})
            }
            Err(e)=>{
                failures=failures.saturating_add(1);
                if let Some(r)=pending.take(){let _=r.try_send(Err("sync_failed"));}
                let msg=match e.to_string().as_str(){"OAuth record unavailable"=>"Авторизация не настроена или повреждена","OAuth refresh required"=>"Требуется продление авторизации","OAuth recovery required"=>"Продление не подтверждено; требуется повторная авторизация","Yandex API HTTP 401"=>"Яндекс отклонил токен; требуется повторная авторизация","Yandex API HTTP 403"=>"Недостаточно разрешений Яндекса","Yandex network error"=>"Нет связи с API Яндекса",_=>"Облачное чтение не подтверждено"};
                json!({"result":"error","interval":delay(failures),"checked_at":at,"error":msg})
            }
        };
        println!("{}",json!({"cloud":"yandex","status":state["result"],"refresh":false,"details":state}));
        *status.lock().map_err(|_|anyhow::anyhow!("sync status lock"))?=state;
        let since=std::time::Instant::now();
        while since.elapsed()<Duration::from_secs(delay(failures)){
            if stop.load(Ordering::Acquire){return Ok(())}
            match requests.recv_timeout(Duration::from_millis(100)){
                Ok(r) if manual_allowed(failures,since.elapsed())=>{pending=Some(r);break},
                Ok(r)=>{let _=r.try_send(Err("rate_limited"));},
                Err(RecvTimeoutError::Timeout)=>{},
                Err(RecvTimeoutError::Disconnected)=>return Ok(())
            }
        }
    }
    Ok(())
}

// All endpoint hosts are fixed. Serialize OAuth rotation, authorization and cloud commands.
fn live_record(v:&Vault,dir:&Path)->Result<TokenRecord>{
    let r=read_record(v,&dir.join("yandex_oauth.enc"))?;
    if r.expires_at<=now()? as f64+30.{bail!("OAuth expired")}Ok(r)
}
fn device(client:&Client,r:&TokenRecord,id:&str,timeout:u64)->Result<Value>{
    if !valid_id(id){bail!("invalid id")}
    let v=Client::response(client.0.get(format!("https://api.iot.yandex.net/v1.0/devices/{id}")).bearer_auth(&r.access_token).timeout(Duration::from_secs(timeout)))?;
    if v["status"]!="ok"||v["id"]!=id{bail!("device response mismatch")}Ok(v)
}
fn fetch_live(client:&Client,r:&TokenRecord,c:&rusqlite::Connection)->Result<Value>{
    let mut raw=Client::response(client.0.get(API).bearer_auth(&r.access_token).timeout(Duration::from_secs(10)))?;
    let mut q=c.prepare("SELECT cloud_id FROM yandex_visible ORDER BY cloud_id LIMIT 16")?;
    let selected=q.query_map([],|row|row.get::<_,String>(0))?.collect::<rusqlite::Result<std::collections::BTreeSet<_>>>()?;drop(q);
    let started=std::time::Instant::now();
    if let Some(rows)=raw["devices"].as_array_mut(){
        for row in rows{
            let Some(id)=row["id"].as_str().filter(|s|selected.contains(*s))else{continue};
            if started.elapsed()>Duration::from_secs(12){break}
            if let Ok(detail)=device(client,r,id,2){for field in ["state","capabilities","properties"]{if let Some(x)=detail.get(field){row[field]=x.clone();}}}
        }
    }
    normalize(&raw,&jiff::Timestamp::now().to_string())
}
pub(crate) fn control_scope(key:&Path,dir:&Path)->bool{
    Vault::open(key).and_then(|v|live_record(&v,dir)).is_ok_and(|r|r.scope.contains("iot:control"))
}
fn device_verification_url(value:&Value)->bool{matches!(value.as_str(),Some("https://oauth.yandex.ru/device"|"https://ya.ru/device"))}
pub(crate) fn authorize_start(key:&Path,dir:&Path)->Result<Value>{
    let _guard=CLOUD_IO.try_lock().map_err(|_|anyhow::anyhow!("cloud busy"))?;
    let v=Vault::open(key)?;let r=read_record(&v,&dir.join("yandex_oauth.enc"))?;
    let pending=dir.join("yandex_authorize_pending.enc");
    if let Ok(old)=v.read_json(&pending){if old["expires"].as_i64().unwrap_or(0)>now()?{return Ok(json!({"user_code":old["user_code"],"verification_url":if device_verification_url(&old["verification_url"]){old["verification_url"].as_str().unwrap_or("https://oauth.yandex.ru/device")}else{"https://oauth.yandex.ru/device"},"expires_at":old["expires"],"interval":old["interval"]}))}}
    let client=Client::new()?;
    let mut reply=Client::response(client.0.post("https://oauth.yandex.ru/device/code").form(&[("client_id",r.client_id.as_str()),("scope","iot:view iot:control")]).timeout(Duration::from_secs(10)))?;
    let code=reply["device_code"].as_str().filter(|s|token_str(s)).ok_or_else(||anyhow::anyhow!("invalid device code"))?;
    let user=reply["user_code"].as_str().filter(|s|s.len()<=32&&!s.is_empty()&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-')).ok_or_else(||anyhow::anyhow!("invalid user code"))?;
    if !device_verification_url(&reply["verification_url"]){bail!("invalid verification URL")}
    let verification_url=reply["verification_url"].as_str().ok_or_else(||anyhow::anyhow!("invalid verification URL"))?;
    let interval=reply["interval"].as_i64().filter(|n|(1..=60).contains(n)).ok_or_else(||anyhow::anyhow!("invalid interval"))?;
    let expires=now()?+reply["expires_in"].as_i64().filter(|n|(1..=600).contains(n)).ok_or_else(||anyhow::anyhow!("invalid expiry"))?;
    v.write_json(&pending,&json!({"device_code":code,"user_code":user,"verification_url":verification_url,"interval":interval,"next":now()?+interval,"expires":expires}))?;
    let result=json!({"user_code":user,"verification_url":verification_url,"expires_at":expires,"interval":interval});
    if let Some(Value::String(mut s))=reply.get_mut("device_code").map(std::mem::take){s.zeroize()}Ok(result)
}
pub(crate) fn authorize_finish(key:&Path,dir:&Path,c:&rusqlite::Connection)->Result<Value>{
    let _guard=CLOUD_IO.try_lock().map_err(|_|anyhow::anyhow!("cloud busy"))?;
    let v=Vault::open(key)?;let path=dir.join("yandex_oauth.enc");let old=read_record(&v,&path)?;
    let pending=dir.join("yandex_authorize_pending.enc");let mut p=v.read_json(&pending)?;
    let n=now()?;if p["expires"].as_i64().unwrap_or(0)<=n{bail!("authorization expired")}
    if p["next"].as_i64().unwrap_or(i64::MAX)>n{bail!("authorization rate limited")}
    let interval=p["interval"].as_i64().filter(|n|(1..=60).contains(n)).ok_or_else(||anyhow::anyhow!("invalid interval"))?;
    p["next"]=json!(n+interval);v.write_json(&pending,&p)?;
    let code=p["device_code"].as_str().filter(|s|token_str(s)).ok_or_else(||anyhow::anyhow!("invalid device code"))?;
    let client=Client::new()?;
    let response=client.0.post(TOKEN).basic_auth(&old.client_id,Some(&old.client_secret)).form(&[("grant_type","device_code"),("code",code)]).timeout(Duration::from_secs(10)).send().map_err(|_|anyhow::anyhow!("OAuth network error"))?;
    let status=response.status();let mut bytes=zeroize::Zeroizing::new(Vec::new());response.take(65537).read_to_end(&mut bytes)?;if bytes.len()>65536{bail!("OAuth response too large")}
    let mut reply:Value=serde_json::from_slice(&bytes).map_err(|_|anyhow::anyhow!("invalid OAuth response"))?;
    if !status.is_success(){if reply["error"]=="authorization_pending"{return Ok(json!({"pending":true}))}bail!("OAuth authorization rejected")}
    let granted=match reply.get("scope"){Some(s)=>scope(s.as_str().unwrap_or(""))?,None=>"iot:view iot:control".into()};
    let access=reply["access_token"].as_str().filter(|s|token_str(s)).ok_or_else(||anyhow::anyhow!("missing access token"))?.to_owned();
    let refresh=reply["refresh_token"].as_str().filter(|s|token_str(s)).ok_or_else(||anyhow::anyhow!("missing refresh token"))?.to_owned();
    let expires=reply["expires_in"].as_i64().filter(|n|(1..=366*86400).contains(n)).ok_or_else(||anyhow::anyhow!("invalid expiry"))?;
    let r=TokenRecord{client_id:old.client_id.clone(),client_secret:old.client_secret.clone(),access_token:access,refresh_token:Some(refresh),expires_at:n as f64+expires as f64,scope:granted};
    for k in ["access_token","refresh_token"]{if let Some(Value::String(mut s))=reply.get_mut(k).map(std::mem::take){s.zeroize()}}
    // Do not replace an existing household with a different account accidentally.
    let data=fetch(&client,&r)?;let mut q=c.prepare("SELECT cloud_id FROM yandex_visible")?;
    let selected=q.query_map([],|row|row.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    if !selected.is_empty()&&!data["devices"].as_array().is_some_and(|rows|rows.iter().any(|d|d["id"].as_str().is_some_and(|id|selected.iter().any(|s|s==id)))){bail!("different household")}
    v.write_json(&path,&r)?;v.write_json(&dir.join("yandex_inventory.enc"),&data)?;
    for name in ["yandex_refresh_pending.enc","yandex_authorize_pending.enc"]{let f=dir.join(name);if f.exists(){std::fs::remove_file(f)?}}
    std::fs::File::open(dir)?.sync_all()?;
    Ok(json!({"pending":false,"control_scope":r.scope.contains("iot:control")}))
}
// Only fixed supported capability shapes; no arbitrary provider commands or relative changes.
fn command_specs(d:&Value)->Vec<Value>{
    let ty=d["type"].as_str().unwrap_or("");
    let light=ty=="devices.types.light"||ty.starts_with("devices.types.light.");
    let power=light||matches!(ty,"devices.types.socket"|"devices.types.switch")||ty.starts_with("devices.types.switch.");
    let media=ty.starts_with("devices.types.media_device")||ty.starts_with("devices.types.smart_speaker");
    let mut out=vec![];
    for cap in d["capabilities"].as_array().into_iter().flatten(){
        if cap["retrievable"]!=true{continue}
        let t=cap["type"].as_str().unwrap_or("");let i=cap["state"]["instance"].as_str().unwrap_or("");let value=&cap["state"]["value"];
        if (power&&t=="devices.capabilities.on_off"&&i=="on"&&cap["parameters"]["split"]!=true||media&&t=="devices.capabilities.toggle"&&matches!(i,"pause"|"mute")&&cap["parameters"]["instance"]==i)&&value.is_boolean(){
            out.push(json!({"type":t,"instance":i,"value":value}));
        }else if ((light&&i=="brightness")||(media&&i=="volume"))&&t=="devices.capabilities.range"&&cap["parameters"]["instance"]==i&&cap["parameters"]["random_access"]==true{
            let r=&cap["parameters"]["range"];
            if let (Some(min),Some(max),Some(step),Some(x))=(r["min"].as_f64(),r["max"].as_f64(),r["precision"].as_f64(),value.as_f64()){
                if min>=0.&&max<=100.&&min<max&&step>0.&&step<=max-min&&x>=min&&x<=max{out.push(json!({"type":t,"instance":i,"value":value,"min":min,"max":max,"step":step}));}
            }
        }
    }out
}
fn validate_command(spec:&Value,value:&Value)->bool{
    if spec["value"].is_boolean(){return value.is_boolean()}
    let Some(x)=value.as_f64()else{return false};let Some(lo)=spec["min"].as_f64()else{return false};let Some(hi)=spec["max"].as_f64()else{return false};let Some(step)=spec["step"].as_f64()else{return false};
    x>=lo&&x<=hi&&((x-lo)/step-((x-lo)/step).round()).abs()<1e-7
}
pub(crate) fn inspect(key:&Path,dir:&Path,id:&str)->Result<Value>{
    let _guard=CLOUD_IO.try_lock().map_err(|_|anyhow::anyhow!("cloud busy"))?;
    let v=Vault::open(key)?;let r=live_record(&v,dir)?;let d=device(&Client::new()?,&r,id,8)?;
    Ok(json!({"online":d["state"]=="online","controls":command_specs(&d),"control_scope":r.scope.contains("iot:control")}))
}
pub(crate) fn action(key:&Path,dir:&Path,id:&str,instance:&str,expected:&Value,value:&Value,check:impl FnOnce()->Result<()>)->Result<Value>{
    let _guard=CLOUD_IO.try_lock().map_err(|_|anyhow::anyhow!("cloud busy"))?;
    let v=Vault::open(key)?;let r=live_record(&v,dir)?;
    if !r.scope.contains("iot:control"){bail!("control scope required")}
    let client=Client::new()?;let d=device(&client,&r,id,6)?;
    if d["state"]!="online"{bail!("device unavailable")}
    let specs=command_specs(&d);let spec=specs.iter().find(|s|s["instance"]==instance).ok_or_else(||anyhow::anyhow!("unsupported capability"))?;
    if spec["value"]!=*expected||expected==value||!validate_command(spec,value){bail!("state changed or invalid value")}
    check()?;
    println!("{}",json!({"cloud":"yandex","event":"manual_action_intent","instance":instance}));
    let body=json!({"devices":[{"id":id,"actions":[{"type":spec["type"],"state":{"instance":instance,"value":value}}]}]});
    let reply=Client::response(client.0.post("https://api.iot.yandex.net/v1.0/devices/actions").bearer_auth(&r.access_token).header("Content-Type","application/json").body(body.to_string()).timeout(Duration::from_secs(6)))?;
    let done=reply["status"]=="ok"&&reply["devices"].as_array().is_some_and(|rows|rows.iter().any(|d|d["id"]==id&&d["capabilities"].as_array().is_some_and(|cs|cs.iter().any(|c|c["type"]==spec["type"]&&c["state"]["instance"]==instance&&c["state"]["action_result"]["status"]=="DONE"))));
    // A DONE result alone is not treated as physical confirmation. Never retry a command automatically.
    let confirmed=done&&device(&client,&r,id,6).ok().is_some_and(|d|d["state"]=="online"&&command_specs(&d).iter().any(|s|s["instance"]==instance&&s["value"]==*value));
    Ok(json!({"accepted":done,"confirmed":confirmed}))
}

#[cfg(test)]mod tests{
    use super::*;
    #[test]fn exact_device_verification_urls(){
        for url in ["https://oauth.yandex.ru/device","https://ya.ru/device"]{assert!(device_verification_url(&json!(url)))}
        for url in ["http://ya.ru/device","https://ya.ru/device?redirect=other","https://ya.ru/device/","https://oauth.yandex.ru.evil.invalid/device","https://ya.ru@evil.invalid/device","https://ya.ru:443/device"]{assert!(!device_verification_url(&json!(url)))}
        assert!(!device_verification_url(&Value::Null));
    }
    #[test]fn cloud_commands_are_bounded(){
        let d=json!({"type":"devices.types.light","capabilities":[{"retrievable":true,"type":"devices.capabilities.range","parameters":{"instance":"brightness","random_access":true,"range":{"min":1,"max":100,"precision":1}},"state":{"instance":"brightness","value":40}},{"retrievable":true,"type":"devices.capabilities.on_off","parameters":{"split":false},"state":{"instance":"on","value":true}}]});
        let specs=command_specs(&d);assert_eq!(specs.len(),2);assert!(validate_command(&specs[0],&json!(50)));assert!(!validate_command(&specs[0],&json!(101)));assert!(!validate_command(&specs[0],&json!(5.5)));
        let mut other=d.clone();other["type"]=json!("devices.types.openable");assert!(command_specs(&other).is_empty());
        assert!(command_specs(&json!({"type":"devices.types.smart_speaker.yandex.station","capabilities":[]})).is_empty());
        assert_eq!(scope("iot:control iot:view").unwrap(),"iot:view iot:control");
    }
    #[test]fn manual_sync_respects_rate_and_backoff(){
        assert!(!manual_allowed(0,Duration::from_secs(29)));
        assert!(manual_allowed(0,Duration::from_secs(30)));
        assert!(!manual_allowed(1,Duration::from_secs(239)));
        assert!(manual_allowed(1,Duration::from_secs(240)));
    }
    #[test]fn refresh_scope_and_rotation(){
        let r=TokenRecord{client_id:"synthetic".into(),client_secret:"secret".into(),access_token:"old".into(),refresh_token:Some("old-refresh".into()),expires_at:0.,scope:view_scope()};
        let n=r.refreshed(&json!({"access_token":"new","refresh_token":"rotated","expires_in":3600,"scope":"iot:view"}),100).unwrap();
        assert_eq!(n.refresh_token.as_deref(),Some("rotated"));assert_eq!(n.expires_at,3700.);
        assert!(r.refreshed(&json!({"access_token":"new","expires_in":3600,"scope":"iot:view iot:control"}),100).is_err());
        assert!(r.refreshed(&json!({"access_token":"new","expires_in":0}),100).is_err());
        assert_eq!([delay(0),delay(1),delay(2),delay(3),delay(4),delay(9)],[120,240,480,960,1800,1800]);
    }
    #[test]fn normalized_inventory_drops_secrets(){
        let v=normalize(&json!({"status":"ok","rooms":[{"id":"r","name":"Room"}],"devices":[{"id":"test","name":"Sensor","room":"r","quasar_info":{"token":"secret"},"properties":[{"type":"devices.properties.float","parameters":{"unit":"unit.temperature.celsius","password":"secret"},"state":{"instance":"temperature","value":21},"last_updated":100}]}]}),"test").unwrap();
        assert_eq!(v["devices"][0]["room"],"Room");assert_eq!(v["devices"][0]["values"][0]["value"],21);assert!(!v.to_string().contains("secret"));assert!(normalize(&json!({"status":"error","devices":[]}),"test").is_err());
    }
}
