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
struct TokenRecord{client_id:String,client_secret:String,access_token:String,refresh_token:Option<String>,#[zeroize(skip)]expires_at:f64}
fn now()->Result<i64>{Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs().try_into()?)}
fn valid_id(s:&str)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))}
fn text(v:Option<&Value>,limit:usize)->String{v.and_then(Value::as_str).unwrap_or("").chars().filter(|c|!c.is_control()).take(limit).collect()}
fn token_str(s:&str)->bool{!s.is_empty()&&s.len()<=8192&&s.bytes().all(|b|b.is_ascii_graphic())}
impl TokenRecord{
    fn validate(&self)->Result<()>{
        if !valid_id(&self.client_id)||!token_str(&self.client_secret)||!token_str(&self.access_token)||self.refresh_token.as_ref().is_some_and(|v|!token_str(v))||!self.expires_at.is_finite(){bail!("invalid OAuth record")}
        Ok(())
    }
    fn refreshed(&self,v:&Value,now:i64)->Result<Self>{
        if let Some(scope)=v.get("scope"){
            if scope.as_str().map(|s|s.split_whitespace().collect::<Vec<_>>())!=Some(vec!["iot:view"]){bail!("unexpected OAuth scope")}
        }
        let access=v.get("access_token").and_then(Value::as_str).filter(|s|token_str(s)).ok_or_else(||anyhow::anyhow!("missing access token"))?;
        let expires=v.get("expires_in").and_then(Value::as_i64).filter(|n|(1..=366*86400).contains(n)).ok_or_else(||anyhow::anyhow!("invalid expiry"))?;
        let refresh=match v.get("refresh_token"){Some(v) if !v.is_null()=>Some(v.as_str().filter(|s|token_str(s)).ok_or_else(||anyhow::anyhow!("invalid refresh token"))?.into()),_=>self.refresh_token.clone()};
        Ok(Self{client_id:self.client_id.clone(),client_secret:self.client_secret.clone(),access_token:access.into(),refresh_token:refresh,expires_at:now as f64+expires as f64})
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
    let refresh=production&&std::env::var("TUYA_RUST_YANDEX_REFRESH").as_deref()==Ok("1");
    while !stop.load(Ordering::Acquire){
        *status.lock().map_err(|_|anyhow::anyhow!("sync status lock"))?=json!({"result":"syncing","interval":120,"error":null});
        let result=(||->Result<(usize,usize)>{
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
            let data=fetch(&client,&r)?;
            vault.write_json(&dir.join("yandex_inventory.enc"),&data)?;
            let tx=cache.writer().transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let n=crate::cloud_cache::capture_climate(&tx,&data,now()?)?;tx.commit()?;
            Ok((data["devices"].as_array().map_or(0,Vec::len),n))
        })();
        let at=now()?;
        let state=match result{
            Ok((n,s))=>{
                failures=0;if let Some(r)=pending.take(){let _=r.try_send(Ok((n,s)));}
                json!({"result":"ok","count":n,"new_climate_samples":s,"interval":120,"checked_at":at,"error":null})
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
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn manual_sync_respects_rate_and_backoff(){
        assert!(!manual_allowed(0,Duration::from_secs(29)));
        assert!(manual_allowed(0,Duration::from_secs(30)));
        assert!(!manual_allowed(1,Duration::from_secs(239)));
        assert!(manual_allowed(1,Duration::from_secs(240)));
    }
    #[test]fn refresh_scope_and_rotation(){
        let r=TokenRecord{client_id:"synthetic".into(),client_secret:"secret".into(),access_token:"old".into(),refresh_token:Some("old-refresh".into()),expires_at:0.};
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
