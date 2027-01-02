//! One priority reservation for an explicit relay request. Waiting for the lock
//! is not a device retry; no packet is emitted here.
use std::{sync::{Mutex,MutexGuard,TryLockError,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};
#[derive(Default)]
pub(crate) struct Controller{inner:Mutex<()>,reserved:AtomicBool,metadata_waiting:AtomicBool,refresh_meters:AtomicBool,frozen:AtomicBool}
struct Reservation<'a>(&'a AtomicBool);
impl Drop for Reservation<'_>{fn drop(&mut self){self.0.store(false,Ordering::Release)}}
pub(crate) struct CommandGuard<'a>{_guard:MutexGuard<'a,()>,_reservation:Reservation<'a>}
impl Controller{
    pub(crate) fn request_meter_refresh(&self){self.refresh_meters.store(true,Ordering::Release)}
    pub(crate) fn take_meter_refresh(&self)->bool{self.refresh_meters.swap(false,Ordering::AcqRel)}

    pub(crate) fn try_lock(&self)->Result<MutexGuard<'_,()>,TryLockError<MutexGuard<'_,()>>>{
        if self.frozen.load(Ordering::Acquire)||self.reserved.load(Ordering::Acquire)||self.metadata_waiting.load(Ordering::Acquire){return Err(TryLockError::WouldBlock)}
        let guard=self.inner.try_lock()?;
        if self.frozen.load(Ordering::Acquire)||self.reserved.load(Ordering::Acquire)||self.metadata_waiting.load(Ordering::Acquire){return Err(TryLockError::WouldBlock)}
        Ok(guard)
    }
    // Short local database mutations may wait for the current poll to finish.
    // A separate reservation prevents poll starvation without taking the
    // explicit command/update reservation. Physical commands retain priority.
    pub(crate) fn metadata(&self,limit:Duration)->Option<MutexGuard<'_,()>>{
        if self.frozen.load(Ordering::Acquire){return None}
        let deadline=Instant::now()+limit;
        loop {
            if self.frozen.load(Ordering::Acquire){return None}
            if self.metadata_waiting.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).is_ok(){break}
            let left=deadline.saturating_duration_since(Instant::now());
            if left.is_zero(){return None}
            std::thread::sleep(left.min(Duration::from_millis(10)));
            if Instant::now()>=deadline{return None}
        }
        let _reservation=Reservation(&self.metadata_waiting);
        loop{
            if self.frozen.load(Ordering::Acquire){return None}
            if !self.reserved.load(Ordering::Acquire){
                match self.inner.try_lock(){
                    Ok(guard)=>{
                        if self.frozen.load(Ordering::Acquire){return None}
                        if !self.reserved.load(Ordering::Acquire){return Some(guard)}
                    },
                    Err(TryLockError::Poisoned(_))=>return None,
                    Err(TryLockError::WouldBlock)=>{}
                }
            }
            let left=deadline.saturating_duration_since(Instant::now());
            if left.is_zero(){return None}
            std::thread::sleep(left.min(Duration::from_millis(10)));
            if Instant::now()>=deadline{return None}
        }
    }
    pub(crate) fn freeze(&self, _guard:&CommandGuard<'_>){self.frozen.store(true,Ordering::Release)}
    pub(crate) fn unfreeze(&self, _guard:&CommandGuard<'_>){self.frozen.store(false,Ordering::Release)}
    // Only the owner-confirmed update watcher calls this after a confirmed pre-install failure.
    pub(crate) fn thaw_failed_download(&self){self.frozen.store(false,Ordering::Release)}
    pub(crate) fn command(&self,limit:Duration)->Option<CommandGuard<'_>>{
        if self.frozen.load(Ordering::Acquire){return None}
        if self.reserved.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).is_err(){return None}
        let reservation=Reservation(&self.reserved);
        let deadline=Instant::now()+limit;
        loop{
            match self.inner.try_lock(){
                Ok(guard)=>{if self.frozen.load(Ordering::Acquire){return None}return Some(CommandGuard{_guard:guard,_reservation:reservation})},
                Err(TryLockError::Poisoned(_))=>return None,
                Err(TryLockError::WouldBlock)=>{}
            }
            let left=deadline.saturating_duration_since(Instant::now());
            if left.is_zero(){return None}
            std::thread::sleep(left.min(Duration::from_millis(10)));
            if Instant::now()>=deadline{return None}
        }
    }
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn pending_command_has_priority_and_only_one_reservation(){
        let c=Controller::default();let poll=c.try_lock().unwrap();
        std::thread::scope(|s|{
            let command=s.spawn(||{let _g=c.command(Duration::from_secs(2)).expect("gets priority");assert!(c.try_lock().is_err());assert!(c.command(Duration::ZERO).is_none());});
            let deadline=Instant::now()+Duration::from_secs(1);
            while !c.reserved.load(Ordering::Acquire){assert!(Instant::now()<deadline);std::thread::yield_now()}
            assert!(c.command(Duration::ZERO).is_none());
            drop(poll);
            command.join().unwrap();
        });
        assert!(c.try_lock().is_ok());
    }
    #[test]fn frozen_controller_denies_reads_and_commands(){
        let c=Controller::default();
        let g=c.command(Duration::ZERO).unwrap();c.freeze(&g);drop(g);
        assert!(c.try_lock().is_err());assert!(c.command(Duration::ZERO).is_none());
    }
    #[test]fn failed_download_releases_its_freeze(){
        let c=Controller::default();let g=c.command(Duration::ZERO).unwrap();
        c.freeze(&g);drop(g);assert!(c.command(Duration::ZERO).is_none());
        c.thaw_failed_download();assert!(c.command(Duration::ZERO).is_some());
    }
    #[test]fn camera_metadata_waits_for_poll_and_releases_reservation(){
        let c=Controller::default();let poll=c.try_lock().unwrap();
        std::thread::scope(|s|{
            let waiter=s.spawn(||{let _g=c.metadata(Duration::from_secs(2)).expect("metadata obtains lock");assert!(c.try_lock().is_err());});
            let deadline=Instant::now()+Duration::from_secs(1);
            while !c.metadata_waiting.load(Ordering::Acquire){assert!(Instant::now()<deadline);std::thread::yield_now()}
            assert!(c.try_lock().is_err());assert!(c.metadata(Duration::ZERO).is_none());
            drop(poll);waiter.join().unwrap();
        });
        assert!(!c.metadata_waiting.load(Ordering::Acquire));assert!(c.try_lock().is_ok());
    }
    #[test]fn concurrent_metadata_waiters_serialize_without_immediate_conflict(){
        let c=Controller::default();let poll=c.try_lock().unwrap();
        std::thread::scope(|s|{
            let first=s.spawn(||{let _g=c.metadata(Duration::from_secs(2)).expect("first metadata waits");std::thread::sleep(Duration::from_millis(30));});
            let deadline=Instant::now()+Duration::from_secs(1);
            while !c.metadata_waiting.load(Ordering::Acquire){assert!(Instant::now()<deadline);std::thread::yield_now()}
            let second=s.spawn(||c.metadata(Duration::from_secs(2)).is_some());
            std::thread::sleep(Duration::from_millis(30));drop(poll);
            first.join().unwrap();assert!(second.join().unwrap());
        });
        assert!(!c.metadata_waiting.load(Ordering::Acquire));
    }
    #[test]fn explicit_command_precedes_waiting_metadata(){
        let c=Controller::default();let poll=c.try_lock().unwrap();
        let order=Mutex::new(Vec::new());
        std::thread::scope(|s|{
            let meta=s.spawn(||{let _g=c.metadata(Duration::from_secs(2)).unwrap();order.lock().unwrap().push("metadata");});
            let deadline=Instant::now()+Duration::from_secs(1);
            while !c.metadata_waiting.load(Ordering::Acquire){assert!(Instant::now()<deadline);std::thread::yield_now()}
            let command=s.spawn(||{let _g=c.command(Duration::from_secs(2)).unwrap();order.lock().unwrap().push("command");});
            while !c.reserved.load(Ordering::Acquire){assert!(Instant::now()<deadline);std::thread::yield_now()}
            drop(poll);command.join().unwrap();meta.join().unwrap();
        });
        assert_eq!(*order.lock().unwrap(),vec!["command","metadata"]);
    }
    #[test]fn metadata_timeout_and_freeze_fail_closed(){
        let c=Controller::default();let poll=c.try_lock().unwrap();
        assert!(c.metadata(Duration::from_millis(20)).is_none());assert!(!c.metadata_waiting.load(Ordering::Acquire));drop(poll);
        let g=c.command(Duration::ZERO).unwrap();c.freeze(&g);drop(g);
        assert!(c.metadata(Duration::ZERO).is_none());assert!(c.try_lock().is_err());assert!(c.command(Duration::ZERO).is_none());
    }
    #[test]fn device_label_metadata_waits_within_300ms_budget(){
        let c=Controller::default();let poll=c.try_lock().unwrap();
        std::thread::scope(|scope|{
            let waiter=scope.spawn(||c.metadata(Duration::from_millis(300)).is_some());
            let deadline=Instant::now()+Duration::from_millis(200);
            while !c.metadata_waiting.load(Ordering::Acquire){
                assert!(Instant::now()<deadline,"metadata did not begin waiting");
                std::thread::yield_now();
            }
            drop(poll);
            assert!(waiter.join().unwrap(),"metadata must succeed after poll releases");
        });
        assert!(!c.metadata_waiting.load(Ordering::Acquire));
    }
    #[test]fn device_label_metadata_times_out_without_leaking_reservation(){
        let c=Controller::default();let poll=c.try_lock().unwrap();
        assert!(c.metadata(Duration::from_millis(30)).is_none());
        assert!(!c.metadata_waiting.load(Ordering::Acquire));
        drop(poll);
        assert!(c.metadata(Duration::from_millis(300)).is_some());
    }
    #[test]fn refresh_requests_coalesce(){
        let c=Controller::default();assert!(!c.take_meter_refresh());
        c.request_meter_refresh();c.request_meter_refresh();assert!(c.take_meter_refresh());assert!(!c.take_meter_refresh());
    }
    #[test]fn timeout_releases_reservation_without_action(){
        let c=Controller::default();let poll=c.try_lock().unwrap();
        assert!(c.command(Duration::from_millis(20)).is_none());assert!(!c.reserved.load(Ordering::Acquire));
        drop(poll);assert!(c.try_lock().is_ok());
    }
}
