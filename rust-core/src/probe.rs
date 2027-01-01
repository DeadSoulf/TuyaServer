//! Explicit read-only diagnostic against selected known meter profiles.
//! Requires an exclusive maintenance window; never runs as a service.
use crate::{control::Network,storage::Storage,vault::Vault,tuya_tcp::probe_read};
use anyhow::{bail,Result};
use serde::Serialize;
use std::{net::Ipv4Addr,time::Instant};
#[derive(Serialize)]
pub struct Report {version:String,profile:String,status:&'static str,elapsed_ms:u128,dp_count:Option<usize>}
pub fn run(db:&Storage,vault:&Vault,networks:&[Network])->Result<Vec<Report>>{
    if networks.is_empty(){bail!("explicit network allowlist required")}
    let mut q=db.connection().prepare("SELECT model,version,address,local_key,id FROM devices WHERE connection='online' AND local_key IS NOT NULL AND ((model='TO-Q-SY1-JWT' AND product='jdj6ccklup7btq3a') OR (model='KWS-306WF' AND product='rw34oa0bvgg3arsh')) AND version IN ('3.4','3.5') ORDER BY id")?;
    let mut rows=q.query([])?;
    let mut seen=std::collections::BTreeSet::new();let mut out=Vec::new();
    while let Some(r)=rows.next()?{
        let model:String=r.get(0)?;let version:String=r.get(1)?;
        if seen.contains(&version){continue}
        let Some(addr)=r.get::<_,Option<String>>(2)?.and_then(|a|a.parse::<Ipv4Addr>().ok())else{continue};
        let did:String=r.get(4)?;if !crate::edge_transport::allowed_device_address(networks,&did,addr){continue}
        seen.insert(version.clone());
        let encrypted:Vec<u8>=r.get(3)?;let key=vault.local_key(&encrypted)?;
        let started=Instant::now();
        let result=probe_read(addr,&version,key,None);
        let (status,dp_count)=match result{Ok(n)=>("ok",Some(n)),Err(stage)=>(stage,None)};
        out.push(Report{version,profile:model,status,elapsed_ms:started.elapsed().as_millis(),dp_count});
    }
    Ok(out)
}
