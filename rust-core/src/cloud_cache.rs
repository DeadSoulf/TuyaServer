//! Read-only Yandex cache compatibility. No OAuth token exposure or remote writes.
use crate::{access::Policy,storage::Storage,vault::Vault};
use anyhow::{bail,Result};
use rusqlite::OptionalExtension;
use serde_json::{json,Value};
use std::path::Path;
pub fn inventory(db:&Storage,vault:&Vault,path:&Path,user:&str)->Result<Value>{
    let tx=db.connection().unchecked_transaction()?;
    let result=inventory_in(&tx,vault,path,user)?;
    tx.commit()?;Ok(result)
}
// Cache receipt freshness is distinct from the age of a provider's measurement.
pub(crate) fn cache_fresh(value:&Value,now:i64)->bool{
    value["checked_at"].as_str().and_then(|s|s.parse::<jiff::Timestamp>().ok()).is_some_and(|t|(0..=300).contains(&(now-t.as_second())))
}
pub(crate) fn state(row:&Value,fresh:bool)->Value{
    if !fresh{return Value::Null}
    match row["state"].as_str(){Some("online")=>json!(true),Some("offline")=>json!(false),_=>Value::Null}
}
pub(crate) fn inventory_in(tx:&rusqlite::Connection,vault:&Vault,path:&Path,user:&str)->Result<Value>{
    let value=vault.read_json(path)?;
    let rows=value.get("devices").and_then(Value::as_array).ok_or_else(||anyhow::anyhow!("invalid cloud cache"))?;
    if rows.len()>10000{bail!("too many cloud devices")}
    let policy=Policy::load(&tx,user)?;
    let now:i64=tx.query_row("SELECT unixepoch()",[],|r|r.get(0))?;let fresh=cache_fresh(&value,now);
    let mut devices=Vec::new();let mut seen=std::collections::BTreeSet::new();
    for row in rows{
        let Some(id)=row.get("id").and_then(Value::as_str).filter(|s|!s.is_empty()&&s.len()<=128)else{continue};
        if !seen.insert(id){continue}
        let source=format!("yandex:{id}");
        let selected:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM yandex_visible WHERE cloud_id=?1)",[id],|r|r.get(0))?;
        if !selected||!policy.can_view(&source){continue}
        let label:Option<(String,String)>=tx.query_row("SELECT alias,location FROM device_labels WHERE source=?1",[&source],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        let (alias,location)=label.unwrap_or_default();
        let bounded=|key:&str|row.get(key).and_then(Value::as_str).unwrap_or("").chars().take(128).collect::<String>();
        let name=if alias.is_empty(){bounded("name")}else{alias.clone()};
        let label_room=location.clone();let location=if location.is_empty(){bounded("room")}else{location.clone()};
        let mut metrics=Vec::new();
        if let Some(values)=row.get("values").and_then(Value::as_array){
            for v in values.iter().take(256){
                let Some(k)=v.get("instance").and_then(Value::as_str)else{continue};
                if !matches!(k,"temperature"|"humidity"|"battery_level"|"power"|"voltage"|"amperage"|"brightness"){continue}
                let Some(n)=v.get("value").filter(|n|n.as_f64().is_some_and(f64::is_finite))else{continue};
                let (label,unit)=match k{"temperature"=>("Температура","°C"),"humidity"=>("Влажность","%"),"battery_level"=>("Батарея","%"),"power"=>("Мощность","Вт"),"voltage"=>("Напряжение","В"),"amperage"=>("Ток","А"),"brightness"=>("Яркость","%"),_=>continue};
                let stamp=v["last_updated"].as_f64().filter(|t|t.is_finite()&&*t>0.&&*t<=now as f64);
                metrics.push(json!({"id":k,"label":label,"unit":unit,"value":n,"source_ts":stamp,"age_seconds":stamp.map(|t|now as f64-t)}));
            }
        }
        let kind=if metrics.iter().any(|m|matches!(m["id"].as_str(),Some("temperature"|"humidity"))){"climate".into()}else{bounded("type")};
        let relay=row["functions"].as_array().into_iter().flatten().find(|f|f["kind"]=="capabilities"&&f["type"]=="devices.capabilities.on_off"&&f["state"]["instance"]=="on").and_then(|f|f["state"]["value"].as_bool());
        devices.push(json!({"id":source,"name":name,"local_alias":alias,"local_location":label_room,"original_name":bounded("name"),"original_room":bounded("room"),"location":location,"kind":kind,"transport":"yandex","online":state(row,fresh),"fresh":fresh,"updated_at":value["checked_at"],"metrics":metrics,"relay":if fresh{relay}else{None},"actions":{"switch":false}}));
    }
    Ok(json!({"devices":devices,"cloud_available":true,"cache_fresh":fresh,"checked_at":value.get("checked_at").and_then(Value::as_str).filter(|s|s.len()<=64),"migration_preview":true}))
}
pub fn check(db:&Storage,vault:&Vault,path:&Path)->Result<Value>{
    let data=inventory(db,vault,path,"admin")?;
    Ok(json!({"status":"ok","selected_cached_devices":data["devices"].as_array().map_or(0,Vec::len),"cache_only":true}))
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn selected_cloud_cache_projection(){
        use std::{fs,os::unix::fs::PermissionsExt};
        let dir=std::env::temp_dir().join(format!("tuya-cloud-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();
        let path=dir.join("db.sqlite");let conn=rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA user_version=22; CREATE TABLE admin(id INTEGER PRIMARY KEY,password TEXT); INSERT INTO admin VALUES(1,'test'); CREATE TABLE users(username TEXT PRIMARY KEY,role TEXT,enabled INTEGER); INSERT INTO users VALUES('guest','viewer',1); CREATE TABLE family_access(username TEXT,source TEXT,level TEXT); INSERT INTO family_access VALUES('guest','yandex:yes','view'),('guest','yandex:no','view'); CREATE TABLE yandex_visible(cloud_id TEXT); INSERT INTO yandex_visible VALUES('yes'); CREATE TABLE device_labels(source TEXT,alias TEXT,location TEXT); INSERT INTO device_labels VALUES('yandex:yes','Alias','Room');").unwrap();
        let key="AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";let k=dir.join("master.key");fs::write(&k,key).unwrap();fs::set_permissions(&k,fs::Permissions::from_mode(0o600)).unwrap();
        let cache=dir.join("yandex_inventory.enc");let data=json!({"checked_at":"2026-01-01T00:00:00Z","devices":[{"id":"yes","name":"Original","type":"sensor","values":[{"instance":"temperature","value":20,"unit":"C"},{"instance":"password","value":123}],"secret":"never expose"},{"id":"no","name":"Hidden"}]});
        fs::write(&cache,fernet::Fernet::new(key).unwrap().encrypt(&serde_json::to_vec(&data).unwrap())).unwrap();fs::set_permissions(&cache,fs::Permissions::from_mode(0o600)).unwrap();
        let db=Storage::open(&path).unwrap();let vault=Vault::open(&k).unwrap();let got=inventory(&db,&vault,&cache,"guest").unwrap();
        assert_eq!(got["devices"].as_array().unwrap().len(),1);assert_eq!(got["devices"][0]["name"],"Alias");assert_eq!(got["devices"][0]["metrics"].as_array().unwrap().len(),1);assert_eq!(got["devices"][0]["fresh"],false);
        assert!(!got.to_string().contains("never expose"));assert!(!got.to_string().contains("Hidden"));
        let mut updated=data.clone();updated["devices"][0]["name"]=json!("Changed");updated["devices"][0]["room"]=json!("Cloud");
        fs::write(&cache,fernet::Fernet::new(key).unwrap().encrypt(&serde_json::to_vec(&updated).unwrap())).unwrap();
        let refreshed=inventory(&db,&vault,&cache,"guest").unwrap();
        assert_eq!(refreshed["devices"][0]["name"],"Alias");
        assert_eq!(refreshed["devices"][0]["location"],"Room");
        assert_eq!(refreshed["devices"][0]["original_room"],"Cloud");
        drop(db);drop(conn);fs::remove_dir_all(dir).unwrap();
    }
}
/// Exact float property/unit and original provider timestamp; never fabricate a timestamp.
fn climate_value(v:&Value,metric:&str)->Option<(f64,Option<i64>)>{
    let (unit,lo,hi)=match metric{"temperature"=>("unit.temperature.celsius",-100.,150.),"humidity"=>("unit.percent",0.,100.),_=>return None};
    if v["type"]!="devices.properties.float"||v["instance"]!=metric||v["unit"]!=unit{return None}
    let x=v["value"].as_f64().filter(|x|x.is_finite()&&*x>=lo&&*x<=hi)?;
    let stamp=v["last_updated"].as_f64().filter(|t|t.is_finite()&&*t>=1.&&*t<i64::MAX as f64).map(|t|t as i64);
    Some((x,stamp))
}
pub(crate) fn capture_climate(c:&rusqlite::Connection,data:&Value,now:i64)->Result<usize>{
    let mut count=0;
    for d in data["devices"].as_array().into_iter().flatten(){
        let Some(id)=d["id"].as_str().filter(|s|!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-')))else{continue};
        let selected:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM yandex_visible WHERE cloud_id=?1)",[id],|r|r.get(0))?;
        if !selected{continue}
        let source=format!("yandex:{id}");
        for v in d["values"].as_array().into_iter().flatten(){
            for metric in ["temperature","humidity"]{
                if let Some((x,Some(ts)))=climate_value(v,metric){
                    if ts>=now.saturating_sub(400*86400)&&ts<=now{
                        count+=c.execute("INSERT OR IGNORE INTO climate_samples(source_id,metric,ts,value) VALUES(?1,?2,?3,?4)",rusqlite::params![source,metric,ts,x])?;
                    }
                }
            }
        }
    }
    Ok(count)
}
pub(crate) fn climate_catalog(c:&rusqlite::Connection,vault:&Vault,path:&Path,user:&str)->Result<Vec<Value>>{
    let data=vault.read_json(path)?;
    let p=Policy::load(c,user)?;
    let now:i64=c.query_row("SELECT unixepoch()",[],|r|r.get(0))?;
    let mut out=vec![];
    for d in data["devices"].as_array().ok_or_else(||anyhow::anyhow!("invalid cloud cache"))?{
        let Some(id)=d["id"].as_str().filter(|s|!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-')))else{continue};
        let source=format!("yandex:{id}");
        if !p.can_view(&source)||!c.query_row("SELECT EXISTS(SELECT 1 FROM yandex_visible WHERE cloud_id=?1)",[id],|r|r.get::<_,bool>(0))?{continue}
        let mut metrics=vec![];let mut recognized=false;
        for (metric,label,unit) in [("temperature","Температура","°C"),("humidity","Влажность","%")]{
            let sample=d["values"].as_array().into_iter().flatten().find_map(|v|climate_value(v,metric));
            recognized|=sample.is_some();
            let has_data:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM climate_samples WHERE source_id=?1 AND metric=?2)",rusqlite::params![source,metric],|r|r.get(0))?;
            let ts=sample.and_then(|(_,t)|t).filter(|t|*t<=now);
            if sample.is_some()||has_data{metrics.push(json!({"id":metric,"label":label,"unit":unit,"has_data":has_data,"current":sample.map(|(x,_)|x),"source_ts":ts,"age_seconds":ts.map(|t|now-t)}))}
        }
        if !recognized&&d["type"]!="devices.types.sensor.climate"{continue}
        let alias:Option<String>=c.query_row("SELECT NULLIF(alias,'') FROM device_labels WHERE source=?1",[&source],|r|r.get(0)).optional()?.flatten();
        let name=alias.unwrap_or_else(||d["name"].as_str().unwrap_or("Датчик").to_owned());
        out.push(json!({"id":source,"name":name,"source":"Яндекс","metrics":metrics}));
    }
    Ok(out)
}
#[cfg(test)]mod capture_tests{
    use super::*;
    #[test]fn original_stamp_selection_and_dedup(){
        let c=rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE yandex_visible(cloud_id TEXT PRIMARY KEY); INSERT INTO yandex_visible VALUES('yes'); CREATE TABLE climate_samples(source_id TEXT,metric TEXT,ts INTEGER,value REAL,PRIMARY KEY(source_id,metric,ts));").unwrap();
        let v=json!({"type":"devices.properties.float","instance":"temperature","unit":"unit.temperature.celsius","value":22,"last_updated":100});
        let mut future=v.clone();future["last_updated"]=json!(201);
        let mut wrong=v.clone();wrong["unit"]=json!("F");
        let data=json!({"devices":[{"id":"yes","values":[v.clone(),future,wrong]},{"id":"hidden","values":[v]}]});
        assert_eq!(capture_climate(&c,&data,200).unwrap(),1);assert_eq!(capture_climate(&c,&data,200).unwrap(),0);
        assert_eq!(c.query_row("SELECT ts FROM climate_samples",[],|r|r.get::<_,i64>(0)).unwrap(),100);
    }
}
