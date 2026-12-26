//! Bounded read-only multiplexed replay of existing durable event stores.
//! Independent cursors avoid starvation across producers. No actuation path.
use anyhow::{bail,Result};
use rusqlite::{Connection,OptionalExtension,params};
use serde::Deserialize;
use serde_json::{json,Value};

#[derive(Default,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Cursor{pub alert:Option<i64>,pub compound:Option<i64>,pub zigbee:Option<i64>}
impl Cursor{
    pub(crate) fn valid(&self)->bool{[self.alert,self.compound,self.zigbee].into_iter().flatten().all(|v|v>=0)}
}
fn stream(c:&Connection,table:&str,projection:&str,after:Option<i64>,diagnostic:bool)->Result<Value>{
    // Table and projection are fixed literals from feed(), never from the request.
    let exists:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",[table],|r|r.get(0))?;
    let after=after.unwrap_or(0);
    if after<0{bail!("invalid cursor")}
    if !exists{return Ok(json!({"items":[],"next":0,"high":0,"more":false,"gap":false,"reset":after>0}))}
    let (min,max):(Option<i64>,Option<i64>)=c.query_row(&format!("SELECT (SELECT min(id) FROM {table}),(SELECT max(id) FROM {table})"),[],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let seq:Option<i64>=c.query_row("SELECT seq FROM sqlite_sequence WHERE name=?1",[table],|r|r.get(0)).optional()?;
    let high=seq.unwrap_or(0).max(max.unwrap_or(0));
    let reset=after>high;
    // A rewind is explicit; clients may restart from zero. When the entire
    // retained prefix was lost, advance to the high-water mark with a gap.
    if reset{return Ok(json!({"items":[],"next":0,"high":high,"more":true,"gap":false,"reset":true}))}
    let mut gap=min.is_some_and(|m|m>after.saturating_add(1))||min.is_none()&&high>after;
    let mut q=c.prepare(&format!("SELECT id,ts,kind,{projection} FROM {table} WHERE id>?1 ORDER BY id LIMIT 51"))?;
    let mut items=q.query_map(params![after],|r|{
        let id:i64=r.get(0)?;let ts:i64=r.get(1)?;let kind:String=r.get(2)?;let message:String=r.get(3)?;
        Ok(json!({"id":id,"ts":ts,"kind":kind,"message":message,"diagnostic_only":diagnostic,"actionable":false}))
    })?.collect::<rusqlite::Result<Vec<_>>>()?;
    let more=items.len()>50;items.truncate(50);
    let mut next=after;
    for item in &items{
        let id=item["id"].as_i64().unwrap_or(next);
        gap|=id>next.saturating_add(1);
        next=id;
    }
    if !more{gap|=high>next;next=high;}

    Ok(json!({"items":items,"next":next,"high":high,"more":more,"gap":gap,"reset":false}))
}
pub(crate) fn feed(c:&Connection,after:&Cursor)->Result<Value>{
    Ok(json!({"contract_version":1,"delivery":"retained_history","physical_commands":false,"summary":crate::automation::alert_summary(c)?,
        "alert":stream(c,"alert_events","substr(message,1,500)",after.alert,false)?,
        "compound":stream(c,"compound_alert_events","substr(name||': '||message,1,500)",after.compound,false)?,
        "zigbee":stream(c,"zigbee_observations","'Zigbee diagnostic observation'",after.zigbee,true)?}))
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn replacement_alert_changes_summary_even_when_count_is_constant(){
        let c=Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("schema22.sql")).unwrap();
        for expected in 1..=2{
            c.execute("UPDATE alert_events SET acknowledged=1",[]).unwrap();
            c.execute("INSERT INTO alert_events(rule_id,ts,kind,message) VALUES(1,1,'alert','test')",[]).unwrap();
            let page=feed(&c,&Cursor::default()).unwrap();
            assert_eq!(page["summary"]["unread"],1);
            assert_eq!(page["summary"]["latest_unread_id"],expected);
        }
        c.execute("UPDATE alert_events SET acknowledged=1",[]).unwrap();
        assert_eq!(feed(&c,&Cursor::default()).unwrap()["summary"]["latest_unread_id"],0);
    }
    #[test]fn replay_is_bounded_independent_and_reports_retention_and_rewind(){
        let c=Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("schema22.sql")).unwrap();
        for i in 1..=120{c.execute("INSERT INTO alert_events(rule_id,ts,kind,message) VALUES(1,?1,'alert','fixture')",[i]).unwrap();}
        c.execute("DELETE FROM alert_events WHERE id<=10",[]).unwrap();
        c.execute("INSERT INTO zigbee_observations(gateway_id,cid,ts,values_json,changes_json,kind) VALUES('secret_gateway','secret_child',100,'{}','{}','auto_report')",[]).unwrap();
        let a=feed(&c,&Cursor::default()).unwrap();
        assert_eq!(a["alert"]["gap"],true);assert_eq!(a["alert"]["next"],60);
        assert_eq!(a["alert"]["more"],true);assert_eq!(a["zigbee"]["items"][0]["diagnostic_only"],true);
        assert!(!a.to_string().contains("secret_"));assert_eq!(a["compound"]["next"],0);
        let b=feed(&c,&Cursor{alert:Some(60),zigbee:Some(1),compound:None}).unwrap();
        assert_eq!(b["alert"]["next"],110);assert_eq!(b["zigbee"]["items"],json!([]));assert_eq!(b["alert"]["gap"],false);
        let z=feed(&c,&Cursor{alert:Some(999),..Default::default()}).unwrap();assert_eq!(z["alert"]["reset"],true);
        c.execute("DELETE FROM alert_events",[]).unwrap();
        let d=feed(&c,&Cursor{alert:Some(110),..Default::default()}).unwrap();assert_eq!(d["alert"]["gap"],true);assert_eq!(d["alert"]["next"],120);
        c.execute("INSERT INTO alert_events(rule_id,ts,kind,message) VALUES(1,121,'alert','fixture'),(1,122,'alert','fixture'),(1,123,'alert','fixture')",[]).unwrap();
        c.execute("DELETE FROM alert_events WHERE id=122",[]).unwrap();
        let hole=feed(&c,&Cursor{alert:Some(120),..Default::default()}).unwrap();
        assert_eq!(hole["alert"]["gap"],true);assert_eq!(hole["alert"]["next"],123);
        assert!(!Cursor{alert:Some(-1),..Default::default()}.valid());
    }
}
