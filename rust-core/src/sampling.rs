//! Sample only authenticated observations, using existing schema and units.
use anyhow::Result;
use rusqlite::{Connection,OptionalExtension,params};
use serde_json::Value;
use std::collections::BTreeMap;
pub(crate) const RETENTION:i64=400*86400;
/// SYS DP6 is an 8-byte packed voltage/current/power measurement, not a switch.
pub(crate) fn phase(v:&Value)->Option<[f64;3]>{
    use base64ct::{Base64,Encoding};
    let s=v.as_str().filter(|s|s.len()==12)?;
    let b=Base64::decode_vec(s).ok()?;
    if b.len()!=8||Base64::encode_string(&b)!=s{return None}
    Some([u16::from_be_bytes([b[0],b[1]]) as f64/10.,
        u32::from_be_bytes([0,b[2],b[3],b[4]]) as f64/1000.,
        u32::from_be_bytes([0,b[5],b[6],b[7]]) as f64])
}
pub(crate) fn energy(c:&Connection,did:&str,model:&str,product:&str,ts:i64,dp:&Value)->Result<usize>{
    let (power,spec): (bool,&[(&str,f64)])=match (model,product){
        ("TO-Q-SY1-JWT","jdj6ccklup7btq3a")=>(true,&[("18",1000.),("19",10.),("20",10.)]),
        ("TO-Q-SYS-JWT","npz3qtdolailwnw3")=>(false,&[("1",100.),("32",100.),("131",10.)]),
        ("KWS-306WF","rw34oa0bvgg3arsh")=>(false,&[("135",1.),("1",100.),("107",1.),("125",100.),("126",1000.),("127",1.),("128",100.),("129",1000.),("130",1.),("131",100.),("132",1000.),("133",1.),("102",100.),("104",100.),("105",100.)]),
        _=>return Ok(0)
    };
    let mut values=BTreeMap::new();
    for (id,scale) in spec{
        if let Some(raw)=dp.get(id).and_then(Value::as_i64){
            if raw>=0 || (model=="TO-Q-SYS-JWT"&&*id=="131"){values.insert(*id,raw as f64/scale);}
        }
    }
    if model=="TO-Q-SYS-JWT"&&product=="npz3qtdolailwnw3"{
        if let Some(v)=dp.get("6").and_then(phase){
            for (k,x) in ["6.voltage","6.current","6.power"].into_iter().zip(v){values.insert(k,x);}
        }
    }
    if values.is_empty(){return Ok(0)}
    let latest:Option<i64>=c.query_row("SELECT MAX(ts) FROM energy_samples WHERE device_id=?1",[did],|r|r.get(0))?;
    if latest.is_some_and(|x|ts.saturating_sub(x)<270){return Ok(0)}
    let source=if power{"19"}else{"1"};
    let mut count=0;
    if let Some(after)=values.get(source){
        let prev:Option<(i64,f64)>=c.query_row("SELECT ts,value FROM energy_samples WHERE device_id=?1 AND metric=?2 AND ts<?3 ORDER BY ts DESC LIMIT 1",params![did,source,ts],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((t,before))=prev{
            let dt=ts.saturating_sub(t);
            if (1..=900).contains(&dt)&&before>=0.&&*after>=0.{
                let delta=if power{(before+after)*dt as f64/7200000.}else{after-before};
                if delta.is_finite()&&delta>=0.{count+=c.execute("INSERT OR IGNORE INTO energy_samples(device_id,metric,ts,value,span_s) VALUES(?1,'usage',?2,?3,?4)",params![did,ts,delta,dt])?;}
            }
        }
    }
    for (metric,v) in values{
        count+=c.execute("INSERT OR IGNORE INTO energy_samples(device_id,metric,ts,value) VALUES(?1,?2,?3,?4)",params![did,metric,ts,v])?;
    }
    Ok(count)
}
pub(crate) fn climate(c:&Connection,source:&str,ts:i64,dp:&Value)->Result<usize>{
    let mut count=0;
    for (id,metric,min,max) in [("103","temperature",-20,60),("101","humidity",0,100)]{
        if let Some(v)=dp.get(id).and_then(Value::as_i64).filter(|v|(*v>=min)&&(*v<=max)){
            count+=c.execute("INSERT OR IGNORE INTO climate_samples(source_id,metric,ts,value) VALUES(?1,?2,?3,?4)",params![source,metric,ts,v])?;
        }
    }
    Ok(count)
}
#[cfg(test)]mod tests{
    use super::*;use serde_json::json;
    #[test]fn strict_phase_decode(){
        use base64ct::{Base64,Encoding};
        let s=Base64::encode_string(&[0x08,0xfc,0,0x04,0xe2,0,0x01,0x1c]);
        assert_eq!(phase(&json!(s)),Some([230.,1.25,284.]));
        assert!(phase(&json!("AAAAAAAAAAAA")).is_none());
        assert!(phase(&json!(true)).is_none());
    }
    #[test]fn interval_reset_gap_and_scaling(){
        let c=Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE energy_samples(device_id TEXT,metric TEXT,ts INTEGER,value REAL,span_s INTEGER DEFAULT 0,PRIMARY KEY(device_id,metric,ts)); CREATE TABLE climate_samples(source_id TEXT,metric TEXT,ts INTEGER,value REAL,PRIMARY KEY(source_id,metric,ts));").unwrap();
        let store=|t,v|energy(&c,"meter","TO-Q-SY1-JWT","jdj6ccklup7btq3a",t,&json!({"19":v,"18":1000,"20":2300}));
        assert_eq!(store(1000,1000).unwrap(),3);
        assert_eq!(store(1001,1000).unwrap(),0);
        assert_eq!(store(1300,1000).unwrap(),4);
        let (v,span):(f64,i64)=c.query_row("SELECT value,span_s FROM energy_samples WHERE metric='usage'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();assert!((v-1./120.).abs()<1e-10);assert_eq!(span,300);
        assert_eq!(store(2500,1000).unwrap(),3);
        let counter=|t,v|energy(&c,"counter","KWS-306WF","rw34oa0bvgg3arsh",t,&json!({"1":v}));
        assert_eq!(counter(1000,12345).unwrap(),1);assert_eq!(counter(1300,12445).unwrap(),2);assert_eq!(counter(1600,100).unwrap(),1);
        assert_eq!(c.query_row("SELECT SUM(value) FROM energy_samples WHERE device_id='counter' AND metric='usage'",[],|r|r.get::<_,f64>(0)).unwrap(),1.);
        assert_eq!(climate(&c,"zigbee:hub/sensor",1000,&json!({"103":22,"101":55,"102":90})).unwrap(),2);
        assert_eq!(climate(&c,"zigbee:hub/sensor",1000,&json!({"103":22,"101":55})).unwrap(),0);
        assert_eq!(climate(&c,"zigbee:hub/sensor",1300,&json!({"103":200,"101":true})).unwrap(),0);
    }
}
