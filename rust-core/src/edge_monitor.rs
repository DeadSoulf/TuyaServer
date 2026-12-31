//! Bounded, read-only observation of Edge reports; one local SQLite transaction
//! stores the baseline and transition log together. No device commands or network I/O.
use super::{status_snapshot,valid_id,LIMIT};
use anyhow::{bail,Result};
use rusqlite::{Connection,OptionalExtension,TransactionBehavior};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::{collections::{BTreeMap,BTreeSet},path::{Path,PathBuf},sync::atomic::{AtomicBool,Ordering},time::{Duration,Instant}};
const HISTORY_LIMIT:usize=100;
const MAX_STATE:i64=65536;
const PERIOD:Duration=Duration::from_secs(30);
const TABLE:&str="CREATE TABLE IF NOT EXISTS edge_monitor_state(id INTEGER PRIMARY KEY CHECK(id=1), body TEXT NOT NULL)";
#[derive(Clone,Debug,Deserialize,Serialize,PartialEq,Eq)]
struct Row {node:String,site:String,seen:i64,status:String}
#[derive(Clone,Debug,Deserialize,Serialize,PartialEq,Eq)]
struct Event {node:String,site:String,checked_at:i64,loss:bool}
#[derive(Clone,Debug,Default,Deserialize,Serialize,PartialEq,Eq)]
struct History {checked_at:i64,rows:Vec<Row>,events:Vec<Event>}
fn valid_row(r:&Row)->bool{
    valid_id(&r.node)&&valid_id(&r.site)&&r.seen>=0&&matches!(r.status.as_str(),"pending"|"recent"|"stale"|"revoked"|"clock")
}
fn valid_history(h:&History)->bool{
    let ids:BTreeSet<_>=h.rows.iter().map(|r|&r.node).collect();
    h.checked_at>=0&&h.rows.len()<=LIMIT&&ids.len()==h.rows.len()&&h.rows.iter().all(valid_row)
    &&h.events.len()<=HISTORY_LIMIT&&h.events.iter().all(|e|valid_id(&e.node)&&valid_id(&e.site)&&e.checked_at>0)
}
fn load(c:&Connection)->Result<Option<History>>{
    let exists:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='edge_monitor_state')",[],|r|r.get(0))?;
    if !exists{return Ok(None)}
    let row:Option<(i64,Option<String>)>=c.query_row("SELECT length(body),CASE WHEN length(body)<=?1 THEN body END FROM edge_monitor_state WHERE id=1",[MAX_STATE],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    let (len,raw)=match row{
        Some((len,Some(raw)))=>(len,raw),
        Some(_)=>bail!("oversized Edge monitor state"),
        None=>return Ok(None),
    };
    if len<0||raw.len() as i64>MAX_STATE{bail!("oversized Edge monitor state")}
    let h:History=serde_json::from_str(&raw)?;
    if !valid_history(&h){bail!("invalid Edge monitor state")}
    Ok(Some(h))
}
fn observe(old:&History,snapshot:&Value)->Result<Option<History>> {
    // The prior baseline survives missing/busy/malformed/partial registries.
    if snapshot["state"]!="ok"||snapshot["skipped"]!=0||snapshot["truncated"]!=false{return Ok(None)}
    let now=snapshot["checked_at"].as_i64().filter(|n|*n>0).ok_or_else(||anyhow::anyhow!("invalid timestamp"))?;
    let raw=snapshot["nodes"].as_array().ok_or_else(||anyhow::anyhow!("invalid nodes"))?;
    if raw.len()>LIMIT{bail!("too many Edge nodes")}
    let rows:Vec<Row>=serde_json::from_value(Value::Array(raw.clone()))?;
    let mut h=History{checked_at:now,rows,events:old.events.clone()};
    if !valid_history(&h){bail!("invalid Edge snapshot")}
    let prior:BTreeMap<_,_>=old.rows.iter().map(|r|(r.node.as_str(),r)).collect();
    let changes:Vec<_>=h.rows.iter().filter_map(|r|{
        let p=prior.get(r.node.as_str())?;
        if now<old.checked_at||p.site!=r.site||r.seen<p.seen{return None}
        let loss=p.status=="recent"&&r.status=="stale";
        let recovery=p.status=="stale"&&r.status=="recent"&&r.seen>p.seen;
        (loss||recovery).then(||Event{node:r.node.clone(),site:r.site.clone(),checked_at:now,loss})
    }).collect();
    h.events=changes.into_iter().chain(h.events).take(HISTORY_LIMIT).collect();
    Ok(Some(h))
}
fn sample(c:&mut Connection,snapshot:&Value)->Result<()>{
    if snapshot["state"]!="ok"||snapshot["skipped"]!=0||snapshot["truncated"]!=false{return Ok(())}
    let tx=c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(TABLE)?;
    let old=load(&tx)?.unwrap_or_default();
    if let Some(next)=observe(&old,snapshot)? {
        let body=serde_json::to_string(&next)?;
        if body.len() as i64>MAX_STATE{bail!("oversized Edge monitor state")}
        tx.execute("INSERT INTO edge_monitor_state(id,body) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET body=excluded.body",[body])?;
    }
    tx.commit()?;
    Ok(())
}
pub(super) fn attach_history(c:&Connection,result:&mut Value){
    // This is only called after the existing administrator authorization.
    let (state,checked,events)=match load(c) {
        Ok(Some(h))=>{
            let now=jiff::Timestamp::now().as_second();
            let fresh=h.checked_at>0&&now>=h.checked_at&&now-h.checked_at<=90;
            (if fresh{"ok"}else{"stale"},h.checked_at,json!(h.events))
        },
        Ok(None)=>("waiting",0,json!([])),
        Err(_)=>("unavailable",0,json!([])),
    };
    result["history_state"]=json!(state);
    result["history_checked_at"]=json!(checked);
    result["history"]=events;
}
pub(in crate::http) fn run(path:&Path,stop:&AtomicBool)->Result<()>{
    let home=std::env::var_os("HOME").map(PathBuf::from).filter(|p|p.is_absolute()).ok_or_else(||anyhow::anyhow!("missing HOME"))?;
    let root=home.join(".local/share/tuyaserver-edge");
    let mut cache=crate::cache::Cache::open(path)?;
    cache.writer().pragma_update(None,"synchronous","FULL")?;
    let mut failed=false;
    while !stop.load(Ordering::Acquire){
        let start=Instant::now();
        if let Ok(snapshot)=status_snapshot(&root){
            let bad=sample(cache.writer(),&snapshot).is_err();
            if bad&&!failed{eprintln!("Edge history write unavailable")}
            failed=bad;
        }
        while start.elapsed()<PERIOD&&!stop.load(Ordering::Acquire){std::thread::sleep(Duration::from_secs(1))}
    }
    Ok(())
}
#[cfg(test)]
mod tests{
    use super::*;
    fn snap(status:&str,seen:i64,at:i64)->Value{json!({"state":"ok","skipped":0,"truncated":false,"checked_at":at,"nodes":[{"node":"n1","site":"s1","seen":seen,"status":status}]})}
    #[test]fn durable_loss_recovery_and_incomplete(){
        let path=std::env::temp_dir().join(format!("edge-monitor-test-{}-{}",std::process::id(),jiff::Timestamp::now().as_nanosecond()));
        let mut c=Connection::open(&path).unwrap();
        sample(&mut c,&snap("recent",100,110)).unwrap();
        let mut partial=snap("stale",100,281);partial["skipped"]=json!(1);
        sample(&mut c,&partial).unwrap();assert_eq!(load(&c).unwrap().unwrap().checked_at,110);
        sample(&mut c,&snap("stale",100,282)).unwrap();
        sample(&mut c,&snap("stale",100,312)).unwrap();
        let h=load(&c).unwrap().unwrap();assert_eq!(h.events.len(),1);assert!(h.events[0].loss);
        // Reopen the SQLite file between observations, simulating a Core restart.
        drop(c);let mut c=Connection::open(&path).unwrap();
        sample(&mut c,&snap("recent",313,314)).unwrap();
        let h=load(&c).unwrap().unwrap();assert_eq!(h.events.len(),2);assert!(!h.events[0].loss);
        sample(&mut c,&snap("stale",313,200)).unwrap();assert_eq!(load(&c).unwrap().unwrap().events.len(),2);
        sample(&mut c,&snap("pending",0,400)).unwrap();assert_eq!(load(&c).unwrap().unwrap().events.len(),2);
        drop(c);std::fs::remove_file(path).unwrap();
    }
    #[test]fn bounded_and_corrupt_state(){
        let mut c=Connection::open_in_memory().unwrap();
        for i in 0..120 {let seen=i*500+1;sample(&mut c,&snap("recent",seen,seen)).unwrap();sample(&mut c,&snap("stale",seen,seen+181)).unwrap();}
        let h=load(&c).unwrap().unwrap();assert_eq!(h.events.len(),HISTORY_LIMIT);
        let mut bad=snap("recent",100000,100001);bad["nodes"]=json!([bad["nodes"][0].clone(),bad["nodes"][0].clone()]);
        assert!(sample(&mut c,&bad).is_err());assert_eq!(load(&c).unwrap().unwrap(),h);
        c.execute("UPDATE edge_monitor_state SET body='broken'",[]).unwrap();
        assert!(sample(&mut c,&snap("recent",100000,100001)).is_err());
        let mut out=json!({});attach_history(&c,&mut out);assert_eq!(out["history_state"],"unavailable");
    }
}
