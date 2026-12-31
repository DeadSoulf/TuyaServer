//! Offline candidate for TS-21/23. No device transport or production call sites.
//! The caller must authenticate source IDs, freeze the rule revision and recheck
//! ACL/profile under the controller lock before claiming. Never retry unknown.
use anyhow::{bail, Result};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

const MAX_EVENTS: i64 = 10_000;
const MAX_COMMANDS: i64 = 50_000;
const MAX_PENDING: i64 = 1000;
const MAX_AGE: i64 = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event<'a> {
    pub source: &'a str,
    pub stable_id: &'a str,
    pub device: &'a str,
    pub button: u8,
    pub kind: &'a str,
    pub received: i64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan<'a> {
    pub rule_id: i64,
    pub revision: i64,
    pub target: &'a str,
    pub action: &'a str,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Receipt {
    pub event_id: i64,
    pub reused: bool,
}
#[derive(Debug, Copy, Clone)]
pub enum Outcome { Confirmed, Rejected, Unknown }

fn opaque(s: &str) -> bool {
    !s.is_empty() && s.len() <= 160 && s.bytes().all(|b|
        b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'))
}

/// Explicit fixture-only schema initialization. Production migration is a
/// separate task; this is deliberately not called during controller startup.
pub fn init_fixture(c: &mut Connection) -> Result<()> {
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS automation_ingress_v1(
        id INTEGER PRIMARY KEY, source TEXT NOT NULL, stable_id TEXT NOT NULL,
        device TEXT NOT NULL, button INTEGER NOT NULL CHECK(button BETWEEN 1 AND 3),
        kind TEXT NOT NULL CHECK(kind IN ('click','double_click','long_press')),
        received INTEGER NOT NULL, UNIQUE(source,stable_id));
      CREATE TABLE IF NOT EXISTS automation_command_v1(
        id INTEGER PRIMARY KEY, event_id INTEGER NOT NULL REFERENCES automation_ingress_v1(id),
        rule_id INTEGER NOT NULL, revision INTEGER NOT NULL, target TEXT NOT NULL,
        action TEXT NOT NULL CHECK(action IN ('on','off','toggle')),
        state TEXT NOT NULL CHECK(state IN ('prepared','dispatching','confirmed','rejected','unknown')),
        changed INTEGER NOT NULL, UNIQUE(event_id,rule_id,target));
      CREATE INDEX IF NOT EXISTS automation_command_v1_state ON automation_command_v1(state,id);")?;
    tx.commit()?;
    Ok(())
}

/// Candidate rule evaluator. The integration must provide a trusted, immutable
/// snapshot of enabled rules with monotonic revisions. No action is executed.
#[derive(Debug)]
pub struct Rule<'a> {
    pub id: i64,
    pub revision: i64,
    pub source: &'a str,
    pub device: &'a str,
    pub button: u8,
    pub kind: &'a str,
    pub enabled: bool,
    pub actions: &'a [(&'a str, &'a str)],
}

