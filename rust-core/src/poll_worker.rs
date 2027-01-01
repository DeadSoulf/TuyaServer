//! Read-only native polling preview. No production DB updates or control writes.
use crate::{control::Network,poll::{Job,Kind,Poller},storage::Storage,tuya_tcp::{read_sample,read_gateway},vault::Vault};
use anyhow::{bail,Result};
use serde::Serialize;
use serde_json::Value;
use std::{collections::{BTreeMap,BTreeSet},net::Ipv4Addr,thread,time::{Duration,Instant}};
use zeroize::Zeroizing;

struct Endpoint {job:Job,address:Ipv4Addr,version:String,profile:String,cid:Option<String>,key:Zeroizing<[u8;16]>}
pub(crate) enum Sample {Dp(Value),Gateway(BTreeMap<String,bool>)}
struct Observation {last:Option<Sample>,observed_at:Option<Instant>,error:Option<&'static str>}
#[derive(Serialize)]
pub struct Report {
    kind:&'static str,profile:String,version:String,attempts:u32,successes:u32,failures:u32,
    status:&'static str,dp_count:Option<usize>,online_nodes:Option<usize>,offline_nodes:Option<usize>,
    last_success_age_ms:Option<u128>,elapsed_ms:u128,
}
struct Worker {scheduler:Poller,observations:BTreeMap<String,Observation>}
impl Worker{
    fn new(jobs:Vec<Job>,now:Instant)->Self{
        let mut scheduler=Poller::default();scheduler.reconcile(jobs,now);
        Self{scheduler,observations:BTreeMap::new()}
    }
    fn record(&mut self,job:&Job,result:std::result::Result<Sample,&'static str>,now:Instant){
        let ok=result.is_ok();
        let obs=self.observations.entry(job.source.clone()).or_insert(Observation{last:None,observed_at:None,error:None});
        match result{
            Ok(sample)=>{obs.last=Some(sample);obs.observed_at=Some(now);obs.error=None;}
            Err(error)=>{obs.error=Some(error);}
        }
        self.scheduler.finish(job,ok,now);
    }
}
fn valid_id(s:&str,child:bool)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'||b==b'-'||(child&&b==b':'))}
fn endpoints(db:&Storage,vault:&Vault,networks:&[Network])->Result<BTreeMap<String,Endpoint>>{
    if networks.is_empty(){bail!("explicit network allowlist required")}
    let mut result=BTreeMap::new();
    // Sample one known online meter per protocol and at most one known gateway and its
    // mains relay. Intentionally exclude battery devices, unknown profiles and writes.
    let mut selected=BTreeSet::new();
    let mut q=db.connection().prepare("SELECT id,COALESCE(model,''),category,version,address,local_key FROM devices WHERE local_key IS NOT NULL AND version IN ('3.4','3.5') AND (category='wg2' OR (connection='online' AND ((model='TO-Q-SY1-JWT' AND product='jdj6ccklup7btq3a') OR (model='KWS-306WF' AND product='rw34oa0bvgg3arsh') OR (model='TO-Q-SYS-JWT' AND product='npz3qtdolailwnw3')))) ORDER BY id")?;
    let mut rows=q.query([])?;
    while let Some(r)=rows.next()?{
        let did:String=r.get(0)?;let model:String=r.get(1)?;let category:Option<String>=r.get(2)?;let version:String=r.get(3)?;
        let gateway=category.as_deref()==Some("wg2");
        if !valid_id(&did,false){continue}
        let Some(address)=r.get::<_,Option<String>>(4)?.and_then(|s|s.parse::<Ipv4Addr>().ok())else{continue};
        if !crate::edge_transport::allowed_device_address(networks,&did,address){continue}
        let group=if gateway{"gateway".to_owned()}else{version.clone()};
        if !selected.insert(group){continue}
        let encrypted:Vec<u8>=r.get(5)?;let key=vault.local_key(&encrypted)?;
        let source=format!("wifi:{did}");
        let kind=if gateway{Kind::Gateway}else{Kind::Meter};
        let profile=if gateway{"Zigbee gateway".into()}else{model};
        result.insert(source.clone(),Endpoint{job:Job{source,kind},address,version:version.clone(),profile,cid:None,key});
        if gateway{
            let mut children=db.connection().prepare("SELECT cid FROM zigbee_nodes WHERE gateway_id=?1 AND online=1 AND category='kg' AND product='LnAjU2Xj3hTvIHQ1' ORDER BY cid")?;
            let mut cr=children.query([&did])?;
            while let Some(n)=cr.next()?{
                let cid:String=n.get(0)?;if !valid_id(&cid,true){continue}
                let source=format!("zigbee:{did}/{cid}");
                result.insert(source.clone(),Endpoint{job:Job{source,kind:Kind::Relay},address,version:version.clone(),profile:"Zigbee relay".into(),cid:Some(cid),key:vault.local_key(&encrypted)?});
                break
            }
        }
    }
    Ok(result)
}
fn read(e:&Endpoint)->std::result::Result<Sample,&'static str>{
    let key=Zeroizing::new(*e.key);
    if e.job.kind==Kind::Gateway{return read_gateway(e.address,&e.version,key).map(Sample::Gateway)}
    let dp=read_sample(e.address,&e.version,key,e.cid.as_deref())?;
    if e.job.kind==Kind::Relay&&dp.get("1").and_then(Value::as_bool).is_none(){return Err("relay_state_not_boolean")}
    Ok(Sample::Dp(dp))
}
fn kind_name(k:Kind)->&'static str{match k{Kind::Meter=>"meter",Kind::Local=>"local",Kind::Gateway=>"gateway",Kind::Relay=>"relay",Kind::Climate=>"climate"}}
/// Bounded representative hardware test, not a production service. Holds observations
/// only in RAM; emits aggregate counts and never source IDs, addresses, keys or DP values.
pub fn run(db:&Storage,vault:&Vault,networks:&[Network],seconds:u64,max_jobs:usize)->Result<Vec<Report>>{
    if !(1..=15).contains(&seconds)||!(1..=16).contains(&max_jobs){bail!("invalid preview limits")}
    let targets=endpoints(db,vault,networks)?;
    if targets.is_empty(){bail!("no eligible targets")}
    let started=Instant::now();
    let mut worker=Worker::new(targets.values().map(|e|e.job.clone()).collect(),started);
    let mut reports:BTreeMap<String,Report>=targets.iter().map(|(id,e)|(id.clone(),Report{
        kind:kind_name(e.job.kind),profile:e.profile.clone(),version:e.version.clone(),attempts:0,successes:0,failures:0,
        status:"not_polled",dp_count:None,online_nodes:None,offline_nodes:None,last_success_age_ms:None,elapsed_ms:0,
    })).collect();
    for _ in 0..max_jobs{
        let job=loop{
            let now=Instant::now();if now.duration_since(started)>=Duration::from_secs(seconds){break None}
            if let Some(j)=worker.scheduler.next(now){break Some(j)}
            thread::sleep(Duration::from_millis(50));
        };
        let Some(job)=job else{break};
        let Some(e)=targets.get(&job.source)else{bail!("scheduler target disappeared")};
        let begin=Instant::now();let result=read(e);let now=Instant::now();
        let report=reports.get_mut(&job.source).expect("known report");report.attempts+=1;report.elapsed_ms+=now.duration_since(begin).as_millis();
        match &result{
            Ok(Sample::Dp(dp))=>{report.successes+=1;report.status="ok";report.dp_count=dp.as_object().map(|x|x.len());}
            Ok(Sample::Gateway(nodes))=>{report.successes+=1;report.status="ok";report.online_nodes=Some(nodes.values().filter(|x|**x).count());report.offline_nodes=Some(nodes.values().filter(|x|!**x).count());}
            Err(error)=>{report.failures+=1;report.status=error;}
        }
        worker.record(&job,result,now);
    }
    for (id,r) in &mut reports{r.last_success_age_ms=worker.scheduler.age(id,Instant::now()).map(|d|d.as_millis());}
    Ok(reports.into_values().collect())
}
#[cfg(test)]mod tests{
    use super::*;use serde_json::json;
    #[test]fn failed_read_does_not_refresh_observation(){
        let j=Job{source:"wifi:synthetic".into(),kind:Kind::Meter};
        let t=Instant::now();let mut w=Worker::new(vec![j.clone()],t);
        assert_eq!(w.scheduler.next(t),Some(j.clone()));
        w.record(&j,Ok(Sample::Dp(json!({"1":false}))),t);
        let t2=t+Duration::from_secs(1);assert_eq!(w.scheduler.next(t2),Some(j.clone()));
        w.record(&j,Err("offline"),t2);
        let obs=&w.observations[&j.source];
        assert_eq!(obs.observed_at,Some(t));assert_eq!(obs.error,Some("offline"));
        assert!(matches!(&obs.last,Some(Sample::Dp(v)) if v["1"]==false));
        assert_eq!(w.scheduler.age(&j.source,t2),Some(Duration::from_secs(1)));
        assert!(w.scheduler.next(t2+Duration::from_secs(14)).is_none());
    }
}
