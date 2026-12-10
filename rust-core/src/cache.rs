//! Transactional device cache updates. Only for an exclusively owned database.
use anyhow::{bail,Result};
use rusqlite::{Connection,OpenFlags,TransactionBehavior,params};
use serde_json::Value;
use std::{collections::BTreeMap,path::Path,time::Duration,os::unix::fs::MetadataExt};
use crate::storage::SCHEMA_VERSION;
pub(crate) struct Cache(Connection);
fn phase_table(c:&Connection)->Result<bool>{
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='sys_phase_live')",[],|r|r.get(0))?)
}
fn clear_phase(c:&Connection,did:&str)->Result<()>{
    if phase_table(c)?{c.execute("DELETE FROM sys_phase_live WHERE device_id=?1",[did])?;}
    Ok(())
}
/// Only a separate, authenticated SYS observation, from this controller epoch.
/// A later generic read or failed read invalidates it, even in the same second.
pub(crate) fn phase_live(c:&Connection,did:&str,start:i64,now:i64)->Result<Option<(i64,[f64;3])>>{
    use rusqlite::OptionalExtension;
    if !phase_table(c)?{return Ok(None)}
    let v:Option<(i64,f64,f64,f64)>=c.query_row(
        "SELECT p.ts,p.voltage,p.current,p.power FROM sys_phase_live p JOIN devices d ON d.id=p.device_id WHERE d.id=?1 AND d.category='dlq' AND d.model='TO-Q-SYS-JWT' AND d.product='npz3qtdolailwnw3' AND d.connection='online' AND unixepoch(d.checked_at)=p.ts AND p.ts BETWEEN max(?2,?3-15) AND ?3",
        params![did,start,now],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
    Ok(v.and_then(|(ts,v,a,w)|[v,a,w].iter().all(|x|x.is_finite()&&*x>=0.).then_some((ts,[v,a,w]))))
}
pub(crate) struct Identity<'a>{pub did:&'a str,pub address:&'a str,pub version:&'a str,pub encrypted:&'a [u8],pub category:&'a str,pub model:&'a str,pub product:&'a str}
pub(crate) enum Observation<'a>{Local(&'a Value),SysFresh(&'a Value),Gateway(&'a BTreeMap<String,bool>),Relay(&'a str,&'a Value),LocalFailed,GatewayFailed,RelayFailed(&'a str),Climate(&'a str,&'a Value),ClimateFailed(&'a str)}
impl Cache{
    pub(crate) fn writer(&mut self)->&mut Connection{&mut self.0}
    pub fn open(path:&Path)->Result<Self>{
        let m=std::fs::symlink_metadata(path)?;
        if !m.is_file()||m.nlink()!=1||m.uid()!=rustix::process::getuid().as_raw()||m.mode()&0o077!=0{bail!("cache database must be private regular file")}
        let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_WRITE|OpenFlags::SQLITE_OPEN_NO_MUTEX|OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
        db.busy_timeout(Duration::from_secs(3))?;
        if db.pragma_query_value(None,"user_version",|r|r.get::<_,i64>(0))?!=SCHEMA_VERSION{bail!("unsupported schema")}
        Ok(Self(db))
    }
    /// Record intent before sending a control command. Failure to journal aborts the command.
    pub(crate) fn control_event(&mut self,message:&str)->Result<()>{
        let tx=self.0.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO events(message) VALUES(?1)",[message])?;
        tx.execute("DELETE FROM events WHERE id < (SELECT max(id)-1000 FROM events)",[])?;
        tx.commit()?;Ok(())
    }
    pub fn prune(&mut self,now:i64)->Result<()>{
        let tx=self.0.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let cutoff=now.saturating_sub(crate::sampling::RETENTION);
        tx.execute("DELETE FROM energy_samples WHERE ts<?1",[cutoff])?;
        tx.execute("DELETE FROM climate_samples WHERE ts<?1",[cutoff])?;
        if phase_table(&tx)?{tx.execute("DELETE FROM sys_phase_live WHERE ts<?1 OR device_id NOT IN (SELECT id FROM devices)",[now.saturating_sub(90)])?;}
        tx.commit()?;Ok(())
    }
    /// Unlabelled push observations only: never update dps, online/freshness,
    /// alert_events, or scenario tables. Revalidate both gateway and child profile.
    pub(crate) fn auto_reports(&mut self,id:&Identity<'_>,profiles:&std::collections::BTreeMap<String,(String,String)>,reports:&[(String,Value)])->Result<usize>{
        if id.category!="wg2"||reports.len()>4{return Ok(0)}
        let tx=self.0.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let matched:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND address=?2 AND version=?3 AND local_key=?4 AND category='wg2' AND COALESCE(model,'')=?5 AND COALESCE(product,'')=?6)",params![id.did,id.address,id.version,id.encrypted,id.model,id.product],|r|r.get(0))?;
        if !matched{return Ok(0)}
        let mut count=0;
        for (cid,dp) in reports{
            let Some((cat,prod))=profiles.get(cid)else{continue};
            let values=crate::scene_values::bounded(dp);
            if values.as_object().is_none_or(|v|v.is_empty()){continue}
            count+=tx.execute("INSERT INTO zigbee_observations(gateway_id,cid,ts,values_json,changes_json,kind) SELECT ?1,?2,unixepoch(),?3,'{}','auto_report' WHERE EXISTS(SELECT 1 FROM zigbee_nodes WHERE gateway_id=?1 AND cid=?2 AND category=?4 AND product=?5 AND ((category='wxkg' AND product IN ('tzvbimpq','sj7jbgks')) OR (category='sj' AND product='rzeSU2h9uoklxEwq') OR (category='ywbj' AND product='up3pngle')))",params![id.did,cid,values.to_string(),cat,prod])?;
        }
        if count>0{tx.execute("DELETE FROM zigbee_observations WHERE kind='auto_report' AND id<(SELECT id FROM zigbee_observations WHERE kind='auto_report' ORDER BY id DESC LIMIT 1 OFFSET 999)",[])?;}
        tx.commit()?;Ok(count)
    }
    pub fn apply(&mut self,id:&Identity<'_>,obs:Observation<'_>)->Result<bool>{
        let tx=self.0.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let matched:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND address=?2 AND version=?3 AND local_key=?4 AND COALESCE(category,'')=?5 AND COALESCE(model,'')=?6 AND COALESCE(product,'')=?7)",params![id.did,id.address,id.version,id.encrypted,id.category,id.model,id.product],|r|r.get(0))?;
        if !matched{return Ok(false)}
        let ts:i64=tx.query_row("SELECT unixepoch()",[],|r|r.get(0))?;
        // Invalidate a prior phase sample on any subsequent local observation.
        if matches!(obs,Observation::Local(_)|Observation::SysFresh(_)|Observation::LocalFailed){clear_phase(&tx,id.did)?;}
        match obs{
            Observation::Local(dp)|Observation::SysFresh(dp)=>{
                if id.category=="wg2"||!dp.is_object()||dp.as_object().is_some_and(|x|x.is_empty()){bail!("invalid local observation")}
                // DP6 on SYS meters has a separate freshness contract; never mark cached phase data fresh.
                let mut data=dp.clone();
                if id.model=="TO-Q-SYS-JWT"&&id.product=="npz3qtdolailwnw3"{
                    if matches!(obs,Observation::SysFresh(_))&&id.category=="dlq"{
                        if let Some([v,a,w])=data.get("6").and_then(crate::sampling::phase){
                            // Separate live timestamp; no raw DP6, keys or addresses in this table.
                            tx.execute_batch("CREATE TABLE IF NOT EXISTS sys_phase_live(device_id TEXT PRIMARY KEY,ts INTEGER NOT NULL,voltage REAL NOT NULL,current REAL NOT NULL,power REAL NOT NULL)")?;
                            tx.execute("INSERT INTO sys_phase_live(device_id,ts,voltage,current,power) VALUES(?1,?2,?3,?4,?5)",params![id.did,ts,v,a,w])?;
                            crate::sampling::energy(&tx,id.did,id.model,id.product,ts,&data)?;
                        }
                    }
                    data.as_object_mut().expect("object").remove("6");
                }
                // Use the observation timestamp for both cache and phase rows, even across a second boundary.
                tx.execute("UPDATE devices SET connection='online',checked_at=datetime(?3,'unixepoch'),last_seen=datetime(?3,'unixepoch'),dps=?2 WHERE id=?1",params![id.did,serde_json::to_string(&data)?,ts])?;
                crate::sampling::energy(&tx,id.did,id.model,id.product,ts,&data)?;
            }
            Observation::LocalFailed=>{
                if id.category=="wg2"{bail!("not local")}
                tx.execute("UPDATE devices SET connection='offline',checked_at=CURRENT_TIMESTAMP WHERE id=?1",[id.did])?;
            }
            Observation::Gateway(nodes)=>{
                if id.category!="wg2"{bail!("not gateway")}
                tx.execute("UPDATE zigbee_nodes SET online=NULL WHERE gateway_id=?1",[id.did])?;
                for (cid,online) in nodes{
                    tx.execute("INSERT INTO zigbee_nodes(gateway_id,cid,online,seen_at) VALUES(?1,?2,?3,CURRENT_TIMESTAMP) ON CONFLICT(gateway_id,cid) DO UPDATE SET online=excluded.online,seen_at=excluded.seen_at",params![id.did,cid,online])?;
                }
                tx.execute("INSERT INTO zigbee_gateways(gateway_id,checked_at,result) VALUES(?1,CURRENT_TIMESTAMP,'ok') ON CONFLICT(gateway_id) DO UPDATE SET checked_at=CURRENT_TIMESTAMP,result='ok'",[id.did])?;
            }
            Observation::GatewayFailed=>{
                if id.category!="wg2"{bail!("not gateway")}
                tx.execute("UPDATE zigbee_nodes SET online=NULL WHERE gateway_id=?1",[id.did])?;
                tx.execute("INSERT INTO zigbee_gateways(gateway_id,checked_at,result) VALUES(?1,CURRENT_TIMESTAMP,'error') ON CONFLICT(gateway_id) DO UPDATE SET checked_at=CURRENT_TIMESTAMP,result='error'",[id.did])?;
            }
            Observation::Relay(cid,dp)=>{
                if id.category!="wg2"||dp.get("1").and_then(Value::as_bool).is_none(){bail!("invalid relay observation")}
                let n=tx.execute("UPDATE zigbee_nodes SET dps=?3,read_at=CURRENT_TIMESTAMP,read_result='ok' WHERE gateway_id=?1 AND cid=?2 AND category='kg' AND product='LnAjU2Xj3hTvIHQ1'",params![id.did,cid,serde_json::to_string(dp)?])?;
                if n!=1{return Ok(false)}
            }
            Observation::Climate(cid,dp)=>{
                if id.category!="wg2"||!dp.is_object(){bail!("invalid climate observation")}
                let n=tx.execute("UPDATE zigbee_nodes SET dps=?3,read_at=CURRENT_TIMESTAMP,read_result='ok' WHERE gateway_id=?1 AND cid=?2 AND category='wsdcg' AND product='vtA4pDd6PLUZzXgZ'",params![id.did,cid,serde_json::to_string(dp)?])?;
                if n!=1{return Ok(false)}
                crate::sampling::climate(&tx,&format!("zigbee:{}/{}",id.did,cid),ts,dp)?;
            }
            Observation::ClimateFailed(cid)=>{
                if id.category!="wg2"{bail!("not gateway")}
                let n=tx.execute("UPDATE zigbee_nodes SET read_result='no_reply' WHERE gateway_id=?1 AND cid=?2 AND category='wsdcg' AND product='vtA4pDd6PLUZzXgZ'",params![id.did,cid])?;
                if n!=1{return Ok(false)}
            }
            Observation::RelayFailed(cid)=>{
                if id.category!="wg2"{bail!("not gateway")}
                let n=tx.execute("UPDATE zigbee_nodes SET read_result='no_reply' WHERE gateway_id=?1 AND cid=?2 AND category='kg' AND product='LnAjU2Xj3hTvIHQ1'",params![id.did,cid])?;
                if n!=1{return Ok(false)}
            }
        }
        tx.commit()?;Ok(true)
    }
}
#[cfg(test)]mod tests{
    use super::*;use serde_json::json;
    #[test]fn automatic_reports_are_diagnostic_only_and_identity_bound(){
        let c=Connection::open_in_memory().unwrap();c.execute_batch(include_str!("schema22.sql")).unwrap();
        c.execute("INSERT INTO devices(id,name,protocol,address,version,local_key,category) VALUES('g','hub','3.5','192.0.2.5','3.5',X'01','wg2')",[]).unwrap();
        c.execute("INSERT INTO zigbee_nodes(gateway_id,cid,category,product,dps,online,read_result) VALUES('g','water','sj','rzeSU2h9uoklxEwq','{}',1,'ok'),('g','unknown','sj','other','{}',1,'ok')",[]).unwrap();
        let mut cache=Cache(c);let id=Identity{did:"g",address:"192.0.2.5",version:"3.5",encrypted:&[1],category:"wg2",model:"",product:""};
        let profiles=crate::scene_values::diagnostic_profiles(&cache.0,"g").unwrap();assert_eq!(profiles.len(),1);
        let reports=[("water".into(),json!({"101":true,"hidden":{"secret":"x"}})),("unknown".into(),json!({"101":true}))];
        assert_eq!(cache.auto_reports(&id,&profiles,&reports).unwrap(),1);
        let row:(String,String,String)=cache.0.query_row("SELECT kind,values_json,changes_json FROM zigbee_observations",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(row,("auto_report".into(),r#"{"101":true}"#.into(),"{}".into()));
        let state:(String,i64,String)=cache.0.query_row("SELECT dps,online,read_result FROM zigbee_nodes WHERE cid='water'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();assert_eq!(state,("{}".into(),1,"ok".into()));
        assert_eq!(cache.0.query_row("SELECT count(*) FROM alert_events",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        cache.0.execute("UPDATE zigbee_nodes SET product='replaced' WHERE cid='water'",[]).unwrap();assert_eq!(cache.auto_reports(&id,&profiles,&reports).unwrap(),0);
        cache.0.execute("UPDATE devices SET address='192.0.2.9' WHERE id='g'",[]).unwrap();assert_eq!(cache.auto_reports(&id,&profiles,&reports).unwrap(),0);
    }
    #[test]fn cache_keeps_last_good_and_rejects_changed_identity(){
        let dir=std::env::temp_dir().join(format!("tuya-cache-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();let path=dir.join("test.sqlite");
        let db=Connection::open(&path).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path,std::fs::Permissions::from_mode(0o600)).unwrap();
        db.execute_batch("PRAGMA user_version=22; CREATE TABLE devices(id TEXT PRIMARY KEY,address TEXT,version TEXT,local_key BLOB,category TEXT,model TEXT,product TEXT,connection TEXT,checked_at TEXT,last_seen TEXT,dps TEXT); CREATE TABLE zigbee_nodes(gateway_id TEXT,cid TEXT,online INTEGER,seen_at TEXT,dps TEXT,read_at TEXT,read_result TEXT,category TEXT,product TEXT,PRIMARY KEY(gateway_id,cid)); CREATE TABLE zigbee_gateways(gateway_id TEXT PRIMARY KEY,checked_at TEXT,result TEXT); CREATE TABLE energy_samples(device_id TEXT,metric TEXT,ts INTEGER,value REAL,span_s INTEGER DEFAULT 0,PRIMARY KEY(device_id,metric,ts)); CREATE TABLE climate_samples(source_id TEXT,metric TEXT,ts INTEGER,value REAL,PRIMARY KEY(source_id,metric,ts)); INSERT INTO devices VALUES('test','192.0.2.4','3.4',X'01','dlq','TO-Q-SYS-JWT','npz3qtdolailwnw3','online',NULL,NULL,NULL),('hub','192.0.2.5','3.5',X'02','wg2','','','online',NULL,NULL,NULL); INSERT INTO zigbee_nodes VALUES('hub','relay',1,NULL,NULL,NULL,NULL,'kg','LnAjU2Xj3hTvIHQ1');").unwrap();
        let mut cache=Cache::open(&path).unwrap();
        let id=Identity{did:"test",address:"192.0.2.4",version:"3.4",encrypted:&[1],category:"dlq",model:"TO-Q-SYS-JWT",product:"npz3qtdolailwnw3"};
        assert!(cache.apply(&id,Observation::Local(&json!({"16":true,"6":"old-phase"}))).unwrap());
        let (dp,_stamp):(String,String)=db.query_row("SELECT dps,last_seen FROM devices WHERE id='test'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&dp).unwrap(),json!({"16":true}));
        use base64ct::{Base64,Encoding};
        let raw=Base64::encode_string(&[0x08,0xfc,0,0x04,0xe2,0,0x01,0x1c]);
        assert!(cache.apply(&id,Observation::SysFresh(&json!({"16":true,"6":raw}))).unwrap());
        let now:i64=db.query_row("SELECT unixepoch()",[],|r|r.get(0)).unwrap();
        let (phase_ts,phase)=phase_live(&db,"test",now-2,now).unwrap().unwrap();
        assert_eq!(db.query_row("SELECT unixepoch(checked_at) FROM devices WHERE id='test'",[],|r|r.get::<_,i64>(0)).unwrap(),phase_ts);
        assert_eq!(db.query_row("SELECT unixepoch(last_seen) FROM devices WHERE id='test'",[],|r|r.get::<_,i64>(0)).unwrap(),phase_ts);
        assert_eq!(phase,[230.,1.25,284.]);
        assert!(phase_live(&db,"test",phase_ts+1,now).unwrap().is_none());
        assert!(phase_live(&db,"test",phase_ts-1,phase_ts+16).unwrap().is_none());
        assert!(phase_live(&db,"test",phase_ts-1,phase_ts-1).unwrap().is_none());
        assert!(cache.apply(&id,Observation::Local(&json!({"16":true,"6":raw}))).unwrap());
        assert!(phase_live(&db,"test",0,now+2).unwrap().is_none());
        assert!(cache.apply(&id,Observation::SysFresh(&json!({"16":true,"6":raw}))).unwrap());
        let (dp,stamp):(String,String)=db.query_row("SELECT dps,last_seen FROM devices WHERE id='test'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert!(cache.apply(&id,Observation::LocalFailed).unwrap());
        assert!(phase_live(&db,"test",0,now+2).unwrap().is_none());
        let after:(String,String,String)=db.query_row("SELECT dps,last_seen,connection FROM devices WHERE id='test'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(after,(dp,stamp,"offline".into()));
        db.execute("UPDATE devices SET address='192.0.2.8' WHERE id='test'",[]).unwrap();
        assert!(!cache.apply(&id,Observation::Local(&json!({"16":false}))).unwrap());
        let hub=Identity{did:"hub",address:"192.0.2.5",version:"3.5",encrypted:&[2],category:"wg2",model:"",product:""};
        assert!(cache.apply(&hub,Observation::Gateway(&BTreeMap::from([("relay".into(),true),("new".into(),false)]))).unwrap());
        assert!(cache.apply(&hub,Observation::Relay("relay",&json!({"1":false}))).unwrap());
        assert!(cache.apply(&hub,Observation::RelayFailed("relay")).unwrap());
        assert!(!cache.apply(&hub,Observation::Relay("new",&json!({"1":true}))).unwrap());
        assert!(cache.apply(&hub,Observation::GatewayFailed).unwrap());
        assert_eq!(db.query_row("SELECT COUNT(*) FROM zigbee_nodes WHERE online IS NULL",[],|r|r.get::<_,i64>(0)).unwrap(),2);
        let (dp,status):(String,String)=db.query_row("SELECT dps,read_result FROM zigbee_nodes WHERE cid='relay'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&dp).unwrap(),json!({"1":false}));assert_eq!(status,"no_reply");
        drop(cache);drop(db);std::fs::remove_dir_all(dir).unwrap();
    }
}