pub fn evaluate<'a>(event: &Event<'_>, rules: &[Rule<'a>]) -> Result<Vec<Plan<'a>>> {
    if rules.len()>100 { bail!("too many rules"); }
    let mut plans=Vec::new();
    let mut seen=std::collections::BTreeSet::new();
    // A single event must not toggle the same output through multiple rules.
    let mut targets=std::collections::BTreeSet::new();
    for rule in rules {
        if rule.id<=0 || rule.revision<=0 || !seen.insert(rule.id) { bail!("invalid rule snapshot"); }
        if !rule.enabled || (rule.source,rule.device,rule.button,rule.kind)!=(event.source,event.device,event.button,event.kind) { continue; }
        if rule.actions.is_empty() || rule.actions.len()>20 { bail!("invalid rule actions"); }
        for &(target,action) in rule.actions {
            if !opaque(target) || !matches!(action,"on"|"off"|"toggle") || !targets.insert(target) { bail!("invalid rule action"); }
            plans.push(Plan{rule_id:rule.id,revision:rule.revision,target,action});
            if plans.len()>100 { bail!("too many planned commands"); }
        }
    }
    Ok(plans)
}

/// Intake for sources with authenticated stable event IDs. Evaluate a trusted frozen
/// rule set and validate the profile in the same transaction as the insert.
/// Authorization is also mandatory for duplicates. No command is sent here.
pub fn ingest_checked(
    c: &mut Connection, e: &Event<'_>, now: i64,
    allowed: impl FnOnce(&Connection, &Event<'_>) -> Result<bool>,
    rules: &[Rule<'_>],
) -> Result<Receipt> {
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !allowed(&tx, e)? { bail!("event source denied"); }
    // Replays are still authenticated, but must not depend on a later rule
    // edit or catalog failure. No new plan is evaluated for accepted work.
    if let Some(receipt) = prior_receipt(&tx, e, now)? {
        tx.commit()?;
        return Ok(receipt);
    }
    let snapshot = evaluate(e, rules)?;
    let receipt = accept_in(&tx, e, &snapshot, now)?;
    tx.commit()?;
    Ok(receipt)
}

/// Atomic intake and immutable plan snapshot. Only a stable ID supplied by an
/// authenticated source is accepted. Unverified Zigbee observations stay outside.
/// A replay keeps the original plan (even if rules changed after acceptance).
pub fn accept(c: &mut Connection, e: &Event<'_>, plans: &[Plan<'_>], now: i64) -> Result<Receipt> {
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let receipt = accept_in(&tx, e, plans, now)?;
    tx.commit()?;
    Ok(receipt)
}

fn prior_receipt(tx: &rusqlite::Transaction<'_>, e: &Event<'_>, now: i64) -> Result<Option<Receipt>> {
    if !opaque(e.source) || !opaque(e.stable_id) || !opaque(e.device)
        || !(1..=3).contains(&e.button) || !matches!(e.kind,"click"|"double_click"|"long_press")
        || e.received < 0 || now < 0 || e.received > now {
        bail!("invalid ingress event");
    }
    let old: Option<(i64,String,u8,String)> = tx.query_row(
        "SELECT id,device,button,kind FROM automation_ingress_v1 WHERE source=?1 AND stable_id=?2",
        params![e.source,e.stable_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
    if let Some((id,device,button,kind)) = old {
        if device != e.device || button != e.button || kind != e.kind { bail!("event identity conflict"); }
        return Ok(Some(Receipt{event_id:id,reused:true}));
    }
    Ok(None)
}

fn accept_in(tx: &rusqlite::Transaction<'_>, e: &Event<'_>, plans: &[Plan<'_>], now: i64) -> Result<Receipt> {
    if let Some(receipt) = prior_receipt(tx, e, now)? { return Ok(receipt); }
    let sync:i64=tx.query_row("PRAGMA synchronous",[],|r|r.get(0))?;
    if sync<2 { bail!("durable intake required"); }
    if now.saturating_sub(e.received)>MAX_AGE || plans.len()>100 { bail!("stale event or too many commands"); }
    let mut keys = std::collections::BTreeSet::new();
    for p in plans {
        if p.rule_id<=0 || p.revision<=0 || !opaque(p.target)
            || !matches!(p.action,"on"|"off"|"toggle") || !keys.insert(p.target) {
            bail!("invalid or duplicate command");
        }
    }
    let events:i64=tx.query_row("SELECT count(*) FROM automation_ingress_v1",[],|r|r.get(0))?;
    let total:i64=tx.query_row("SELECT count(*) FROM automation_command_v1",[],|r|r.get(0))?;
    // Keep deduplication records, but free capacity for new work. Never
    // recycle a dispatching command, even when its outcome is overdue.
    tx.execute("UPDATE automation_command_v1 SET state='rejected',changed=?1
        WHERE state='prepared' AND changed<=?1 AND event_id IN
        (SELECT id FROM automation_ingress_v1 WHERE received<?2)",
        params![now,now.saturating_sub(MAX_AGE)])?;
    let pending:i64=tx.query_row("SELECT count(*) FROM automation_command_v1 WHERE state IN ('prepared','dispatching')",[],|r|r.get(0))?;
    if events>=MAX_EVENTS || total+plans.len() as i64>MAX_COMMANDS || pending+plans.len() as i64>MAX_PENDING {
        bail!("automation ledger full");
    }
    if tx.execute("INSERT INTO automation_ingress_v1(source,stable_id,device,button,kind,received) VALUES(?1,?2,?3,?4,?5,?6)",
        params![e.source,e.stable_id,e.device,e.button,e.kind,e.received])? != 1 { bail!("ingress not persisted"); }
    let id=tx.last_insert_rowid();
    for p in plans {
        if tx.execute("INSERT INTO automation_command_v1(event_id,rule_id,revision,target,action,state,changed) VALUES(?1,?2,?3,?4,?5,'prepared',?6)",
            params![id,p.rule_id,p.revision,p.target,p.action,now])? != 1 { bail!("command not persisted"); }
    }
    // A successful row count is not a durable acknowledgement if the
    // stored identity or any command differs from the frozen input.
    let recorded:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM automation_ingress_v1
        WHERE id=?1 AND source=?2 AND stable_id=?3 AND device=?4 AND button=?5 AND kind=?6 AND received=?7)",
        params![id,e.source,e.stable_id,e.device,e.button,e.kind,e.received],|r|r.get(0))?;
    let command_count:i64=tx.query_row("SELECT count(*) FROM automation_command_v1 WHERE event_id=?1",[id],|r|r.get(0))?;
    if !recorded || command_count!=plans.len() as i64 { bail!("intake did not persist"); }
    // Order is part of the dependency contract: claim checks earlier IDs.
    let mut q=tx.prepare("SELECT rule_id,revision,target,action,state,changed FROM automation_command_v1 WHERE event_id=?1 ORDER BY id")?;
    let rows=q.query_map([id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,i64>(5)?)))?;
    for (row,p) in rows.zip(plans) {
        let (rule_id,revision,target,action,state,changed)=row?;
        if (rule_id,revision,target.as_str(),action.as_str(),state.as_str(),changed)
            !=(p.rule_id,p.revision,p.target,p.action,"prepared",now) { bail!("command plan did not persist"); }
    }
    Ok(Receipt{event_id:id,reused:false})
}

/// The caller holds the controller lock through I/O. Verify current source,
/// rule, revision, target, action and permissions against the same SQLite
/// snapshot as the claim. An error rolls back. A denial is terminal.
pub fn claim_checked(
    c: &mut Connection, id: i64, now: i64,
    allowed: impl FnOnce(&Connection, &Event<'_>, &Plan<'_>) -> Result<bool>,
) -> Result<bool> {
    if now < 0 { bail!("invalid clock"); }
    let tx=c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let sync:i64=tx.query_row("PRAGMA synchronous",[],|row|row.get(0))?;
    if sync < 2 { bail!("durable commit required"); }
    let row=tx.query_row("SELECT e.source,e.stable_id,e.device,e.button,e.kind,e.received,
        a.rule_id,a.revision,a.target,a.action FROM automation_command_v1 a
        JOIN automation_ingress_v1 e ON e.id=a.event_id
        WHERE a.id=?1 AND a.state='prepared' AND a.changed<=?2
        AND e.received BETWEEN ?3 AND ?2 AND NOT EXISTS
        (SELECT 1 FROM automation_command_v1 x WHERE x.event_id=a.event_id
         AND x.id<a.id AND x.state!='confirmed')",
        params![id,now,now.saturating_sub(MAX_AGE)],|r|Ok((
            r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,
            r.get::<_,u8>(3)?,r.get::<_,String>(4)?,r.get::<_,i64>(5)?,
            r.get::<_,i64>(6)?,r.get::<_,i64>(7)?,r.get::<_,String>(8)?,r.get::<_,String>(9)?
        ))).optional()?;
    let Some((source,stable_id,device,button,kind,received,rule_id,revision,target,action))=row
        else { return Ok(false) };
    let event=Event{source:&source,stable_id:&stable_id,device:&device,button,kind:&kind,received};
    let plan=Plan{rule_id,revision,target:&target,action:&action};
    let ok=allowed(&tx,&event,&plan)?;
    let state=if ok {"dispatching"} else {"rejected"};
    if tx.execute("UPDATE automation_command_v1 SET state=?3,changed=?2
        WHERE id=?1 AND state='prepared'",params![id,now,state])?!=1 {
        bail!("claim not recorded");
    }
    // A successful UPDATE can still be undone or modified by an AFTER trigger.
    // Verify the exact authorized event and plan, not just the row count.
    let persisted:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM automation_command_v1 a
        JOIN automation_ingress_v1 e ON e.id=a.event_id
        WHERE a.id=?1 AND a.state=?2 AND a.changed=?3
        AND e.source=?4 AND e.stable_id=?5 AND e.device=?6 AND e.button=?7
        AND e.kind=?8 AND e.received=?9
        AND a.rule_id=?10 AND a.revision=?11 AND a.target=?12 AND a.action=?13
        AND NOT EXISTS (SELECT 1 FROM automation_command_v1 x
            WHERE x.event_id=a.event_id AND x.id<a.id AND x.state!='confirmed'))",
        params![id,state,now,source,stable_id,device,button,kind,received,rule_id,revision,target,action],
        |r|r.get(0))?;
    if !persisted { bail!("claim did not persist"); }
    tx.commit()?;
    Ok(ok)
}

