//! Explicit exclusive control pilot. Not used by the normal read-only preview.
//! Python must be stopped before launch; the native lock excludes other native workers.
use crate::{control::{self,Command,Config,Failure},permanent,storage::Storage,tuya_tcp::TcpTransport,vault::Vault};
use anyhow::{bail,Result};
use std::{fs::File,path::{Path,PathBuf},sync::Mutex};
use rusqlite::params;
pub(crate) struct Pilot{key:PathBuf,cfg:Config,_lock:File,serial:Mutex<()>}
fn enabled(name:&str)->bool{std::env::var(name).as_deref()==Ok("1")}
impl Pilot{
    pub fn open(db:&Path,key:PathBuf)->Result<Self>{
        if !enabled("TUYA_RUST_CONTROL_PILOT"){bail!("explicit native control pilot flag required")}
        if db.file_name().and_then(|s|s.to_str())!=Some("rust-pilot.sqlite"){bail!("isolated pilot database required")}
        let parent=db.parent().ok_or_else(||anyhow::anyhow!("missing pilot directory"))?;
        let lock=permanent::lock_private(parent)?;
        let _=crate::cache::Cache::open(db)?;
        let _=Vault::open(&key)?;
        let cfg=Config{
            mobile_enabled:enabled("TUYA_MOBILE_CONTROL"),
            wifi_enabled:enabled("TUYA_ENABLE_CONTROL"),
            zigbee_enabled:enabled("TUYA_ENABLE_ZIGBEE_CONTROL"),
            wifi_ids:std::env::var("TUYA_WIFI_RELAY_ALLOWLIST").unwrap_or_default().split(',').map(str::trim).filter(|s|!s.is_empty()).map(str::to_owned).collect(),
            zigbee_ids:std::env::var("TUYA_ZIGBEE_RELAY_ALLOWLIST").unwrap_or_default().split(',').map(str::trim).filter(|s|!s.is_empty()).map(str::to_owned).collect(),
            networks:std::env::var("TUYA_NETWORKS")?.split(',').filter(|s|!s.trim().is_empty()).map(|s|control::Network::parse(s.trim()).ok_or_else(||anyhow::anyhow!("invalid network allowlist"))).collect::<Result<Vec<_>>>()?,
        };
        if !cfg.mobile_enabled||cfg.networks.is_empty()||!(cfg.wifi_enabled&&!cfg.wifi_ids.is_empty()||cfg.zigbee_enabled&&!cfg.zigbee_ids.is_empty()){bail!("pilot not explicitly enabled for any relay")}
        Ok(Self{key,cfg,_lock:lock,serial:Mutex::new(())})
    }
    pub(crate) fn can_switch(&self,db:&rusqlite::Connection,user:&str,source:&str,expected:bool)->Result<bool>{
        Ok(control::authorize_in(db,user,&self.cfg,&Command{source:source.into(),expected,value:!expected})?.is_ok())
    }
    pub fn switch(&self,db:&Storage,path:&Path,user:&str,cmd:&Command,valid_session:impl Fn()->Result<bool>)->Result<std::result::Result<bool,Failure>>{
        let Ok(_guard)=self.serial.try_lock() else{return Ok(Err(Failure::Busy))};
        if !valid_session()?{return Ok(Err(Failure::Denied))}
        let auth=match control::authorize(db,user,&self.cfg,cmd)?{Ok(a)=>a,Err(e)=>return Ok(Err(e))};
        let target=auth.target().clone();
        let row:(Vec<u8>,String,String,String)=db.connection().query_row("SELECT local_key,COALESCE(category,''),COALESCE(model,''),COALESCE(product,'') FROM devices WHERE id=?1 AND address=?2 AND version=?3",params![target.device_id(),target.address().to_string(),target.version()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        let vault=Vault::open(&self.key)?;
        let mut cache=crate::cache::Cache::open(path)?;
        let mut transport=TcpTransport::from_encrypted(&vault,&target,&row.0)?;
        // The journal contains only bounded identifiers, requested boolean and outcome.
        cache.control_event(&format!("Rust pilot: запрошена команда {} -> {} · {}",cmd.source,cmd.value,user))?;
        let result=control::execute(&mut transport,auth,||{
            if !valid_session()?{return Ok(false)}
            let again=control::authorize(db,user,&self.cfg,cmd)?;
            let key_matches:bool=db.connection().query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND local_key=?2 AND COALESCE(category,'')=?3 AND COALESCE(model,'')=?4 AND COALESCE(product,'')=?5)",params![target.device_id(),&row.0,&row.1,&row.2,&row.3],|r|r.get(0))?;
            Ok(key_matches&&again.is_ok_and(|a|a.target()==&target))
        });
        let addr=target.address().to_string();
        let id=crate::cache::Identity{did:target.device_id(),address:&addr,version:target.version(),encrypted:&row.0,category:&row.1,model:&row.2,product:&row.3};
        // Only a complete authenticated read may refresh the cache. Never keep
        // a pre-command sample marked fresh when the result is uncertain.
        let result=finish_command(&mut cache,&id,target.child_id(),target.dp(),transport.last_readback(),result);
        // If the final journal write fails, report uncertainty, never retry.
        if cache.control_event(&format!("Rust pilot: {} · {:?}",cmd.source,result)).is_err(){return Ok(Err(Failure::Unconfirmed))}
        Ok(result)
    }
}

fn finish_command(cache:&mut crate::cache::Cache,id:&crate::cache::Identity<'_>,cid:Option<&str>,dp:&str,readback:Option<&serde_json::Value>,result:std::result::Result<bool,Failure>)->std::result::Result<bool,Failure>{
    use crate::cache::Observation;
    let sample=if result.is_ok()||matches!(result,Err(Failure::Changed|Failure::Blocked)){
        if let Some(values)=readback.filter(|v|v.get(dp).and_then(serde_json::Value::as_bool).is_some()){
            match cid{Some(c)=>Observation::Relay(c,values),None=>Observation::Local(values)}
        }else{
            return Err(Failure::Unconfirmed)
        }
    }else if result==Err(Failure::Unconfirmed){
        match cid{Some(c)=>Observation::RelayFailed(c),None=>Observation::LocalFailed}
    }else{return result};
    if !cache.apply(id,sample).unwrap_or(false){return Err(Failure::Unconfirmed)}
    result
}

#[cfg(test)]mod tests{
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;
    #[test]fn command_cache_and_audit_fail_closed(){
        let dir=std::env::temp_dir().join(format!("tuya-command-cache-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();let path=dir.join("rust-pilot.sqlite");
        let c=rusqlite::Connection::open(&path).unwrap();std::fs::set_permissions(&path,std::fs::Permissions::from_mode(0o600)).unwrap();
        c.execute_batch("PRAGMA user_version=22; CREATE TABLE events(id INTEGER PRIMARY KEY,message TEXT NOT NULL); CREATE TABLE devices(id TEXT PRIMARY KEY,address TEXT,version TEXT,local_key BLOB,category TEXT,model TEXT,product TEXT,connection TEXT,checked_at TEXT,last_seen TEXT,dps TEXT); INSERT INTO devices VALUES('test','192.0.2.4','3.5',X'01','switch','','','online',NULL,NULL,'{}');").unwrap();
        let mut cache=crate::cache::Cache::open(&path).unwrap();
        let id=crate::cache::Identity{did:"test",address:"192.0.2.4",version:"3.5",encrypted:&[1],category:"switch",model:"",product:""};
        cache.control_event("synthetic requested").unwrap();
        assert_eq!(finish_command(&mut cache,&id,None,"1",Some(&json!({"1":true})),Ok(true)),Ok(true));
        assert_eq!(finish_command(&mut cache,&id,None,"1",Some(&json!({"1":false})),Err(Failure::Changed)),Err(Failure::Changed));
        assert_eq!(finish_command(&mut cache,&id,None,"1",Some(&json!({"1":true})),Err(Failure::Unconfirmed)),Err(Failure::Unconfirmed));
        let (state,dp):(String,String)=c.query_row("SELECT connection,dps FROM devices",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(state,"offline");assert_eq!(serde_json::from_str::<serde_json::Value>(&dp).unwrap(),json!({"1":false}));
        cache.control_event("synthetic unconfirmed").unwrap();
        assert_eq!(c.query_row("SELECT count(*) FROM events",[],|r|r.get::<_,i64>(0)).unwrap(),2);
        c.execute("DROP TABLE events",[]).unwrap();assert!(cache.control_event("synthetic").is_err());
        drop(cache);drop(c);std::fs::remove_dir_all(dir).unwrap();
    }
}
