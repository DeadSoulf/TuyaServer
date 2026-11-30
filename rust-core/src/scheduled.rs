//! Daily relay schedules. The default is a server-side simulation, never I/O.
use anyhow::{bail,Result};
use rusqlite::{Connection,OptionalExtension,params};
use serde::Deserialize;
use serde_json::{json,Value};
use std::{collections::BTreeSet,path::Path,sync::atomic::{AtomicBool,Ordering},time::Duration};
use crate::{storage::Storage,control_pilot::Pilot,controller_lock::Controller,control::{Command,Failure}};
#[derive(Clone,Debug,Deserialize,serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rule{pub id:Option<i64>,pub revision:Option<i64>,pub name:String,pub time:String,pub target:String,pub value:bool,pub enabled:bool,pub physical:bool}
fn exists(c:&Connection)->Result<bool>{
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='obsidian_schedules')",[],|r|r.get(0))?)
}
fn schema(c:&Connection)->Result<()>{
    c.execute_batch("CREATE TABLE IF NOT EXISTS obsidian_schedules(id INTEGER PRIMARY KEY AUTOINCREMENT,definition TEXT NOT NULL,enabled INTEGER NOT NULL,physical INTEGER NOT NULL,revision INTEGER NOT NULL,last_day TEXT,last_ts INTEGER); CREATE TABLE IF NOT EXISTS obsidian_schedule_runs(id INTEGER PRIMARY KEY AUTOINCREMENT,rule_id INTEGER NOT NULL,day TEXT NOT NULL,ts INTEGER NOT NULL,name TEXT NOT NULL,status TEXT NOT NULL,physical INTEGER NOT NULL,UNIQUE(rule_id,day));")?;Ok(())
}
fn time_valid(t:&str)->bool{
    let b=t.as_bytes();b.len()==5&&b[2]==b':'&&[b[0],b[1],b[3],b[4]].iter().all(u8::is_ascii_digit)&&t[..2].parse::<u8>().is_ok_and(|v|v<24)&&t[3..].parse::<u8>().is_ok_and(|v|v<60)
}
fn valid_source(s:&str)->bool{
    let Some((g,n))=s.strip_prefix("zigbee:").and_then(|s|s.split_once('/'))else{return false};
    !g.is_empty()&&g.len()<=128&&g.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))&&
    !n.is_empty()&&n.len()<=128&&n.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'|b':'))
}
pub(crate) fn allowed()->BTreeSet<String>{
    if std::env::var("TUYA_SCHEDULE_CONTROL").as_deref()!=Ok("1"){return BTreeSet::new()}
    std::env::var("TUYA_SCHEDULE_RELAY_ALLOWLIST").unwrap_or_default().split(',').map(str::trim).filter(|s|s.starts_with("zigbee:")&&valid_source(s)).map(str::to_owned).collect()
}
pub(crate) fn catalog(c:&Connection)->Result<Vec<Value>>{
    let cat=crate::automation::scenario_catalog(c)?;
    Ok(cat["targets"].as_array().into_iter().flatten().filter_map(|v|Some(json!({"source":format!("zigbee:{}",v["id"].as_str()?),"name":v["name"]}))).collect())
}
pub(crate) fn listing(c:&Connection)->Result<Value>{
    if !exists(c)?{return Ok(json!({"rules":[],"runs":[]}))}
    let mut rules=vec![];let mut q=c.prepare("SELECT id,definition,enabled,physical,revision,last_day,last_ts FROM obsidian_schedules ORDER BY id")?;
    for r in q.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,bool>(2)?,r.get::<_,bool>(3)?,r.get::<_,i64>(4)?,r.get::<_,Option<String>>(5)?,r.get::<_,Option<i64>>(6)?)))?{
        let(id,raw,enabled,physical,revision,day,ts)=r?;let mut v:Value=serde_json::from_str(&raw)?;
        v["id"]=json!(id);v["enabled"]=json!(enabled);v["physical"]=json!(physical);v["revision"]=json!(revision);v["last_day"]=json!(day);v["last_ts"]=json!(ts);rules.push(v);
    }
    let mut runs=vec![];let mut q=c.prepare("SELECT rule_id,ts,name,status,physical FROM obsidian_schedule_runs ORDER BY id DESC LIMIT 100")?;
    for r in q.query_map([],|r|Ok(json!({"rule_id":r.get::<_,i64>(0)?,"ts":r.get::<_,i64>(1)?,"name":r.get::<_,String>(2)?,"status":r.get::<_,String>(3)?,"physical":r.get::<_,bool>(4)?})))?{runs.push(r?)}
    Ok(json!({"rules":rules,"runs":runs}))
}
pub(crate) fn save(c:&Connection,r:Rule,physical_allowed:bool)->Result<Value>{
    if r.name.trim().is_empty()||r.name.chars().count()>100||r.name.chars().any(char::is_control)||!time_valid(&r.time)||
       !catalog(c)?.iter().any(|v|v["source"]==r.target)||r.physical&&!physical_allowed{bail!("invalid schedule")}
    schema(c)?;
    if r.physical{
        for other in listing(c)?["rules"].as_array().into_iter().flatten(){
            if other["physical"]==true&&other["target"]==r.target&&other["time"]==r.time&&other["id"].as_i64()!=r.id{bail!("duplicate physical schedule")}
        }
    }
    let raw=serde_json::to_string(&r)?;
    let id=if let Some(id)=r.id{
        if c.execute("UPDATE obsidian_schedules SET definition=?2,enabled=?3,physical=?4,revision=revision+1 WHERE id=?1 AND revision=?5",params![id,raw,r.enabled,r.physical,r.revision])?!=1{bail!("unknown schedule")}id
    }else{
        if r.revision.is_some(){bail!("unexpected revision")}
        if c.query_row("SELECT count(*) FROM obsidian_schedules",[],|x|x.get::<_,i64>(0))?>=50{bail!("schedule limit")}
        c.execute("INSERT INTO obsidian_schedules(definition,enabled,physical,revision) VALUES(?1,?2,?3,1)",params![raw,r.enabled,r.physical])?;c.last_insert_rowid()
    };
    let now=jiff::Timestamp::now().as_second();let (day,time)=date_time(c,now)?;
    if time==r.time{
        c.execute("UPDATE obsidian_schedules SET last_day=?2,last_ts=?3 WHERE id=?1 AND (last_day IS NULL OR last_day<?2)",params![id,day,now])?;
    }
    Ok(json!({"id":id,"ok":true}))
}
pub(crate) fn remove(c:&Connection,id:i64)->Result<Value>{
    if !exists(c)?||c.execute("DELETE FROM obsidian_schedules WHERE id=?1",[id])?!=1{bail!("unknown schedule")}Ok(json!({"ok":true}))
}
fn date_time(c:&Connection,now:i64)->Result<(String,String)>{
    let z=jiff::Timestamp::from_second(now)?.to_zoned_datetime(jiff::tz::TimeZone::get(&crate::automation::timezone(c)?)?);
    Ok((z.date().to_string(),format!("{:02}:{:02}",z.hour(),z.minute())))
}
struct Claim{id:i64,rev:i64,run:i64,rule:Rule,day:String}
/// Claim is durable before sending any packet. No catch-up, no automatic retry.
/// A persistent last_ts prevents duplicate execution on clock rollback/timezone change.
fn claim(c:&Connection,now:i64,start:i64,physical:bool)->Result<Option<Claim>>{
    if now.div_euclid(60)<=start.div_euclid(60)||!exists(c)?{return Ok(None)}
    let(day,time)=date_time(c,now)?;
    let mut q=c.prepare("SELECT id,definition,revision,last_day,last_ts FROM obsidian_schedules WHERE enabled=1 AND physical=?1 ORDER BY id")?;
    let rows=q.query_map([physical],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,Option<String>>(3)?,r.get::<_,Option<i64>>(4)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;drop(q);
    for(id,raw,rev,last_day,last_ts) in rows{
        let rule:Rule=serde_json::from_str(&raw)?;
        if rule.time!=time||last_day.as_deref().is_some_and(|d|d>=day.as_str())||last_ts.is_some_and(|t|now.saturating_sub(t)<20*3600){continue}
        let n=c.execute("INSERT OR IGNORE INTO obsidian_schedule_runs(rule_id,day,ts,name,status,physical) VALUES(?1,?2,?3,?4,'reserved',?5)",params![id,day,now,rule.name,physical])?;
        if n!=1{continue}
        let run=c.last_insert_rowid();
        c.execute("UPDATE obsidian_schedules SET last_day=?2,last_ts=?3 WHERE id=?1",params![id,day,now])?;
        c.execute("DELETE FROM obsidian_schedule_runs WHERE id<(SELECT max(id)-1999 FROM obsidian_schedule_runs)",[])?;
        return Ok(Some(Claim{id,rev,run,rule,day}))
    }
    Ok(None)
}
pub(crate) fn simulate_due(c:&Connection,now:i64,start:i64)->Result<usize>{
    let mut n=0;
    for _ in 0..50{
        let Some(x)=claim(c,now,start,false)? else{break};
        c.execute("UPDATE obsidian_schedule_runs SET status='simulated' WHERE id=?1",[x.run])?;n+=1;
    }
    Ok(n)
}
fn valid(c:&Connection,x:&Claim,now:i64)->Result<bool>{
    let (day,time)=date_time(c,now)?;
    if day!=x.day||time!=x.rule.time||!allowed().contains(&x.rule.target){return Ok(false)}
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM obsidian_schedules WHERE id=?1 AND revision=?2 AND enabled=1 AND physical=1)",params![x.id,x.rev],|r|r.get(0))?)
}
fn fresh(c:&Connection,source:&str,now:i64,start:i64)->Result<Option<bool>>{
    let Some((g,n))=source.strip_prefix("zigbee:").and_then(|s|s.split_once('/'))else{return Ok(None)};
    let raw:Option<String>=c.query_row("SELECT n.dps FROM zigbee_nodes n JOIN zigbee_gateways g ON g.gateway_id=n.gateway_id WHERE n.gateway_id=?1 AND n.cid=?2 AND n.category='kg' AND n.product='LnAjU2Xj3hTvIHQ1' AND n.online=1 AND n.read_result='ok' AND unixepoch(n.read_at) BETWEEN max(?3,?4-15) AND ?4 AND g.result='ok' AND unixepoch(g.checked_at) BETWEEN max(?3,?4-180) AND ?4",params![g,n,start,now],|r|r.get(0)).optional()?;
    Ok(raw.and_then(|v|serde_json::from_str::<Value>(&v).ok()).and_then(|v|v["1"].as_bool()))
}
/// Only constructed in production with explicit separate allowlist; owner is the
/// built-in administrator. No browser token is stored; each action reauthorizes.
pub(crate) fn run(path:&Path,pilot:&Pilot,serial:&Controller,stop:&AtomicBool,start:i64)->Result<()>{
    let db=Storage::open(path)?;
    let mut cache=crate::cache::Cache::open(path)?;
    // An interrupted physical attempt must be investigated before rearming.
    let mut reconciled=false;
    while !stop.load(Ordering::Acquire){
        let now=jiff::Timestamp::now().as_second();
        let x=if let Ok(guard)=serial.try_lock(){
            let tx=cache.writer().transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            if !reconciled{
                if exists(&tx)?{
                    tx.execute("UPDATE obsidian_schedules SET enabled=0,revision=revision+1 WHERE physical=1 AND id IN (SELECT rule_id FROM obsidian_schedule_runs WHERE physical=1 AND status='reserved')",[])?;
                    tx.execute("UPDATE obsidian_schedule_runs SET status='interrupted' WHERE physical=1 AND status='reserved'",[])?;
                }
                reconciled=true;
            }
            let x=claim(&tx,now,start,true)?;tx.commit()?;drop(guard);x
        }else{None};
        if let Some(x)=x{
            let cmd=Command{source:x.rule.target.clone(),expected:!x.rule.value,value:x.rule.value};
            let check=||{let t=jiff::Timestamp::now().as_second();Ok(!stop.load(Ordering::Acquire)&&valid(db.connection(),&x,t)?&&fresh(db.connection(),&cmd.source,t,start)?==Some(cmd.expected))};
            let status=if !check().unwrap_or(false){"denied"}
            else if fresh(db.connection(),&cmd.source,now,start).ok().flatten()!=Some(cmd.expected){"stale_or_already_set"}
            else{match pilot.switch(&db,path,"admin",&cmd,Some("1"),check){
                Ok(Ok(v)) if v==cmd.value=>"confirmed",
                Ok(Err(Failure::Busy))=>"busy",Ok(Err(Failure::Changed))=>"changed",
                Ok(Err(Failure::Denied|Failure::Invalid))=>"denied",
                Ok(Err(Failure::Blocked))=>"blocked",_=>"unconfirmed",
            }};
            // If we cannot journal the outcome, stop the worker. A reserved row
            // is not retried after restart and is shown as uncertain.
            let tx=cache.writer().transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            tx.execute("UPDATE obsidian_schedule_runs SET status=?2 WHERE id=?1",params![x.run,status])?;
            if matches!(status,"unconfirmed"|"blocked"|"denied"){
                tx.execute("UPDATE obsidian_schedules SET enabled=0,revision=revision+1 WHERE id=?1 AND revision=?2",params![x.id,x.rev])?;
            }
            tx.commit()?;
        }
        std::thread::sleep(Duration::from_millis(1000));
    }
    Ok(())
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn daily_claim_dedupes_restart_and_clock_rollback(){
        let c=Connection::open_in_memory().unwrap();schema(&c).unwrap();c.execute_batch("CREATE TABLE system_timezone(id INTEGER PRIMARY KEY,name TEXT); INSERT INTO system_timezone VALUES(1,'UTC');").unwrap();
        let r=Rule{id:None,revision:None,name:"test".into(),time:"00:01".into(),target:"zigbee:hub/relay".into(),value:true,enabled:true,physical:false};
        c.execute("INSERT INTO obsidian_schedules(definition,enabled,physical,revision) VALUES(?1,1,0,1)",[serde_json::to_string(&r).unwrap()]).unwrap();
        assert_eq!(simulate_due(&c,61,60).unwrap(),0);
        assert_eq!(simulate_due(&c,61,0).unwrap(),1);assert_eq!(simulate_due(&c,62,0).unwrap(),0);
        assert_eq!(simulate_due(&c,121,0).unwrap(),0);
        assert_eq!(simulate_due(&c,86461,0).unwrap(),1);
        assert_eq!(simulate_due(&c,61,0).unwrap(),0);
        assert_eq!(listing(&c).unwrap()["runs"].as_array().unwrap().len(),2);
        assert!(!time_valid("24:00"));assert!(!time_valid("1:00"));assert!(time_valid("23:59"));
    }
}
