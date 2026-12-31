//! Durable, bounded simulation work queue. Never calls a hardware control path.
//! Caller holds a SQLite immediate transaction. Completion and simulation log
//! commit together, so an interrupted transaction can be retried without a
//! second committed simulation. Physical delivery would require a separate
//! fail-closed command ledger (an unknown ACK is not safe to retry).
use anyhow::{bail,Result};
use rusqlite::{Connection,OptionalExtension,params};
use serde::Deserialize;
use serde_json::{json,Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request{pub request_id:String,pub scenario_id:i64,pub button:u64,pub event:String}
const MAX_PENDING:i64=100;
const MAX_LEDGER:i64=10_000;
const MAX_BATCH:i64=4;
const MAX_AGE_SECONDS:i64=300;

fn exists(c:&Connection)->Result<bool>{
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='event_work_queue' AND type='table')",[],|r|r.get(0))?)
}
/// Direct simulation and queued simulation have distinct response contracts,
/// but a client request id must never create work in both paths.
pub(crate) fn has_request(c:&Connection,key:&str)->Result<bool>{
    if !exists(c)?{return Ok(false)}
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM event_work_queue WHERE request_id=?1)",[key],|r|r.get(0))?)
}
fn ensure(c:&Connection)->Result<()>{
    c.execute_batch("CREATE TABLE IF NOT EXISTS event_work_queue(
      id INTEGER PRIMARY KEY AUTOINCREMENT, request_id TEXT NOT NULL UNIQUE,
      scenario_id INTEGER NOT NULL, button INTEGER NOT NULL, event TEXT NOT NULL,
      snapshot TEXT NOT NULL, created INTEGER NOT NULL, state TEXT NOT NULL CHECK(state IN ('pending','done','rejected')),
      finished INTEGER, result_json TEXT NOT NULL DEFAULT '{}');
      CREATE INDEX IF NOT EXISTS event_work_pending ON event_work_queue(state,id);")?;Ok(())
}
fn snapshot(c:&Connection,id:i64)->Result<Option<String>>{
    Ok(c.query_row("SELECT name,trigger_json,actions_json FROM scenario_drafts WHERE id=?1",[id],|r|Ok(json!([r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?]).to_string())).optional()?)
}
pub(crate) fn enqueue(c:&Connection,r:Request,now:i64)->Result<Value>{
    if r.scenario_id<=0||!(1..=3).contains(&r.button)||!matches!(r.event.as_str(),"click"|"double_click"|"long_press")||
       r.request_id.len()!=36||!r.request_id.bytes().enumerate().all(|(i,b)|if matches!(i,8|13|18|23){b==b'-'}else{b.is_ascii_hexdigit()&&!b.is_ascii_uppercase()}){
        bail!("invalid queue request")
    }
    ensure(c)?;
    if let Some((id,scenario,button,event,state))=c.query_row("SELECT id,scenario_id,button,event,state FROM event_work_queue WHERE request_id=?1",[&r.request_id],|row|Ok((row.get::<_,i64>(0)?,row.get::<_,i64>(1)?,row.get::<_,i64>(2)?,row.get::<_,String>(3)?,row.get::<_,String>(4)?))).optional()?{
        if (scenario,button,event.as_str())!=(r.scenario_id,r.button as i64,r.event.as_str()){bail!("queue request conflict")}
        return Ok(json!({"id":id,"state":state,"reused":true,"commands_sent":0}))
    }
    if crate::automation::has_simulation_request(c,&r.request_id)?{
        bail!("request id already used by direct simulation")
    }
    // Do not silently recycle idempotency keys. Capacity failure is explicit.
    if c.query_row("SELECT count(*) FROM event_work_queue",[],|row|row.get::<_,i64>(0))?>=MAX_LEDGER{bail!("queue ledger full")}
    if c.query_row("SELECT count(*) FROM event_work_queue WHERE state='pending'",[],|row|row.get::<_,i64>(0))?>=MAX_PENDING{bail!("pending queue full")}
    let snap=snapshot(c,r.scenario_id)?.ok_or_else(||anyhow::anyhow!("scenario missing"))?;
    // RAISE(IGNORE) leaves last_insert_rowid() pointing to unrelated work.
    if c.execute("INSERT INTO event_work_queue(request_id,scenario_id,button,event,snapshot,created,state) VALUES(?1,?2,?3,?4,?5,?6,'pending')",params![&r.request_id,r.scenario_id,r.button as i64,&r.event,&snap,now])?!=1{
        bail!("queue insertion was not recorded")
    }
    // An AFTER INSERT trigger may rewrite or erase the row even if one
    // affected row was reported. The caller rolls back on a mismatch.
    let id=c.last_insert_rowid();
    let recorded:bool=c.query_row(
        "SELECT EXISTS(SELECT 1 FROM event_work_queue WHERE id=?1 AND request_id=?2 AND scenario_id=?3 AND button=?4 AND event=?5 AND snapshot=?6 AND created=?7 AND state='pending' AND finished IS NULL AND result_json='{}')",
        params![id,&r.request_id,r.scenario_id,r.button as i64,&r.event,&snap,now],|row|row.get(0))?;
    if !recorded{bail!("queue insertion did not persist")}
    Ok(json!({"id":id,"state":"pending","reused":false,"commands_sent":0}))
}
pub(crate) fn drain(c:&mut Connection,now:i64)->Result<usize>{
    if !exists(c)?{return Ok(0)}
    let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let pending={
        let mut q=tx.prepare("SELECT id,scenario_id,button,event,snapshot,created,request_id FROM event_work_queue WHERE state='pending' ORDER BY id LIMIT ?1")?;
        let rows=q.query_map([MAX_BATCH],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,i64>(5)?,r.get::<_,String>(6)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };
    let mut completions=Vec::with_capacity(pending.len());
    for (id,scenario,button,event,snap,created,_) in &pending{
        let mut audit_id=None;
        let (state,result)=if now<*created||now.saturating_sub(*created)>MAX_AGE_SECONDS{
            ("rejected",json!({"reason":"expired_or_clock_changed","commands_sent":0}))
        }else if snapshot(&tx,*scenario)?.as_ref()!=Some(snap){
            ("rejected",json!({"reason":"scenario_changed","commands_sent":0}))
        }else{
            // Invalid events are rejected. Storage failures abort the entire batch.
            // Check a fresh audit id, even for two equal events in the same second.
            let previous:i64=tx.query_row("SELECT COALESCE(MAX(id),0) FROM scenario_tests",[],|r|r.get(0))?;
            // Do not mistake a database failure for a committed result.
            let result=crate::automation::simulate(&tx,*scenario,*button as u64,event,now);
            match result{
                Ok(v)=>{
                    audit_id=tx.query_row(
                        "SELECT id FROM scenario_tests WHERE id>?1 AND scenario_id=?2 AND ts=?3 AND result_json=?4",
                        params![previous,scenario,now,v.to_string()],|r|r.get::<_,i64>(0)).optional()?;
                    if audit_id.is_none(){bail!("simulation log was not recorded")}
                    ("done",v)
                },
                Err(e)=>{if e.downcast_ref::<rusqlite::Error>().is_some(){return Err(e)}
                    ("rejected",json!({"reason":"invalid_simulation","commands_sent":0}))}
            }
        };
        // A successful SQL statement need not update a row (for example a
        // BEFORE UPDATE trigger can suppress it). Never commit the simulation
        // log while its queue entry remains pending and can be replayed.
        if tx.execute("UPDATE event_work_queue SET state=?2,finished=?3,result_json=?4 WHERE id=?1 AND state='pending'",params![id,state,now,result.to_string()])?!=1{
            bail!("queue completion was not recorded")
        }
        completions.push((state,result.to_string(),audit_id));
    }
    // Later writes can change an earlier outcome or erase its audit row.
    // Recheck the exact result and audit identity before committing the batch.
    for ((id,scenario,button,event,snap,created,key),(state,result,audit_id)) in pending.iter().zip(completions){
        let finished:bool=tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM event_work_queue WHERE id=?1 AND scenario_id=?2 AND state=?3 AND finished=?4 AND result_json=?5 AND button=?6 AND event=?7 AND snapshot=?8 AND created=?9 AND request_id=?10)",
            params![id,scenario,state,now,&result,button,event,snap,created,key],|r|r.get(0))?;
        if !finished{bail!("queue completion did not persist")}
        if let Some(audit)=audit_id{
            let recorded:bool=tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM scenario_tests WHERE id=?1 AND scenario_id=?2 AND ts=?3 AND result_json=?4)",
                params![audit,scenario,now,result],|r|r.get(0))?;
            if !recorded{bail!("simulation audit did not persist")}
        }
    }
    tx.commit()?;Ok(pending.len())
}
pub(crate) fn listing(c:&Connection)->Result<Value>{
    if !exists(c)?{return Ok(json!({"mode":"simulation_only","pending":0,"items":[],"commands_sent":0}))}
    let pending:i64=c.query_row("SELECT count(*) FROM event_work_queue WHERE state='pending'",[],|r|r.get(0))?;
    let mut q=c.prepare("SELECT id,scenario_id,created,state,finished,result_json FROM event_work_queue ORDER BY id DESC LIMIT 100")?;
    let rows=q.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"scenario_id":r.get::<_,i64>(1)?,"created":r.get::<_,i64>(2)?,"state":r.get::<_,String>(3)?,"finished":r.get::<_,Option<i64>>(4)?,"result":serde_json::from_str::<Value>(&r.get::<_,String>(5)?).unwrap_or(Value::Null)})))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({"mode":"simulation_only","pending":pending,"items":rows,"commands_sent":0}))
}