#[cfg(test)]
fn claim(c:&mut Connection,id:i64,now:i64)->Result<bool>{
    claim_checked(c,id,now,|_,_,_|Ok(true))
}

/// Reject unclaimed work, e.g. after revocation or stale rule validation.
pub fn reject_prepared(c: &mut Connection, id: i64, now: i64) -> Result<bool> {
    let tx=c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let n=tx.execute("UPDATE automation_command_v1 SET state='rejected',changed=?2 WHERE id=?1 AND state='prepared' AND changed<=?2",params![id,now])?;
    tx.commit()?;
    Ok(n==1)
}

/// No transition from terminal states. Rejected means demonstrably unsent;
/// timeouts or ambiguous results MUST be Unknown, never Rejected.
pub fn finish(c: &mut Connection, id: i64, now: i64, outcome: Outcome) -> Result<()> {
    let state=match outcome {Outcome::Confirmed=>"confirmed",Outcome::Rejected=>"rejected",Outcome::Unknown=>"unknown"};
    let tx=c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if tx.execute("UPDATE automation_command_v1 SET state=?3,changed=?2 WHERE id=?1 AND state='dispatching' AND changed<=?2",params![id,now,state])? != 1 {
        bail!("command completion not recorded");
    }
    if !tx.query_row("SELECT EXISTS(SELECT 1 FROM automation_command_v1
        WHERE id=?1 AND state=?2 AND changed=?3)",params![id,state,now],|r|r.get::<_,bool>(0))? {
        bail!("command completion did not persist");
    }
    tx.commit()?;
    Ok(())
}

