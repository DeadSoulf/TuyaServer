//! Additive registry in the existing SQLite database. No actuator commands.
//! Schema 22 remains readable by the previous Rust release for rollback.
use anyhow::{bail,Result};
use rusqlite::{Connection,params,TransactionBehavior};
use serde_json::{json,Value};
use std::{collections::BTreeMap,net::Ipv4Addr,path::Path,sync::atomic::{AtomicBool,Ordering},time::{Duration,Instant}};
use crate::{control::Network,esphome_native::{self as native,Snapshot},vault::Vault,cache::Cache,storage::Storage};

pub(crate) const MAX_NODES:usize=16;
pub(crate) static IO:std::sync::Mutex<()>=std::sync::Mutex::new(());
pub(crate) fn switch_allowed(id:&str,key:&str)->bool{
    std::env::var("TUYA_ESPHOME_SWITCHES").is_ok_and(|s|allowlisted(&s,id,key))
}
fn allowlisted(s:&str,id:&str,key:&str)->bool{
    id_valid(id)&&entity_valid(key)&&s.len()<=4096&&s.split(',').any(|x|x.trim()==format!("{id}/{key}"))
}
pub(crate) fn switch_target(c:&Connection,id:&str,key:&str,expected:bool,now:i64,since:i64)->Result<(String,u16,Vec<u8>)>{
    if !switch_allowed(id,key)||!exists(c)?{bail!("ESPHome switch not allowlisted")}
    let (address,port,token,raw,ts,checked,online):(String,u16,Vec<u8>,Option<String>,i64,i64,bool)=c.query_row(
        "SELECT n.address,n.port,n.key_token,e.value_json,e.ts,n.checked,n.online FROM esphome_nodes n JOIN esphome_entities e ON e.node=n.id WHERE n.id=?1 AND e.key=?2 AND e.kind='switch'",params![id,key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?)))?;
    if !online||ts<since||checked<since||!(now-FRESH..=now).contains(&ts)||!(now-FRESH..=now).contains(&checked)||raw.as_deref()!=Some(if expected{"true"}else{"false"}){bail!("ESPHome state is not fresh")}
    Ok((address,port,token))
}
const FRESH:i64=180;
const RETENTION:i64=30*86400;
pub(crate) fn exists(c:&Connection)->Result<bool>{
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='esphome_nodes')",[],|r|r.get(0))?)
}
fn init(c:&Connection)->Result<()>{
    c.execute_batch("CREATE TABLE IF NOT EXISTS esphome_nodes(
        id TEXT PRIMARY KEY, address TEXT NOT NULL, port INTEGER NOT NULL, key_token BLOB NOT NULL,
        name TEXT NOT NULL, firmware TEXT NOT NULL, online INTEGER NOT NULL DEFAULT 0, checked INTEGER NOT NULL DEFAULT 0,
        UNIQUE(address,port));
      CREATE TABLE IF NOT EXISTS esphome_entities(
        node TEXT NOT NULL, key TEXT NOT NULL, name TEXT NOT NULL, kind TEXT NOT NULL, unit TEXT NOT NULL, class TEXT NOT NULL,
        value_json TEXT, ts INTEGER NOT NULL, PRIMARY KEY(node,key));
      CREATE TABLE IF NOT EXISTS esphome_samples(
        node TEXT NOT NULL, key TEXT NOT NULL, unit TEXT NOT NULL, class TEXT NOT NULL, ts INTEGER NOT NULL, value REAL NOT NULL,
        PRIMARY KEY(node,key,unit,class,ts)); CREATE INDEX IF NOT EXISTS esphome_samples_ts ON esphome_samples(ts);")?;Ok(())
}
fn id_valid(s:&str)->bool{s.len()==12&&s.bytes().all(|b|b.is_ascii_hexdigit()&&!b.is_ascii_uppercase())&&s!="000000000000"}
pub(crate) fn source_valid(s:&str)->bool{s.strip_prefix("esphome:").is_some_and(id_valid)}
fn entity_valid(s:&str)->bool{s.split_once('-').is_some_and(|(a,b)|a.parse::<u32>().is_ok()&&b.parse::<u32>().is_ok()&&a.len()<=10&&b.len()<=10)}
pub(crate) fn allowed(ip:Ipv4Addr,nets:&[Network])->bool{ip.is_private()&&nets.iter().any(|n|n.contains(ip))}
fn now()->i64{jiff::Timestamp::now().as_second()}
pub(crate) fn register(c:&Connection,address:Ipv4Addr,port:u16,token:&[u8],v:&Snapshot,stamp:i64)->Result<()>{
    if !id_valid(&v.mac)||port==0||v.entities.len()>128{bail!("invalid ESPHome identity")}
    init(c)?;
    if c.query_row("SELECT count(*) FROM esphome_nodes",[],|r|r.get::<_,i64>(0))?>=MAX_NODES as i64{bail!("ESPHome registry full")}
    c.execute("INSERT INTO esphome_nodes(id,address,port,key_token,name,firmware) VALUES(?1,?2,?3,?4,?5,?6)",params![v.mac,address.to_string(),port,token,v.name,v.firmware])?;
    apply(c,&v.mac,v,stamp)
}
fn apply(c:&Connection,id:&str,v:&Snapshot,stamp:i64)->Result<()>{
    if id!=v.mac||v.entities.len()>128{bail!("ESPHome identity changed")}
    c.execute("UPDATE esphome_nodes SET name=?2,firmware=?3,online=1,checked=?4 WHERE id=?1",params![id,v.name,v.firmware,stamp])?;
    c.execute("DELETE FROM esphome_entities WHERE node=?1",[id])?;
    for e in &v.entities{
        if !entity_valid(&e.key){bail!("invalid ESPHome component")}
        let raw=if e.value.is_null(){None}else{Some(serde_json::to_string(&e.value)?)};
        c.execute("INSERT INTO esphome_entities VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",params![id,e.key,e.name,e.kind,e.unit,e.class,raw,stamp])?;
        // Retain actual numeric readings per minute, preserving their declared units.
        // Cumulative energy is a reading, never treated as interval consumption.
        if matches!(e.kind.as_str(),"sensor"|"number"){
            if let Some(n)=e.value.as_f64().filter(|n|n.is_finite()&&n.abs()<=1e15){
                c.execute("INSERT OR REPLACE INTO esphome_samples VALUES(?1,?2,?3,?4,?5,?6)",params![id,e.key,e.unit,e.class,stamp.div_euclid(60)*60,n])?;
            }
        }
    }Ok(())
}
pub(crate) fn sources(c:&Connection)->Result<Vec<String>>{
    if !exists(c)?{return Ok(vec![])}
    let mut q=c.prepare("SELECT id FROM esphome_nodes ORDER BY id LIMIT 16")?;
    let rows=q.query_map([],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().filter(|s|id_valid(s)).map(|s|format!("esphome:{s}")).collect())
}
pub(crate) fn listing(c:&Connection,stamp:i64)->Result<Vec<Value>>{
    if !exists(c)?{return Ok(vec![])}
    let mut q=c.prepare("SELECT id,address,port,name,firmware,online,checked FROM esphome_nodes ORDER BY name,id LIMIT 16")?;
    let mut out=vec![];
    for row in q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,u16>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,bool>(5)?,r.get::<_,i64>(6)?)))?{
        let(id,address,port,name,firmware,online,checked)=row?;
        let fresh=online&&(stamp-FRESH..=stamp).contains(&checked);
        let mut entities=vec![];let mut e=c.prepare("SELECT key,name,kind,unit,class,value_json,ts FROM esphome_entities WHERE node=?1 ORDER BY name,key LIMIT 128")?;
        for v in e.query_map([&id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,Option<String>>(5)?,r.get::<_,i64>(6)?)))?{
            let(k,name,kind,unit,class,raw,ts)=v?;
            let value=if fresh&&(stamp-FRESH..=stamp).contains(&ts){raw.and_then(|s|serde_json::from_str::<Value>(&s).ok()).unwrap_or(Value::Null)}else{Value::Null};
            entities.push(json!({"key":k,"name":name,"kind":kind,"unit":unit,"class":class,"value":value,"ts":ts}));
        }
        out.push(json!({"id":id,"source_key":format!("esphome:{id}"),"name":name,"address":address,"port":port,"firmware":firmware,"online":fresh,"checked":checked,"entities":entities,"read_only":true}));
    }Ok(out)
}
pub(crate) fn history(c:&Connection,id:&str,k:&str,hours:i64,stamp:i64)->Result<Value>{
    if !id_valid(id)||!entity_valid(k)||!matches!(hours,1|24|168|720)||!exists(c)?{bail!("invalid ESPHome history")}
    let (name,unit,class):(String,String,String)=c.query_row("SELECT name,unit,class FROM esphome_entities WHERE node=?1 AND key=?2 AND kind IN ('sensor','number')",params![id,k],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    let bucket=if hours<=24{60}else if hours<=168{600}else{1800};
    let mut q=c.prepare("SELECT ts/?5*?5,avg(value),min(value),max(value),count(*) FROM esphome_samples WHERE node=?1 AND key=?2 AND unit=?3 AND class=?4 AND ts BETWEEN ?6 AND ?7 GROUP BY ts/?5 ORDER BY 1 LIMIT 1500")?;
    let points=q.query_map(params![id,k,unit,class,bucket,stamp-hours*3600,stamp],|r|Ok(json!({"ts":r.get::<_,i64>(0)?,"value":r.get::<_,f64>(1)?,"min":r.get::<_,f64>(2)?,"max":r.get::<_,f64>(3)?,"samples":r.get::<_,i64>(4)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({"name":name,"unit":unit,"class":class,"points":points,"bucket_seconds":bucket,"kind":"readings"}))
}
pub(crate) fn alerts(c:&Connection,stamp:i64,live:bool,since:i64)->Result<Vec<Value>>{
    let mut out=vec![];
    for n in listing(c,stamp)?{
        for e in n["entities"].as_array().into_iter().flatten(){
            if !matches!(e["kind"].as_str(),Some("sensor"|"number"|"binary_sensor")){continue}
            let v=if e["kind"]=="binary_sensor"{e["value"].as_bool().map(|b|if b{1.}else{0.})}else{e["value"].as_f64()};
            let v=v.filter(|v|v.is_finite()&&v.abs()<=1e9&&live&&e["ts"].as_i64().is_some_and(|t|t>=since));
            use sha2::{Sha256,Digest};
            let signature=hex::encode(Sha256::digest(format!("{}|{}|{}",e["kind"],e["unit"],e["class"]).as_bytes()));
            let metric=format!("{}:{}",e["key"].as_str().unwrap_or_default(),&signature[..16]);
            out.push(json!({"source":n["source_key"],"name":n["name"],"metric":metric,"label":if e["kind"]=="binary_sensor"{json!(format!("{} (0/1)",e["name"].as_str().unwrap_or_default()))}else{e["name"].clone()},"unit":e["unit"],"value":v}));
        }
    }Ok(out)
}
pub(crate) fn remove(c:&Connection,id:&str)->Result<bool>{
    if !id_valid(id)||!exists(c)?{return Ok(false)}
    let src=format!("esphome:{id}");
    if c.query_row("SELECT EXISTS(SELECT 1 FROM alert_rules WHERE source=?1)",[&src],|r|r.get::<_,bool>(0))?{bail!("ESPHome node linked to alert")}
    // Refuse to sever existing dependencies; table names/columns are fixed.
    for (table,sql) in [("obsidian_site_plans","SELECT EXISTS(SELECT 1 FROM obsidian_site_plans WHERE instr(objects_json,?1)>0)"),
        ("compound_alert_rules","SELECT EXISTS(SELECT 1 FROM compound_alert_rules WHERE instr(definition,?1)>0)")]{
        if c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",[table],|r|r.get::<_,bool>(0))?&&c.query_row(sql,[&src],|r|r.get::<_,bool>(0))?{bail!("ESPHome node linked to plan or rule")}
    }
    c.execute("DELETE FROM esphome_samples WHERE node=?1",[id])?;
    c.execute("DELETE FROM esphome_entities WHERE node=?1",[id])?;
    Ok(c.execute("DELETE FROM esphome_nodes WHERE id=?1",[id])?==1)
}
type Target=(String,String,u16,Vec<u8>);
fn reconcile_retry(due:&mut BTreeMap<String,(Instant,u64)>,previous:&[Target],next:&[Target]){
    // A replacement address, port or encrypted credential should be tried
    // immediately rather than inheriting a disconnected endpoint's backoff.
    due.retain(|id,_|next.iter().any(|n|&n.0==id&&previous.iter().any(|old|old==n)));
}
fn targets(c:&Connection)->Result<Vec<Target>>{
    if !exists(c)?{return Ok(vec![])}
    let mut q=c.prepare("SELECT id,address,port,key_token FROM esphome_nodes ORDER BY id LIMIT 16")?;
    let rows=q.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;Ok(rows)
}
pub(crate) fn run(path:&Path,key:&Path,nets:&[Network],stop:&AtomicBool)->Result<()>{
    let db=Storage::open(path)?;let vault=Vault::open(key)?;
    let mut cache=Cache::open(path)?;let mut due:BTreeMap<String,(Instant,u64)>=BTreeMap::new();let mut prune=None;let mut previous=vec![];
    while !stop.load(Ordering::Acquire){
        let list=match targets(db.connection()){Ok(v)=>v,Err(_)=>{std::thread::sleep(Duration::from_secs(1));continue}};
        reconcile_retry(&mut due,&previous,&list);previous=list.clone();
        if list.is_empty(){std::thread::sleep(Duration::from_secs(2));continue}

        let instant=Instant::now();
        if let Some((id,address,port,encrypted))=list.iter().filter(|(id,_,_,_)|due.get(id).is_none_or(|(t,_)|*t<=instant)).min_by_key(|(id,_,_,_)|due.get(id).map(|(t,_)|*t)){
            let Ok(_io)=IO.try_lock()else{std::thread::sleep(Duration::from_millis(250));continue};
            let result=(||->Result<Snapshot>{let ip:Ipv4Addr=address.parse()?;if !allowed(ip,nets){bail!("ESPHome outside allowed networks")}let k=vault.esphome_key(encrypted)?;native::snapshot(ip,*port,&k)})();
            let stamp=now();
            let good=result.as_ref().is_ok_and(|s|s.mac==*id);
            // Revalidate registry identity after network I/O. Never hold the Tuya controller lock while polling.
            let saved=(||->Result<()>{
                let tx=cache.writer().transaction_with_behavior(TransactionBehavior::Immediate)?;
                let current:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM esphome_nodes WHERE id=?1 AND address=?2 AND port=?3 AND key_token=?4)",params![id,address,port,encrypted],|r|r.get(0))?;
                if current{
                    if let Ok(v)=&result{if good{apply(&tx,id,v,stamp)?;}else{tx.execute("UPDATE esphome_nodes SET online=0,checked=?2 WHERE id=?1",params![id,stamp])?;}}
                    else{tx.execute("UPDATE esphome_nodes SET online=0,checked=?2 WHERE id=?1",params![id,stamp])?;}
                }
                if prune.is_none_or(|t:Instant|t.elapsed()>=Duration::from_secs(3600)){tx.execute("DELETE FROM esphome_samples WHERE ts<?1",[stamp-RETENTION])?;tx.execute("DELETE FROM esphome_samples WHERE rowid IN (SELECT rowid FROM esphome_samples ORDER BY ts DESC LIMIT -1 OFFSET 500000)",[])?;prune=Some(Instant::now());}
                tx.commit()?;Ok(())
            })();
            let delay=if good&&saved.is_ok(){30}else{due.get(id).map_or(30,|(_,n)|n.saturating_mul(2)).clamp(30,300)};
            due.insert(id.clone(),(Instant::now()+Duration::from_secs(delay),delay));
        }else{std::thread::sleep(Duration::from_secs(1))}
    }Ok(())
}
#[cfg(test)]mod tests{
    use super::*;use crate::esphome_native::Entity;
    #[test]fn reconnect_backoff_resets_when_endpoint_is_replaced(){
        let old=vec![("node".into(),"192.0.2.1".into(),6053,vec![1]),("same".into(),"192.0.2.2".into(),6053,vec![2])];
        let mut due=BTreeMap::from([("node".into(),(Instant::now()+Duration::from_secs(300),300)),("same".into(),(Instant::now(),30))]);
        let mut next=old.clone();next[0].3=vec![3];reconcile_retry(&mut due,&old,&next);
        assert!(!due.contains_key("node"));assert!(due.contains_key("same"));
        reconcile_retry(&mut due,&next,&[]);assert!(due.is_empty());
    }
    #[test]fn switch_allowlist_requires_exact_node_and_entity(){
        let id="aabbccddee01";
        assert!(allowlisted("aabbccddee01/0-42, aabbccddee02/0-1",id,"0-42"));
        for list in ["","*","aabbccddee01/*","aabbccddee01/0-420","aabbccddee02/0-42"]{assert!(!allowlisted(list,id,"0-42"));}
        assert!(!allowlisted("bad/0-42","bad","0-42"));
    }
    #[test]fn additive_registry_history_freshness_and_redaction(){
        let mut c=Connection::open_in_memory().unwrap();c.execute_batch("CREATE TABLE alert_rules(source TEXT);").unwrap();
        assert!(listing(&c,1000).unwrap().is_empty());
        let v=Snapshot{name:"test".into(),mac:"aabbccddee01".into(),firmware:"test".into(),entities:vec![Entity{key:"0-1".into(),name:"Power".into(),kind:"sensor".into(),unit:"W".into(),class:"power".into(),value:json!(42.0)}]};
        let tx=c.transaction().unwrap();register(&tx,"192.168.1.10".parse().unwrap(),6053,b"opaque",&v,1000).unwrap();tx.commit().unwrap();
        assert_eq!(sources(&c).unwrap(),vec!["esphome:aabbccddee01"]);
        let r=listing(&c,1001).unwrap();assert_eq!(r[0]["entities"][0]["value"],42.0);assert!(!r[0].to_string().contains("opaque"));
        assert!(listing(&c,1300).unwrap()[0]["entities"][0]["value"].is_null());
        assert_eq!(history(&c,&v.mac,"0-1",1,1000).unwrap()["points"][0]["value"],42.0);
        assert_eq!(alerts(&c,1001,true,999).unwrap()[0]["value"],42.0);
        assert!(alerts(&c,1001,true,1001).unwrap()[0]["value"].is_null());
        c.execute("INSERT INTO esphome_entities VALUES('aabbccddee01','0-2','Contact','binary_sensor','','door','true',1000)",[]).unwrap();
        let a=alerts(&c,1001,true,999).unwrap();
        assert!(a.iter().any(|v|v["label"]=="Contact (0/1)"&&v["value"]==1.0));
        assert!(alerts(&c,1301,true,999).unwrap().iter().all(|v|v["value"].is_null()));
        c.execute("INSERT INTO alert_rules VALUES('esphome:aabbccddee01')",[]).unwrap();assert!(remove(&c,&v.mac).is_err());
        c.execute("DELETE FROM alert_rules",[]).unwrap();assert!(remove(&c,&v.mac).unwrap());assert!(listing(&c,1000).unwrap().is_empty());
    }
}
