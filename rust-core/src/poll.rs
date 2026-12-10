//! Deterministic scheduler for a single future native controller.
//! Time is monotonic; no sockets or database writes. Only read work is scheduled.
use std::collections::{BTreeMap,BTreeSet};
use std::time::{Duration,Instant};
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Kind{Meter,Local,Gateway,Relay,Climate}
pub(crate) const CLIMATE_INTERVAL_SECONDS:u64=900;
pub(crate) const CLIMATE_FRESH_SECONDS:i64=(CLIMATE_INTERVAL_SECONDS+60) as i64;
impl Kind{fn interval(self)->u64{match self{Self::Meter=>1,Self::Local=>15,Self::Gateway=>90,Self::Relay=>2,Self::Climate=>CLIMATE_INTERVAL_SECONDS}}}
#[derive(Clone,Debug,Eq,PartialEq)]
pub struct Job{pub source:String,pub kind:Kind}
#[derive(Clone,Debug)]
struct Entry{kind:Kind,due:Instant,failures:u32,last_ok:Option<Instant>}
pub struct Poller{entries:BTreeMap<String,Entry>,inflight:Option<Job>,inflight_valid:bool}
impl Default for Poller{fn default()->Self{Self{entries:BTreeMap::new(),inflight:None,inflight_valid:false}}}
impl Poller{
    pub fn reconcile(&mut self,jobs:impl IntoIterator<Item=Job>,now:Instant){
        let mut keep=BTreeSet::new();
        for j in jobs{
            keep.insert(j.source.clone());
            let entry=self.entries.entry(j.source).or_insert(Entry{kind:j.kind,due:now,failures:0,last_ok:None});
            if entry.kind!=j.kind{*entry=Entry{kind:j.kind,due:now,failures:0,last_ok:None}}
        }
        self.entries.retain(|id,_|keep.contains(id));
        if let Some(j)=&self.inflight{
            self.inflight_valid&=self.entries.get(&j.source).is_some_and(|e|e.kind==j.kind);
        }
    }
    /// Discard the timing and freshness of a replaced endpoint, even if its source/kind are unchanged.
    pub(crate) fn invalidate(&mut self,source:&str){
        self.entries.remove(source);
        if self.inflight.as_ref().is_some_and(|j|j.source==source){self.inflight_valid=false;}
    }
    /// After a confirmed switch, bring forward healthy meter reads once.
    /// Preserve failure backoff and unrelated jobs; never schedule a write.
    pub(crate) fn refresh_meters(&mut self,now:Instant){
        for e in self.entries.values_mut(){
            if e.kind==Kind::Meter&&e.failures==0{e.due=e.due.min(now)}
        }
    }
    pub fn next(&mut self,now:Instant)->Option<Job>{
        if self.inflight.is_some(){return None}
        let (id,e)=self.entries.iter().filter(|(_,e)|e.due<=now).min_by_key(|(id,e)|(e.due,*id))?;
        let j=Job{source:id.clone(),kind:e.kind};self.inflight=Some(j.clone());self.inflight_valid=true;Some(j)
    }
    /// A completion applies only to the exact job issued; no retries of commands.
    pub fn finish(&mut self,job:&Job,ok:bool,now:Instant)->bool{
        if self.inflight.as_ref()!=Some(job){return false}
        self.inflight=None;
        if !std::mem::take(&mut self.inflight_valid){return true}
        if let Some(e)=self.entries.get_mut(&job.source){
            if e.kind!=job.kind{return true}
            let delay=if ok{e.failures=0;e.last_ok=Some(now);e.kind.interval()}
                else{e.failures=e.failures.saturating_add(1);if e.kind==Kind::Climate{CLIMATE_INTERVAL_SECONDS}else{15u64.saturating_mul(1u64<<e.failures.saturating_sub(1).min(5)).min(300)}};
            e.due=now+Duration::from_secs(delay);
        }
        true
    }
    pub fn age(&self,source:&str,now:Instant)->Option<Duration>{self.entries.get(source)?.last_ok.map(|t|now.saturating_duration_since(t))}
    pub fn failures(&self,source:&str)->Option<u32>{self.entries.get(source).map(|e|e.failures)}
}
#[cfg(test)]mod tests{
    use super::*;
    fn job(id:&str,kind:Kind)->Job{Job{source:id.into(),kind}}
    #[test]fn bounded_backoff_and_recovery(){
        let start=Instant::now();let mut now=start;let mut p=Poller::default();let j=job("wifi:meter",Kind::Meter);
        p.reconcile([j.clone()],now);
        for (i,delay) in [15,30,60,120,240,300,300].into_iter().enumerate(){
            assert_eq!(p.next(now),Some(j.clone()));assert!(p.next(now).is_none());
            assert!(p.finish(&j,false,now));assert_eq!(p.failures(&j.source),Some(i as u32+1));assert!(p.age(&j.source,now).is_none());
            assert!(p.next(now+Duration::from_secs(delay-1)).is_none());now+=Duration::from_secs(delay);
        }
        assert_eq!(p.next(now),Some(j.clone()));assert!(p.finish(&j,true,now));assert_eq!(p.failures(&j.source),Some(0));
        assert_eq!(p.age(&j.source,now+Duration::from_secs(2)),Some(Duration::from_secs(2)));assert_eq!(p.next(now+Duration::from_secs(1)),Some(j));
    }
    #[test]fn removed_then_reinserted_job_cannot_receive_old_completion(){
        let now=Instant::now();let mut p=Poller::default();let j=job("same",Kind::Meter);
        p.reconcile([j.clone()],now);assert_eq!(p.next(now),Some(j.clone()));
        p.reconcile([],now);p.reconcile([j.clone()],now);
        assert!(p.finish(&j,true,now));assert!(p.age("same",now).is_none());
        assert_eq!(p.next(now),Some(j));
    }
    #[test]fn endpoint_replacement_resets_backoff_and_does_not_apply_old_completion(){
        let now=Instant::now();let mut p=Poller::default();let a=job("a",Kind::Meter);let b=job("b",Kind::Relay);
        p.reconcile([a.clone(),b.clone()],now);
        assert_eq!(p.next(now),Some(a.clone()));assert!(p.finish(&a,false,now));
        assert_eq!(p.failures("a"),Some(1));
        p.invalidate("a");p.reconcile([a.clone(),b.clone()],now);
        assert_eq!(p.failures("a"),Some(0));assert!(p.age("a",now).is_none());
        assert_eq!(p.next(now),Some(a.clone()));
        p.invalidate("a");p.reconcile([a.clone(),b.clone()],now);
        assert!(p.finish(&a,true,now));assert!(p.age("a",now).is_none());
        assert_eq!(p.next(now),Some(a));
    }
    #[test]fn expedited_meter_read_preserves_backoff_and_unrelated_jobs(){
        let now=Instant::now();let mut p=Poller::default();
        let a=job("a",Kind::Meter);let b=job("b",Kind::Meter);let r=job("r",Kind::Relay);
        p.reconcile([a.clone(),b.clone(),r.clone()],now);
        assert_eq!(p.next(now),Some(a.clone()));p.finish(&a,true,now);
        assert_eq!(p.next(now),Some(b.clone()));p.finish(&b,false,now);
        assert_eq!(p.next(now),Some(r.clone()));p.finish(&r,true,now);
        p.refresh_meters(now);assert_eq!(p.next(now),Some(a.clone()));p.finish(&a,true,now);
        assert!(p.next(now).is_none());assert_eq!(p.failures("b"),Some(1));
        assert_eq!(p.entries["r"].due,now+Duration::from_secs(2));
    }
    #[test]fn one_inflight_and_fairness(){
        let now=Instant::now();let mut p=Poller::default();let a=job("a",Kind::Meter);let b=job("b",Kind::Relay);
        p.reconcile([a.clone(),b.clone()],now);assert_eq!(p.next(now),Some(a.clone()));assert!(!p.finish(&b,true,now));assert!(p.next(now).is_none());
        assert!(p.finish(&a,true,now));assert_eq!(p.next(now),Some(b.clone()));p.reconcile([a.clone()],now);assert!(p.finish(&b,false,now));assert!(p.failures("b").is_none());
        assert_eq!(p.next(now+Duration::from_secs(1)),Some(a));
    }
}
