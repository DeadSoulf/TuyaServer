//! Experimental diagnostic receiver with bounded queue and reconnect.
//! Only the isolated, explicitly enabled finite-duration pilot may use it.
use serde_json::{json,Value};
use std::{collections::{BTreeMap,BTreeSet},net::{SocketAddr,SocketAddrV4,Ipv4Addr},sync::{Arc,mpsc,atomic::{AtomicBool,AtomicU64,Ordering}},thread,time::{Duration,Instant}};
use zeroize::Zeroizing;

#[derive(PartialEq,Eq,Clone)]
pub(crate) struct Config{
    pub did:String,pub address:Ipv4Addr,pub version:String,pub encrypted:Vec<u8>,
    pub model:String,pub product:String,pub profiles:BTreeMap<String,(String,String)>,
}
struct Counters{attempts:AtomicU64,failures:AtomicU64,dropped:AtomicU64}
impl Default for Counters{fn default()->Self{Self{attempts:0.into(),failures:0.into(),dropped:0.into()}}}
type Report=(Instant,String,Value);
pub(crate) struct Listener{
    pub config:Config,stop:Arc<AtomicBool>,stats:Arc<Counters>,
    receiver:mpsc::Receiver<Report>,worker:Option<thread::JoinHandle<()>>,
}
fn wait(stop:&AtomicBool,d:Duration){
    let until=Instant::now()+d;
    while !stop.load(Ordering::Acquire){
        let left=until.saturating_duration_since(Instant::now());if left.is_zero(){break}
        thread::sleep(left.min(Duration::from_millis(100)));
    }
}
fn supervise(stop:&AtomicBool,stats:&Counters,mut session:impl FnMut()->anyhow::Result<()>,mut delay:impl FnMut(Duration)){
    let mut retry=crate::tuya_tcp::ListenerRetry::new();
    while !stop.load(Ordering::Acquire){
        stats.attempts.fetch_add(1,Ordering::Relaxed);let start=Instant::now();
        let result=session();
        if stop.load(Ordering::Acquire){break}
        retry.healthy(start.elapsed());
        if result.is_err(){stats.failures.fetch_add(1,Ordering::Relaxed);delay(retry.failed());}
        else{delay(Duration::from_secs(1));}
    }
}
impl Listener{
    pub(crate) fn start(config:Config,key:Zeroizing<[u8;16]>)->anyhow::Result<Self>{
        let (sender,receiver)=mpsc::sync_channel::<Report>(64);
        let stop=Arc::new(AtomicBool::new(false));let stats=Arc::new(Counters::default());
        let flag=stop.clone();let counters=stats.clone();let endpoint=config.clone();
        let worker=thread::Builder::new().name("zigbee-diagnostic-listener".into()).spawn(move||{
            let known:BTreeSet<_>=endpoint.profiles.keys().cloned().collect();
            supervise(&flag,&counters,||crate::tuya_tcp::listen_gateway_window(
                SocketAddr::V4(SocketAddrV4::new(endpoint.address,crate::tuya_tcp::TUYA_TCP_PORT)),&endpoint.version,key.clone(),&endpoint.did,&known,
                ||flag.load(Ordering::Acquire),
                |cid,v|{if sender.try_send((Instant::now(),cid,v)).is_err(){counters.dropped.fetch_add(1,Ordering::Relaxed);}}
            ),|d|wait(&flag,d));
        })?;
        Ok(Self{config,stop,stats,receiver,worker:Some(worker)})
    }
    pub(crate) fn drain(&self)->Vec<(String,Value)>{
        let mut out=vec![];
        // Bounded drain even when all messages have expired.
        for _ in 0..4{
            let Ok((ts,cid,v))=self.receiver.try_recv()else{break};
            if ts.elapsed()>Duration::from_secs(30){self.stats.dropped.fetch_add(1,Ordering::Relaxed);continue}
            out.push((cid,v));
        }
        out
    }
    pub(crate) fn alive(&self)->bool{self.worker.as_ref().is_some_and(|w|!w.is_finished())}
    pub(crate) fn status(&self)->Value{
        json!({"enabled":true,"attempts":self.stats.attempts.load(Ordering::Relaxed),"failures":self.stats.failures.load(Ordering::Relaxed),"dropped":self.stats.dropped.load(Ordering::Relaxed),"worker_alive":self.alive(),"diagnostic_only":true})
    }
}
impl Drop for Listener{
    fn drop(&mut self){self.stop.store(true,Ordering::Release);if let Some(w)=self.worker.take(){let _=w.join();}}
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn supervisor_reopens_after_loss_and_stops(){
        use std::cell::Cell;
        let stop=AtomicBool::new(false);let stats=Counters::default();let attempts=Cell::new(0);let mut delays=vec![];
        supervise(&stop,&stats,||{
            attempts.set(attempts.get()+1);
            if attempts.get()==3{stop.store(true,Ordering::Release);return Ok(())}
            anyhow::bail!("fixture disconnect")
        },|d|delays.push(d.as_secs()));
        assert_eq!(attempts.get(),3);assert_eq!(stats.failures.load(Ordering::Relaxed),2);assert_eq!(delays,[1,2]);
    }
}
