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
    pub fn switch(&self,db:&Storage,path:&Path,user:&str,cmd:&Command,valid_session:impl Fn()->Result<bool>)->Result<std::result::Result<bool,Failure>>{
        let _guard=self.serial.try_lock().map_err(|_|anyhow::anyhow!("controller busy"))?;
        if !valid_session()?{return Ok(Err(Failure::Denied))}
        let auth=match control::authorize(db,user,&self.cfg,cmd)?{Ok(a)=>a,Err(e)=>return Ok(Err(e))};
        let target=auth.target().clone();
        let row:(Vec<u8>,String,String,String)=db.connection().query_row("SELECT local_key,COALESCE(category,''),COALESCE(model,''),COALESCE(product,'') FROM devices WHERE id=?1 AND address=?2 AND version=?3",params![target.device_id(),target.address().to_string(),target.version()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        let vault=Vault::open(&self.key)?;
        let mut cache=crate::cache::Cache::open(path)?;
        let mut transport=TcpTransport::connect(db,&vault,&target)?;
        let result=control::execute(&mut transport,auth,||{
            if !valid_session()?{return Ok(false)}
            let again=control::authorize(db,user,&self.cfg,cmd)?;
            let key_matches:bool=db.connection().query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND local_key=?2 AND COALESCE(category,'')=?3 AND COALESCE(model,'')=?4 AND COALESCE(product,'')=?5)",params![target.device_id(),&row.0,&row.1,&row.2,&row.3],|r|r.get(0))?;
            Ok(key_matches&&again.is_ok_and(|a|a.target()==&target))
        });
        if result.is_ok(){
            let dp=transport.last_readback().ok_or_else(||anyhow::anyhow!("missing readback"))?;
            let addr=target.address().to_string();
            let id=crate::cache::Identity{did:target.device_id(),address:&addr,version:target.version(),encrypted:&row.0,category:&row.1,model:&row.2,product:&row.3};
            let sample=match target.child_id(){Some(cid)=>crate::cache::Observation::Relay(cid,dp),None=>crate::cache::Observation::Local(dp)};
            if !cache.apply(&id,sample)?{return Ok(Err(Failure::Unconfirmed))}
        }
        Ok(result)
    }
}
