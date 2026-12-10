//! Non-sensitive Linux counters. No command execution, no extra network traffic.
use serde_json::{json,Value};
use std::{path::Path,fs};
fn kb(text:&str,key:&str)->Option<u64>{
    text.lines().find_map(|l|l.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok()?.checked_mul(1024))
}
pub(crate) fn snapshot(db:&Path)->Value{
    let mem=fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let proc=fs::read_to_string("/proc/self/status").unwrap_or_default();
    let load=fs::read_to_string("/proc/loadavg").ok().and_then(|s|s.split_whitespace().next()?.parse::<f64>().ok()).filter(|v|v.is_finite()&&*v>=0.);
    let cpu=fs::read_to_string("/proc/stat").ok().and_then(|s|{
        let fields=s.lines().next()?.strip_prefix("cpu ")?.split_whitespace().take(8).map(str::parse::<u64>).collect::<std::result::Result<Vec<_>,_>>().ok()?;
        if fields.len()!=8{return None}
        let total=fields.iter().try_fold(0u64,|a,b|a.checked_add(*b))?;
        Some((total,fields[3].checked_add(fields[4])?))
    });
    let disk=db.parent().and_then(|p|rustix::fs::statvfs(p).ok()).and_then(|s|Some((s.f_blocks.checked_mul(s.f_frsize)?,s.f_bavail.checked_mul(s.f_frsize)?)));
    let net=fs::read_to_string("/proc/net/dev").ok().and_then(|s|{
        let(mut rx,mut tx)=(0u64,0u64);let mut count=0;
        for l in s.lines().skip(2){
            let (name,data)=l.split_once(':')?;if name.trim()=="lo"{continue}
            let v=data.split_whitespace().collect::<Vec<_>>();rx=rx.checked_add(v.first()?.parse().ok()?)?;tx=tx.checked_add(v.get(8)?.parse().ok()?)?;count+=1;
        }
        (count>0).then_some((rx,tx))
    });
    json!({"sample_ts":jiff::Timestamp::now().as_second(),"cpu_total_ticks":cpu.map(|v|v.0),"cpu_idle_including_iowait_ticks":cpu.map(|v|v.1),"memory_total_bytes":kb(&mem,"MemTotal:"),"memory_available_bytes":kb(&mem,"MemAvailable:"),"core_rss_bytes":kb(&proc,"VmRSS:"),"load_average_1m":load,"filesystem_total_bytes":disk.map(|v|v.0),"filesystem_available_bytes":disk.map(|v|v.1),"network_rx_bytes":net.map(|v|v.0),"network_tx_bytes":net.map(|v|v.1),"network_scope":"host_non_loopback_cumulative"})
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn counters_are_nullable_and_units_are_bytes(){
        assert_eq!(kb("MemTotal: 10 kB\n","MemTotal:"),Some(10240));
        assert_eq!(kb("MemTotal: invalid","MemTotal:"),None);
        let v=snapshot(Path::new("/tmp/fixture.sqlite"));
        assert_eq!(v["network_scope"],"host_non_loopback_cumulative");
        assert!(v["core_rss_bytes"].is_number()||v["core_rss_bytes"].is_null());
    }
}
