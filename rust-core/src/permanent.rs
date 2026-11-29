//! Continuous native cache polling on an explicitly isolated private SQLite copy.
use crate::{cache::{Cache,Identity,Observation},control::Network,poll::{Job,Kind,Poller},storage::Storage,tuya_tcp::{read_sample,read_gateway},vault::Vault};
use anyhow::{bail,Result};
use std::{collections::BTreeMap,net::Ipv4Addr,path::Path,thread,time::{Duration,Instant},fs::File,os::unix::fs::MetadataExt};
use rustix::fs::{open,flock,FlockOperation,Mode,OFlags};
struct Endpoint{job:Job,did:String,address:Ipv4Addr,version:String,category:String,model:String,product:String,encrypted:Vec<u8>,cid:Option<String>}
fn valid(s:&str,child:bool)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-')||(child&&b==b':'))}
fn inventory(db:&Storage,networks:&[Network])->Result<BTreeMap<String,Endpoint>>{
    let mut out=BTreeMap::new();
    let mut q=db.connection().prepare("SELECT id,COALESCE(category,''),COALESCE(model,''),COALESCE(product,''),address,version,local_key FROM devices WHERE local_key IS NOT NULL AND version IN ('3.4','3.5') ORDER BY id")?;
    let mut rows=q.query([])?;
    while let Some(r)=rows.next()?{
        let did:String=r.get(0)?;let category:String=r.get(1)?;let model:String=r.get(2)?;let product:String=r.get(3)?;
        let Some(addr)=r.get::<_,Option<String>>(4)?.and_then(|x|x.parse::<Ipv4Addr>().ok())else{continue};
        if !valid(&did,false)||!networks.iter().any(|n|n.contains(addr)){continue}
        let version:String=r.get(5)?;let encrypted:Vec<u8>=r.get(6)?;
        let kind=if category=="wg2"{Kind::Gateway}else if matches!(model.as_str(),"TO-Q-SY1-JWT"|"TO-Q-SYS-JWT"|"KWS-306WF"){Kind::Meter}else{Kind::Local};
        let source=format!("wifi:{did}");
        out.insert(source.clone(),Endpoint{job:Job{source,kind},did:did.clone(),address:addr,version:version.clone(),category:category.clone(),model:model.clone(),product:product.clone(),encrypted:encrypted.clone(),cid:None});
        if kind==Kind::Gateway{
            let mut q=db.connection().prepare("SELECT cid FROM zigbee_nodes WHERE gateway_id=?1 AND online=1 AND category='kg' AND product='LnAjU2Xj3hTvIHQ1' ORDER BY cid")?;
            for row in q.query_map([&did],|r|r.get::<_,String>(0))?{
                let cid=row?;if !valid(&cid,true){continue}let source=format!("zigbee:{did}/{cid}");
                out.insert(source.clone(),Endpoint{job:Job{source,kind:Kind::Relay},did:did.clone(),address:addr,version:version.clone(),category:category.clone(),model:model.clone(),product:product.clone(),encrypted:encrypted.clone(),cid:Some(cid)});
            }
        }
    }
    Ok(out)
}
fn lock(path:&Path)->Result<File>{
    let fd=open(path,OFlags::RDWR|OFlags::CREATE|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::RUSR|Mode::WUSR)?;
    let f=File::from(fd);let m=f.metadata()?;
    if !m.is_file()||m.uid()!=rustix::process::getuid().as_raw()||m.mode()&0o077!=0{bail!("invalid controller lock")}
    flock(&f,FlockOperation::NonBlockingLockExclusive)?;
    Ok(f)
}
pub(crate) fn lock_private(parent:&Path)->Result<File>{
    let m=std::fs::symlink_metadata(parent)?;
    if !m.is_dir()||m.uid()!=rustix::process::getuid().as_raw()||m.mode()&0o077!=0{bail!("pilot directory must be private")}
    lock(&parent.join("rust-controller.lock"))
}
/// Pilot only: a private copy named rust-pilot.sqlite, in an explicitly private
/// directory. Python must be stopped for physical access; file lock coordinates
/// native processes only until Python participates. No physical writes.
pub fn run(path:&Path,key:&Path,networks:&[Network],seconds:u64)->Result<serde_json::Value>{
    if networks.is_empty()||seconds>3600{bail!("invalid network or duration")}
    if path.file_name().and_then(|x|x.to_str())!=Some("rust-pilot.sqlite"){bail!("only rust-pilot.sqlite is supported")}
    let parent=path.parent().ok_or_else(||anyhow::anyhow!("missing pilot directory"))?;
    let _lock=lock_private(parent)?;
    let mut cache=Cache::open(path)?;
    let db=Storage::open(path)?;let vault=Vault::open(key)?;
    let start=Instant::now();let mut poll=Poller::default();let mut targets=inventory(&db,networks)?;
    if targets.is_empty(){bail!("no configured targets")}
    poll.reconcile(targets.values().map(|e|e.job.clone()),start);
    let mut refreshed=start;let(mut ok,mut failed,mut stale)=(0u64,0u64,0u64);
    loop{
        let now=Instant::now();
        if seconds>0&&now.duration_since(start)>=Duration::from_secs(seconds){break}
        if now.duration_since(refreshed)>=Duration::from_secs(5){
            targets=inventory(&db,networks)?;poll.reconcile(targets.values().map(|e|e.job.clone()),now);refreshed=now;
        }
        let Some(j)=poll.next(now)else{thread::sleep(Duration::from_millis(100));continue};
        let e=targets.get(&j.source).ok_or_else(||anyhow::anyhow!("target missing"))?;
        let address=e.address.to_string();
        let id=Identity{did:&e.did,address:&address,version:&e.version,encrypted:&e.encrypted,category:&e.category,model:&e.model,product:&e.product};
        let (success,applied)=match (j.kind,vault.local_key(&e.encrypted)){
            (Kind::Gateway,Ok(key))=>match read_gateway(e.address,&e.version,key){
                Ok(nodes)=>(true,cache.apply(&id,Observation::Gateway(&nodes))?),
                Err(_)=>(false,cache.apply(&id,Observation::GatewayFailed)?),
            },
            (Kind::Relay,Ok(key))=>{
                let cid=e.cid.as_deref().ok_or_else(||anyhow::anyhow!("missing child"))?;
                match read_sample(e.address,&e.version,key,Some(cid)){
                    Ok(dp) if dp.get("1").and_then(serde_json::Value::as_bool).is_some()=>(true,cache.apply(&id,Observation::Relay(cid,&dp))?),
                    _=>(false,cache.apply(&id,Observation::RelayFailed(cid))?),
                }
            }
            (_,Ok(key))=>match read_sample(e.address,&e.version,key,None){
                Ok(dp)=>(true,cache.apply(&id,Observation::Local(&dp))?),
                Err(_)=>(false,cache.apply(&id,Observation::LocalFailed)?),
            },
            (_,Err(_))=>(false,false),
        };
        if !applied{stale+=1}else if success{ok+=1}else{failed+=1}
        poll.finish(&j,success&&applied,Instant::now());
    }
    Ok(serde_json::json!({"status":"ok","successful_cache_updates":ok,"failed_reads_recorded":failed,"skipped_updates":stale,"configured_jobs":targets.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[test]
    fn native_lock_is_exclusive() {
        let dir=std::env::temp_dir().join(format!("tuya-lock-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir,std::fs::Permissions::from_mode(0o700)).unwrap();
        let lock=lock_private(&dir).unwrap();
        assert!(lock_private(&dir).is_err());
        drop(lock);
        assert!(lock_private(&dir).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