/// Caller owns the controller lock until completion. The transport receives
/// only the values read and authorized inside the claim transaction.
/// An uncertain delivery (including any transport error) is terminal.
pub fn dispatch_once(
    c: &mut Connection, id: i64, now: i64,
    allowed: impl FnOnce(&Connection, &Event<'_>, &Plan<'_>) -> Result<bool>,
    send: impl FnOnce(&Plan<'_>) -> Result<Outcome>,
    completed_at: impl FnOnce() -> i64,
) -> Result<Option<Outcome>> {
    let mut snapshot = None;
    let claimed = claim_checked(c, id, now, |db, event, plan| {
        if !allowed(db, event, plan)? { return Ok(false); }
        snapshot = Some((plan.rule_id, plan.revision, plan.target.to_owned(), plan.action.to_owned()));
        Ok(true)
    })?;
    if !claimed { return Ok(None); }
    let Some((rule_id, revision, target, action)) = snapshot else { bail!("missing authorized command") };
    let plan = Plan {rule_id, revision, target: &target, action: &action};
    let outcome = send(&plan).unwrap_or(Outcome::Unknown);
    finish(c, id, completed_at(), outcome)?;
    Ok(Some(outcome))
}

/// Only run with exclusive controller ownership and no active dispatches.
/// Interrupted attempts become terminal Unknown, not Prepared.
pub fn recover_exclusive(c: &mut Connection, now: i64) -> Result<usize> {
    if now<0 {bail!("invalid clock");}
    let tx=c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let expected={
        let mut q=tx.prepare("SELECT id,max(changed,?1) FROM automation_command_v1 WHERE state='dispatching'")?;
        let rows=q.query_map([now],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };
    let n=tx.execute("UPDATE automation_command_v1 SET state='unknown',changed=max(changed,?1) WHERE state='dispatching'",[now])?;
    // Checking only for remaining dispatching rows misses a trigger that
    // rewrites interrupted commands back to prepared, allowing another send.
    if n!=expected.len() || tx.query_row("SELECT EXISTS(SELECT 1 FROM automation_command_v1 WHERE state='dispatching')",[],|r|r.get::<_,bool>(0))? {bail!("incomplete recovery");}
    for (id,changed) in expected {
        if !tx.query_row("SELECT EXISTS(SELECT 1 FROM automation_command_v1
            WHERE id=?1 AND state='unknown' AND changed=?2)",params![id,changed],|r|r.get::<_,bool>(0))? {
            bail!("recovery did not persist");
        }
    }
    tx.commit()?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn event<'a>(source:&'a str,id:&'a str)->Event<'a>{Event{source,stable_id:id,device:"hub/button",button:1,kind:"click",received:100}}
    fn plan<'a>(target:&'a str)->Plan<'a>{Plan{rule_id:1,revision:1,target,action:"toggle"}}
    fn count(c:&Connection,table:&str)->i64{c.query_row(&format!("SELECT count(*) FROM {table}"),[],|r|r.get(0)).unwrap()}
    fn state(c:&Connection,id:i64)->String{c.query_row("SELECT state FROM automation_command_v1 WHERE id=?1",[id],|r|r.get(0)).unwrap()}
    #[test]
    fn rule_evaluation_matches_all_trigger_fields_and_freezes_revision() {
        let mut c=Connection::open_in_memory().unwrap();init_fixture(&mut c).unwrap();
        let e=event("fixture","1");
        let actions=[("relay:a","on"),("relay:b","off")];
        let mut rule=Rule{id:9,revision:3,source:"fixture",device:"hub/button",button:1,kind:"click",enabled:true,actions:&actions};
        let plans=evaluate(&e,std::slice::from_ref(&rule)).unwrap();
        assert_eq!(plans.len(),2);assert_eq!(plans[0].revision,3);assert_eq!(plans[1].action,"off");
        accept(&mut c,&e,&plans,101).unwrap();
        rule.source="other";assert!(evaluate(&e,std::slice::from_ref(&rule)).unwrap().is_empty());
        rule.source="fixture";rule.device="other";assert!(evaluate(&e,std::slice::from_ref(&rule)).unwrap().is_empty());
        rule.device="hub/button";rule.button=2;assert!(evaluate(&e,std::slice::from_ref(&rule)).unwrap().is_empty());
        rule.button=1;rule.kind="long_press";assert!(evaluate(&e,std::slice::from_ref(&rule)).unwrap().is_empty());
        rule.kind="click";rule.enabled=false;assert!(evaluate(&e,std::slice::from_ref(&rule)).unwrap().is_empty());
        assert_eq!(count(&c,"automation_command_v1"),2);
        assert_eq!(c.query_row("SELECT revision FROM automation_command_v1 WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),3);
        assert_eq!(state(&c,1),"prepared"); // no device dispatch
    }
    #[test]
    fn dedup_source_conflict_and_rule_snapshot() {
        let mut c=Connection::open_in_memory().unwrap();init_fixture(&mut c).unwrap();
        assert_eq!(accept(&mut c,&event("fixture:a","1"),&[plan("relay:a")],101).unwrap(),Receipt{event_id:1,reused:false});
        assert_eq!(accept(&mut c,&event("fixture:a","1"),&[plan("relay:b")],999).unwrap(),Receipt{event_id:1,reused:true});
        let mut conflicting=event("fixture:a","1");conflicting.button=2;
        assert!(accept(&mut c,&conflicting,&[],102).is_err());
        assert_eq!(accept(&mut c,&event("fixture:b","1"),&[plan("relay:b")],102).unwrap().event_id,2);
        assert_eq!(count(&c,"automation_command_v1"),2);
        assert!(accept(&mut c,&event("fixture:a",""),&[],102).is_err());
        assert!(accept(&mut c,&event("fixture:a","2"),&[],401).is_err());
    }
    #[test]
    fn conflicting_rules_never_dispatch_twice() {
        let mut c=Connection::open_in_memory().unwrap();init_fixture(&mut c).unwrap();
        let e=event("fixture","42");
        let actions=[("relay:a","toggle")];
        let rule=|id|Rule{id,revision:1,source:"fixture",device:"hub/button",button:1,kind:"click",enabled:true,actions:&actions};
        assert!(evaluate(&e,&[rule(1),rule(2)]).is_err());
        for action in ["toggle","off"]{
            let other=Plan{rule_id:2,revision:1,target:"relay:a",action};
            assert!(accept(&mut c,&e,&[plan("relay:a"),other],101).is_err());
        }
        assert_eq!(count(&c,"automation_ingress_v1"),0);
        assert_eq!(count(&c,"automation_command_v1"),0);
    }
    #[test]
    fn atomic_rollback_and_duplicate_plan() {
        let mut c=Connection::open_in_memory().unwrap();init_fixture(&mut c).unwrap();
        c.execute_batch("CREATE TRIGGER ignore_second BEFORE INSERT ON automation_command_v1 WHEN NEW.target='relay:b' BEGIN SELECT RAISE(IGNORE); END").unwrap();
        assert!(accept(&mut c,&event("fixture","1"),&[plan("relay:a"),plan("relay:b")],101).is_err());
        assert_eq!(count(&c,"automation_ingress_v1"),0);assert_eq!(count(&c,"automation_command_v1"),0);
        assert!(accept(&mut c,&event("fixture","1"),&[plan("relay:a"),plan("relay:a")],101).is_err());
    }
    #[test]
    fn altered_intake_or_non_durable_journal_never_acknowledges() {
        let mut c=Connection::open_in_memory().unwrap();init_fixture(&mut c).unwrap();
        let e=event("fixture","integrity");let plans=[plan("relay:a"),plan("relay:b")];
        c.execute_batch("PRAGMA synchronous=NORMAL").unwrap();
        assert!(accept(&mut c,&e,&plans,100).is_err());
        c.execute_batch("PRAGMA synchronous=FULL").unwrap();
        for trigger in [
            "CREATE TRIGGER bad AFTER INSERT ON automation_ingress_v1 BEGIN UPDATE automation_ingress_v1 SET stable_id='changed' WHERE id=NEW.id; END",
            "CREATE TRIGGER bad AFTER INSERT ON automation_ingress_v1 BEGIN DELETE FROM automation_ingress_v1 WHERE id=NEW.id; END",
            "CREATE TRIGGER bad AFTER INSERT ON automation_command_v1 WHEN NEW.target='relay:b' BEGIN UPDATE automation_command_v1 SET action='off' WHERE event_id=NEW.event_id AND target='relay:a'; END",
            "CREATE TRIGGER bad AFTER INSERT ON automation_command_v1 WHEN NEW.target='relay:b' BEGIN DELETE FROM automation_command_v1 WHERE event_id=NEW.event_id AND target='relay:a'; END",
            "CREATE TRIGGER bad AFTER INSERT ON automation_command_v1 WHEN NEW.target='relay:b' BEGIN UPDATE automation_command_v1 SET state='confirmed' WHERE id=NEW.id; END",
        ] {
            c.execute_batch(trigger).unwrap();
            assert!(accept(&mut c,&e,&plans,100).is_err());
            assert_eq!(count(&c,"automation_ingress_v1"),0);
            assert_eq!(count(&c,"automation_command_v1"),0);
            c.execute_batch("DROP TRIGGER bad").unwrap();
        }
        assert_eq!(accept(&mut c,&e,&plans,101).unwrap(),Receipt{event_id:1,reused:false});
        assert_eq!(accept(&mut c,&e,&plans,102).unwrap(),Receipt{event_id:1,reused:true});
        assert_eq!(count(&c,"automation_command_v1"),2);
    }
    #[test]
    fn authenticated_replay_uses_accepted_snapshot_even_if_current_rules_invalid() {
        let mut c=Connection::open_in_memory().unwrap();init_fixture(&mut c).unwrap();
        let e=event("fixture","replay");
        let actions=[("relay:a","toggle")];
        let rule=|id|Rule{id,revision:1,source:"fixture",device:"hub/button",button:1,kind:"click",enabled:true,actions:&actions};
        let first=ingest_checked(&mut c,&e,100,|_,_|Ok(true),&[rule(1)]).unwrap();
        let invalid=[rule(1),rule(1)];
        assert!(ingest_checked(&mut c,&e,101,|_,_|Ok(false),&invalid).is_err());
        let replay=ingest_checked(&mut c,&e,101,|_,_|Ok(true),&invalid).unwrap();
        assert_eq!(replay,Receipt{event_id:first.event_id,reused:true});
        assert_eq!(count(&c,"automation_command_v1"),1);
        let different=event("fixture","new");
        assert!(ingest_checked(&mut c,&different,101,|_,_|Ok(true),&invalid).is_err());
        assert_eq!(count(&c,"automation_ingress_v1"),1);
    }
    #[test]
    fn durable_claim_and_ambiguous_result_never_replayed() {
        let dir=std::env::temp_dir().join(format!("tuya-command-{}-{}",std::process::id(),jiff::Timestamp::now().as_nanosecond()));
        std::fs::create_dir(&dir).unwrap();let path=dir.join("fixture.sqlite");
        let mut c=Connection::open(&path).unwrap();init_fixture(&mut c).unwrap();
        accept(&mut c,&event("fixture","1"),&[plan("relay:a"),plan("relay:b")],101).unwrap();
        assert!(!claim(&mut c,2,102).unwrap());
        assert!(claim(&mut c,1,102).unwrap());
        let mut other=Connection::open(&path).unwrap();assert!(!claim(&mut other,1,102).unwrap());
        // Simulate a failed final journal write after possible delivery.
        c.execute_batch("CREATE TRIGGER fail_finish BEFORE UPDATE ON automation_command_v1 WHEN NEW.state='confirmed' BEGIN SELECT RAISE(ABORT,'fixture'); END").unwrap();
        assert!(finish(&mut c,1,103,Outcome::Confirmed).is_err());
        drop(c);drop(other);let mut c=Connection::open(&path).unwrap();
        assert_eq!(recover_exclusive(&mut c,104).unwrap(),1);
        assert_eq!(state(&c,1),"unknown");
        assert!(!claim(&mut c,1,105).unwrap());assert!(!claim(&mut c,2,105).unwrap());
        assert!(finish(&mut c,1,105,Outcome::Confirmed).is_err());
        assert!(reject_prepared(&mut c,2,106).unwrap());
        assert!(!claim(&mut c,2,107).unwrap());
        drop(c);std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn confirmed_sequence_and_expiry() {
        let mut c=Connection::open_in_memory().unwrap();init_fixture(&mut c).unwrap();
        accept(&mut c,&event("fixture","1"),&[plan("relay:a"),plan("relay:b")],101).unwrap();
        assert!(claim(&mut c,1,102).unwrap());finish(&mut c,1,103,Outcome::Confirmed).unwrap();
        assert!(claim(&mut c,2,400).unwrap());finish(&mut c,2,401,Outcome::Unknown).unwrap();
        accept(&mut c,&event("fixture","2"),&[plan("relay:a")],102).unwrap();
        assert!(!claim(&mut c,3,401).unwrap());
        assert!(reject_prepared(&mut c,3,401).unwrap());
    }

    #[test]
    fn permission_revocation_is_terminal_and_errors_do_not_dispatch() {
        let mut c=Connection::open_in_memory().unwrap();
        init_fixture(&mut c).unwrap();
        let e=event("fixture","permission");
        accept(&mut c,&e,&[plan("relay:a")],101).unwrap();
        assert!(claim_checked(&mut c,1,102,|_,_,_|bail!("ACL unavailable")).is_err());
        assert_eq!(state(&c,1),"prepared");
        assert!(!claim_checked(&mut c,1,103,|_,received,planned|{
            assert_eq!(received,&e);
            assert_eq!(planned,&plan("relay:a"));
            Ok(false)
        }).unwrap());
        assert_eq!(state(&c,1),"rejected");
        assert!(!claim(&mut c,1,104).unwrap());
    }

    #[test]
    fn stale_work_frees_capacity_without_releasing_unknown_delivery() {
        let mut c=Connection::open_in_memory().unwrap();
        init_fixture(&mut c).unwrap();
        let old=event("fixture","old");
        accept(&mut c,&old,&[plan("relay:a"),plan("relay:b")],101).unwrap();
        c.execute_batch("PRAGMA synchronous=NORMAL").unwrap();
        assert!(claim(&mut c,1,102).is_err());
        c.execute_batch("PRAGMA synchronous=FULL").unwrap();
        assert!(claim(&mut c,1,102).unwrap());
        let next=Event{received:401,..event("fixture","next")};
        accept(&mut c,&next,&[],401).unwrap();
        assert_eq!(state(&c,1),"dispatching");
        assert_eq!(state(&c,2),"rejected");
        assert!(accept(&mut c,&old,&[],402).unwrap().reused);
    }
    #[test]
    fn lost_ack_is_terminal_and_blocks_following_commands() {
        let mut c = Connection::open_in_memory().unwrap();
        init_fixture(&mut c).unwrap();
        let e = event("test","lost");
        accept(&mut c,&e,&[plan("relay:a"),plan("relay:b")],100).unwrap();
        let calls = std::cell::Cell::new(0);
        let send = |p:&Plan<'_>| -> Result<Outcome> {
            assert_eq!(p,&plan("relay:a"));
            calls.set(calls.get()+1);
            bail!("timeout")
        };
        let result=dispatch_once(&mut c,1,101,|_,e,p| Ok(e.stable_id=="lost" && p.revision==1),send,||102).unwrap();
        assert!(matches!(result,Some(Outcome::Unknown)));
        assert_eq!(state(&c,1),"unknown");
        assert!(accept(&mut c,&e,&[plan("relay:c")],103).unwrap().reused);
        for id in [1,2] {
            assert!(dispatch_once(&mut c,id,104,|_,_,_|Ok(true),send,||105).unwrap().is_none());
        }
        assert_eq!(calls.get(),1);
    }

    #[test]
    fn no_send_after_denial_or_failed_claim_and_no_retry_on_failed_finish() {
        let mut c=Connection::open_in_memory().unwrap();
        init_fixture(&mut c).unwrap();
        for key in ["denied","claim","finish"] {
            accept(&mut c,&event("fixture",key),&[plan("relay:a")],100).unwrap();
        }
        let calls=std::cell::Cell::new(0);
        let send=|_:&Plan<'_>| { calls.set(calls.get()+1); Ok(Outcome::Confirmed) };
        assert!(dispatch_once(&mut c,1,101,|_,_,_|Ok(false),send,||102).unwrap().is_none());
        assert_eq!(state(&c,1),"rejected");
        c.execute_batch("CREATE TRIGGER broken BEFORE UPDATE ON automation_command_v1
            WHEN NEW.id=2 OR NEW.state='confirmed' BEGIN SELECT RAISE(ABORT,'fixture'); END").unwrap();
        assert!(dispatch_once(&mut c,2,101,|_,_,_|Ok(true),send,||102).is_err());
        assert_eq!(calls.get(),0);
        assert!(dispatch_once(&mut c,3,101,|_,_,_|Ok(true),send,||102).is_err());
        assert_eq!(state(&c,3),"dispatching");
        assert_eq!(recover_exclusive(&mut c,103).unwrap(),1);
        assert!(dispatch_once(&mut c,3,104,|_,_,_|Ok(true),send,||105).unwrap().is_none());
        assert_eq!(calls.get(),1);
    }

    #[test]
    fn rewritten_claim_must_not_send() {
        let mut c=Connection::open_in_memory().unwrap();
        init_fixture(&mut c).unwrap();
        accept(&mut c,&event("fixture","rewritten"),&[plan("relay:a")],100).unwrap();
        for rewrite in ["state='prepared'", "target='relay:b'"] {
            c.execute_batch(&format!("CREATE TRIGGER rewrite AFTER UPDATE ON automation_command_v1
                WHEN NEW.state='dispatching' BEGIN UPDATE automation_command_v1 SET {rewrite}
                WHERE id=NEW.id; END")).unwrap();
            assert!(dispatch_once(&mut c,1,101,|_,_,_|Ok(true),
                |_|panic!("unrecorded authorized claim sent"),||102).is_err());
            assert_eq!(state(&c,1),"prepared");
            assert_eq!(c.query_row("SELECT target FROM automation_command_v1 WHERE id=1",[],|r|r.get::<_,String>(0)).unwrap(),"relay:a");
            c.execute_batch("DROP TRIGGER rewrite").unwrap();
        }
        assert!(matches!(dispatch_once(&mut c,1,101,|_,_,_|Ok(true),
            |_|Ok(Outcome::Confirmed),||102).unwrap(),Some(Outcome::Confirmed)));
    }

    #[test]
    fn rewritten_finish_and_recovery_never_allow_retry() {
        let mut c=Connection::open_in_memory().unwrap();
        init_fixture(&mut c).unwrap();
        accept(&mut c,&event("fixture","interrupted"),&[plan("relay:a")],100).unwrap();
        c.execute_batch("CREATE TRIGGER rewrite AFTER UPDATE ON automation_command_v1
            WHEN NEW.state IN ('confirmed','unknown') BEGIN UPDATE automation_command_v1
            SET state='prepared' WHERE id=NEW.id; END").unwrap();
        let calls=std::cell::Cell::new(0);
        let send=|_:&Plan<'_>| {calls.set(calls.get()+1);Ok(Outcome::Confirmed)};
        assert!(dispatch_once(&mut c,1,101,|_,_,_|Ok(true),send,||102).is_err());
        assert_eq!(state(&c,1),"dispatching");
        assert!(recover_exclusive(&mut c,103).is_err());
        assert_eq!(state(&c,1),"dispatching");
        assert!(dispatch_once(&mut c,1,104,|_,_,_|Ok(true),send,||105).unwrap().is_none());
        c.execute_batch("DROP TRIGGER rewrite").unwrap();
        assert_eq!(recover_exclusive(&mut c,106).unwrap(),1);
        assert_eq!(state(&c,1),"unknown");
        assert!(dispatch_once(&mut c,1,107,|_,_,_|Ok(true),send,||108).unwrap().is_none());
        assert_eq!(calls.get(),1);
    }

    #[test]
    fn checked_ingress_requires_profile_even_for_replays() {
        let mut c=Connection::open_in_memory().unwrap();
        init_fixture(&mut c).unwrap();
        let e=event("fixture","stable");
        let mut rules=[Rule{id:1,revision:1,source:"fixture",device:"hub/button",button:1,
            kind:"click",enabled:true,actions:&[("relay:a","toggle")]}];
        assert!(ingest_checked(&mut c,&e,100,|_,_|Ok(false),&rules).is_err());
        assert_eq!(count(&c,"automation_ingress_v1"),0);
        assert!(ingest_checked(&mut c,&event("fixture",""),100,|_,_|Ok(true),&rules).is_err());
        let first=ingest_checked(&mut c,&e,100,|db,_|Ok(!db.is_autocommit()),&rules).unwrap();
        rules[0].revision=2;
        assert!(ingest_checked(&mut c,&e,101,|_,_|Ok(false),&rules).is_err());
        let replay=ingest_checked(&mut c,&e,101,|_,_|Ok(true),&rules).unwrap();
        assert!(replay.reused && replay.event_id==first.event_id);
        assert_eq!(count(&c,"automation_command_v1"),1);
        assert!(dispatch_once(&mut c,1,102,|_,_,p|Ok(p.revision==rules[0].revision),
            |_|panic!("obsolete rule sent"),||103).unwrap().is_none());
        assert_eq!(state(&c,1),"rejected");
    }
    #[test]
    fn concurrent_replay_and_dispatch_have_one_winner() {
        use std::sync::{Arc,Barrier,atomic::{AtomicUsize,Ordering}};
        let dir=std::env::temp_dir().join(format!("ledger-race-{}-{}",std::process::id(),jiff::Timestamp::now().as_nanosecond()));
        std::fs::create_dir(&dir).unwrap();
        let db=dir.join("ledger.sqlite");
        let mut c=Connection::open(&db).unwrap();
        init_fixture(&mut c).unwrap();
        let barrier=Arc::new(Barrier::new(4));
        let sends=Arc::new(AtomicUsize::new(0));
        let workers:Vec<_>=(0..4).map(|_|{
            let (path,gate,count)=(db.clone(),barrier.clone(),sends.clone());
            std::thread::spawn(move||{
                let mut local=Connection::open(path).unwrap();
                local.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
                gate.wait();
                let receipt=accept(&mut local,&event("fixture","race"),&[plan("relay:a")],100).unwrap();
                let outcome=dispatch_once(&mut local,1,101,|_,_,_|Ok(true),|_|{
                    count.fetch_add(1,Ordering::SeqCst);
                    Ok(Outcome::Confirmed)
                },||102).unwrap();
                (!receipt.reused,outcome.is_some())
            })
        }).collect();
        let results:Vec<_>=workers.into_iter().map(|w|w.join().unwrap()).collect();
        assert_eq!(results.iter().filter(|r|r.0).count(),1);
        assert_eq!(results.iter().filter(|r|r.1).count(),1);
        assert_eq!(sends.load(Ordering::SeqCst),1);
        assert_eq!(state(&c,1),"confirmed");
        assert_eq!(count(&c,"automation_command_v1"),1);
        drop(c);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