#[cfg(test)]mod tests{
    use super::*;
    fn request(n:u64)->Request{Request{request_id:format!("00000000-0000-4000-8000-{n:012x}"),scenario_id:1,button:1,event:"click".into()}}
    fn fixture(c:&Connection){
        c.execute_batch(include_str!("schema22.sql")).unwrap();
        c.execute("INSERT INTO devices(id,name,protocol,category) VALUES('fixture','hub','3.5','wg2')",[]).unwrap();
        c.execute("INSERT INTO zigbee_nodes(gateway_id,cid,name,category,product) VALUES('fixture','remote','remote','wxkg','tzvbimpq'),('fixture','relay','relay','kg','LnAjU2Xj3hTvIHQ1')",[]).unwrap();
        crate::automation::scenario_save(c,serde_json::from_value(json!({"scenario_id":null,"name":"fixture","trigger":{"source":"fixture/remote","button":1,"event":"click"},"actions":[{"target":"fixture/relay","action":"on"}]})).unwrap()).unwrap();
    }
    #[test]fn age_boundary_and_fifo_do_not_send_commands(){
        let mut c=Connection::open_in_memory().unwrap();fixture(&c);
        for (n,created) in [(1,100),(2,99),(3,401),(4,400),(5,400)]{
            enqueue(&c,request(n),created).unwrap();
        }
        assert_eq!(drain(&mut c,400).unwrap(),4);
        let page=listing(&c).unwrap();
        let items=page["items"].as_array().unwrap();
        assert_eq!(page["mode"],"simulation_only");
        assert_eq!(page["commands_sent"],0);
        assert_eq!(page["pending"],1);
        assert_eq!(items.iter().map(|r|r["state"].as_str().unwrap()).collect::<Vec<_>>(),
            ["pending","done","rejected","rejected","done"]);
        for row in &items[2..4]{
            assert_eq!(row["result"]["reason"],"expired_or_clock_changed");
            assert_eq!(row["result"]["commands_sent"],0);
        }
        assert_eq!(drain(&mut c,401).unwrap(),1);
        assert_eq!(drain(&mut c,401).unwrap(),0);
        assert_eq!(listing(&c).unwrap()["items"][0]["result"]["commands_sent"],0);
        assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),3);
    }
    #[test]fn capacity_preserves_existing_keys_without_admitting_new_work(){
        let mut c=Connection::open_in_memory().unwrap();fixture(&c);
        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
        for n in 1..=100{enqueue(&tx,request(n),100).unwrap();}
        assert_eq!(enqueue(&tx,request(101),100).unwrap_err().to_string(),"pending queue full");
        let repeated=enqueue(&tx,request(1),100).unwrap();
        assert_eq!(repeated["reused"],true);
        assert_eq!(repeated["id"],1);
        // Fill the historical ledger without creating any simulated or physical work.
        tx.execute_batch("WITH RECURSIVE history(n) AS (
            SELECT 101 UNION ALL SELECT n+1 FROM history WHERE n<10000
          ) INSERT INTO event_work_queue(request_id,scenario_id,button,event,snapshot,created,state)
            SELECT 'historical-'||n,1,1,'click','[]',0,'done' FROM history;").unwrap();
        assert_eq!(enqueue(&tx,request(101),100).unwrap_err().to_string(),"queue ledger full");
        assert_eq!(enqueue(&tx,request(1),100).unwrap(),repeated);
        let mut conflict=request(1);conflict.event="long_press".into();
        assert_eq!(enqueue(&tx,conflict,100).unwrap_err().to_string(),"queue request conflict");
        assert_eq!(listing(&tx).unwrap()["pending"],100);
        assert_eq!(tx.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        tx.commit().unwrap();
    }
    #[test]fn suppressed_enqueue_does_not_return_another_requests_id(){
        let c=Connection::open_in_memory().unwrap();fixture(&c);
        let first=enqueue(&c,request(1),100).unwrap();
        c.execute_batch("CREATE TRIGGER ignored BEFORE INSERT ON event_work_queue BEGIN SELECT RAISE(IGNORE); END").unwrap();
        assert!(enqueue(&c,request(2),100).is_err());
        assert_eq!(listing(&c).unwrap()["pending"],1);
        c.execute_batch("DROP TRIGGER ignored").unwrap();
        assert_ne!(enqueue(&c,request(2),100).unwrap()["id"],first["id"]);
    }
    #[test]fn rewritten_enqueue_cannot_commit_false_acknowledgement(){
        let mut c=Connection::open_in_memory().unwrap();fixture(&c);ensure(&c).unwrap();
        for trigger in [
            "CREATE TRIGGER fault AFTER INSERT ON event_work_queue BEGIN DELETE FROM event_work_queue WHERE id=NEW.id; END",
            "CREATE TRIGGER fault AFTER INSERT ON event_work_queue BEGIN UPDATE event_work_queue SET request_id='changed' WHERE id=NEW.id; END",
            "CREATE TRIGGER fault AFTER INSERT ON event_work_queue BEGIN UPDATE event_work_queue SET state='done' WHERE id=NEW.id; END",
            "CREATE TRIGGER fault AFTER INSERT ON event_work_queue BEGIN UPDATE event_work_queue SET snapshot='[]' WHERE id=NEW.id; END",
        ]{
            c.execute_batch(trigger).unwrap();
            let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
            assert_eq!(enqueue(&tx,request(1),100).unwrap_err().to_string(),"queue insertion did not persist");
            drop(tx);
            assert_eq!(listing(&c).unwrap()["items"].as_array().unwrap().len(),0);
            c.execute_batch("DROP TRIGGER fault").unwrap();
        }
        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
        let queued=enqueue(&tx,request(1),100).unwrap();
        tx.commit().unwrap();
        assert_eq!(enqueue(&c,request(1),101).unwrap()["id"],queued["id"]);
        assert_eq!(drain(&mut c,102).unwrap(),1);
    }
    #[test]fn lost_audit_or_reopened_completion_cannot_commit_partial_work(){
        let mut c=Connection::open_in_memory().unwrap();fixture(&c);
        for n in 1..=2{enqueue(&c,request(n),100).unwrap();}
        for trigger in [
            "CREATE TRIGGER fault AFTER UPDATE OF state ON event_work_queue WHEN NEW.id=2 BEGIN DELETE FROM scenario_tests WHERE id=1; END",
            "CREATE TRIGGER fault AFTER UPDATE OF state ON event_work_queue WHEN NEW.id=2 BEGIN UPDATE event_work_queue SET state='rejected' WHERE id=1; END",
            "CREATE TRIGGER fault AFTER UPDATE OF state ON event_work_queue WHEN NEW.id=2 BEGIN UPDATE event_work_queue SET result_json='{}' WHERE id=1; END",
            "CREATE TRIGGER fault AFTER UPDATE OF state ON event_work_queue WHEN NEW.id=2 BEGIN UPDATE event_work_queue SET request_id='changed' WHERE id=1; END",
            "CREATE TRIGGER fault AFTER UPDATE OF state ON event_work_queue WHEN NEW.id=2 BEGIN UPDATE event_work_queue SET button=2 WHERE id=1; END",
            "CREATE TRIGGER fault AFTER UPDATE OF state ON event_work_queue WHEN NEW.id=2 BEGIN UPDATE event_work_queue SET event='long_press' WHERE id=1; END",
            "CREATE TRIGGER fault AFTER UPDATE OF state ON event_work_queue WHEN NEW.id=2 BEGIN UPDATE event_work_queue SET snapshot='[]' WHERE id=1; END",
            "CREATE TRIGGER fault AFTER UPDATE OF state ON event_work_queue WHEN NEW.id=2 BEGIN UPDATE event_work_queue SET created=99 WHERE id=1; END",
            "CREATE TRIGGER fault BEFORE INSERT ON scenario_tests WHEN EXISTS(SELECT 1 FROM scenario_tests) BEGIN SELECT RAISE(IGNORE); END",
            "CREATE TRIGGER fault AFTER UPDATE OF state ON event_work_queue WHEN NEW.state='done' BEGIN UPDATE event_work_queue SET state='pending' WHERE id=NEW.id; END",
        ]{
            c.execute_batch(trigger).unwrap();
            assert!(drain(&mut c,101).is_err());
            assert_eq!(listing(&c).unwrap()["pending"],2);
            assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            c.execute_batch("DROP TRIGGER fault").unwrap();
        }
        assert_eq!(drain(&mut c,101).unwrap(),2);
        assert_eq!(drain(&mut c,102).unwrap(),0);
        assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),2);
    }
    #[test]fn suppressed_completion_rolls_back_whole_batch(){
        let mut c=Connection::open_in_memory().unwrap();fixture(&c);
        enqueue(&c,request(1),100).unwrap();let second=enqueue(&c,request(2),100).unwrap()["id"].as_i64().unwrap();
        c.execute_batch(&format!("CREATE TRIGGER ignore_completion BEFORE UPDATE ON event_work_queue WHEN OLD.id={second} BEGIN SELECT RAISE(IGNORE); END")).unwrap();
        assert!(drain(&mut c,101).is_err());
        assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        assert_eq!(listing(&c).unwrap()["pending"],2);
        c.execute_batch("DROP TRIGGER ignore_completion").unwrap();
        assert_eq!(drain(&mut c,102).unwrap(),2);
        assert_eq!(drain(&mut c,103).unwrap(),0);
        assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),2);
        assert_eq!(listing(&c).unwrap()["pending"],0);
    }
    #[test]fn rollback_and_reopen_preserve_single_completion(){
        let dir=std::env::temp_dir().join(format!("tuya-queue-{}-{}",std::process::id(),jiff::Timestamp::now().as_nanosecond()));
        std::fs::create_dir(&dir).unwrap();let path=dir.join("queue.sqlite");
        let mut c=Connection::open(&path).unwrap();fixture(&c);
        enqueue(&c,request(1),100).unwrap();
        c.execute_batch("CREATE TRIGGER fail_completion BEFORE UPDATE ON event_work_queue BEGIN SELECT RAISE(ABORT,'fixture interruption'); END").unwrap();
        assert!(drain(&mut c,101).is_err());
        assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        drop(c);let mut c=Connection::open(&path).unwrap();
        assert_eq!(listing(&c).unwrap()["pending"],1);
        c.execute_batch("DROP TRIGGER fail_completion").unwrap();
        assert_eq!(drain(&mut c,102).unwrap(),1);drop(c);
        let mut c=Connection::open(&path).unwrap();assert_eq!(drain(&mut c,103).unwrap(),0);
        assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        assert_eq!(enqueue(&c,request(1),104).unwrap()["state"],"done");
        drop(c);std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]fn direct_and_queued_requests_cannot_replay_each_other_after_restart(){
        let dir=std::env::temp_dir().join(format!("tuya-queue-namespace-{}-{}",std::process::id(),jiff::Timestamp::now().as_nanosecond()));
        std::fs::create_dir(&dir).unwrap();let path=dir.join("queue.sqlite");
        let mut c=Connection::open(&path).unwrap();fixture(&c);
        let direct=request(1);let queued=request(2);
        {
            let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
            let result=crate::automation::simulate_once(&tx,1,1,"click",100,Some(&direct.request_id)).unwrap();
            assert_eq!(result["commands_sent"],0);
            tx.commit().unwrap();
        }
        {
            let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
            assert_eq!(enqueue(&tx,request(1),101).unwrap_err().to_string(),"request id already used by direct simulation");
            tx.rollback().unwrap();
        }
        {
            let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
            enqueue(&tx,request(2),101).unwrap();tx.commit().unwrap();
        }
        drop(c);let mut c=Connection::open(&path).unwrap();
        for now in [102,104] {
            let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
            assert_eq!(crate::automation::simulate_once(&tx,1,1,"click",now,Some(&queued.request_id)).unwrap_err().to_string(),"request id already used by queued simulation");
            tx.rollback().unwrap();
            if now==102{assert_eq!(drain(&mut c,103).unwrap(),1);}
        }
        assert_eq!(drain(&mut c,105).unwrap(),0);
        assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),2);
        let replay=crate::automation::simulate_once(&c,1,1,"click",105,Some(&direct.request_id)).unwrap();
        assert_eq!(replay["commands_sent"],0);
        assert_eq!(enqueue(&c,request(2),105).unwrap()["state"],"done");
        assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),2);
        drop(c);std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]fn queue_is_durable_idempotent_and_rejects_stale_work(){
        let mut c=Connection::open_in_memory().unwrap();fixture(&c);
        let a=enqueue(&c,request(1),100).unwrap();assert_eq!(a["state"],"pending");
        assert_eq!(enqueue(&c,request(1),101).unwrap()["id"],a["id"]);
        let mut bad=request(1);bad.button=2;assert!(enqueue(&c,bad,101).is_err());
        assert_eq!(drain(&mut c,102).unwrap(),1);assert_eq!(drain(&mut c,103).unwrap(),0);
        assert_eq!(enqueue(&c,request(1),104).unwrap()["state"],"done");
        assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        enqueue(&c,request(2),105).unwrap();c.execute("UPDATE scenario_drafts SET name='edited'",[]).unwrap();
        enqueue(&c,request(3),0).unwrap();enqueue(&c,request(4),1000).unwrap();
        assert_eq!(drain(&mut c,400).unwrap(),3);
        let v=listing(&c).unwrap();assert_eq!(v["pending"],0);
        assert_eq!(v["items"][0]["result"]["reason"],"expired_or_clock_changed");
        assert_eq!(v["items"][2]["result"]["reason"],"scenario_changed");
        assert_eq!(v["items"][3]["result"]["commands_sent"],0);
        assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    }
}
