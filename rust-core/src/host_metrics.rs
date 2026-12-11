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
// One sample per five-minute bucket, up to seven days, additionally hard
// bounded to 2016 rows. No interface names or boot identity leave the server.
pub(crate) fn record(c:&mut rusqlite::Connection,db:&Path)->anyhow::Result<()>{
    let v=snapshot(db);
    let boot=fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
    let boot=boot.trim();
    let boot=if boot.len()==36&&boot.bytes().all(|b|b.is_ascii_hexdigit()||b==b'-'){boot}else{""};
    store(c,&v,boot)
}
fn store(c:&mut rusqlite::Connection,v:&Value,boot:&str)->anyhow::Result<()>{
    let ts=v["sample_ts"].as_i64().filter(|t|*t>0).ok_or_else(||anyhow::anyhow!("invalid host sample time"))?;
    let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS host_resource_history(bucket INTEGER PRIMARY KEY, ts INTEGER NOT NULL, boot TEXT NOT NULL, sample_json TEXT NOT NULL) WITHOUT ROWID")?;
    tx.execute("INSERT INTO host_resource_history(bucket,ts,boot,sample_json) VALUES(?1,?2,?3,?4) ON CONFLICT(bucket) DO NOTHING",rusqlite::params![ts/300,ts,boot,v.to_string()])?;
    tx.execute("DELETE FROM host_resource_history WHERE ts<?1 OR ts>?2 OR bucket<(SELECT bucket FROM host_resource_history ORDER BY bucket DESC LIMIT 1 OFFSET 2015)",rusqlite::params![ts.saturating_sub(7*86400),ts])?;
    tx.commit()?;Ok(())
}
fn ratio(n:Option<u64>,d:Option<u64>)->Option<f64>{
    let(n,d)=(n?,d?);(d>0&&n<=d).then(||100.*n as f64/d as f64)
}
fn used(v:&Value,total:&str,free:&str)->Option<f64>{
    let total=v[total].as_u64()?;ratio(total.checked_sub(v[free].as_u64()?),Some(total))
}
fn delta(a:&Value,b:&Value,key:&str)->Option<u64>{a[key].as_u64()?.checked_sub(b[key].as_u64()?)}
pub(crate) fn history(c:&rusqlite::Connection,now:i64)->anyhow::Result<Value>{
    let exists:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='host_resource_history')",[],|r|r.get(0))?;
    if !exists{return Ok(json!({"interval_seconds":300,"retention_days":7,"points":[]}))}
    // Return the most recent 24h, at most 288 samples. Store a week for
    // maintenance and future longer-period queries.
    let mut q=c.prepare("SELECT ts,boot,sample_json FROM host_resource_history WHERE ts BETWEEN ?1 AND ?2 ORDER BY bucket DESC LIMIT 288")?;
    let rows=q.query_map([now.saturating_sub(86400),now],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut prev:Option<(i64,String,Value)>=None;let mut points=vec![];
    for (ts,boot,raw) in rows.into_iter().rev(){
        let v:Value=serde_json::from_str(&raw)?;
        let(mut cpu,mut rx,mut tx)=(None,None,None);
        if let Some((t,b,p))=&prev{
            let secs=ts.saturating_sub(*t);
            if !boot.is_empty()&&*b==boot&&(1..=900).contains(&secs){
                let total=delta(&v,p,"cpu_total_ticks");let idle=delta(&v,p,"cpu_idle_including_iowait_ticks");
                cpu=ratio(total.zip(idle).and_then(|(a,b)|a.checked_sub(b)),total);
                let speed=|k|delta(&v,p,k).map(|n|n as f64/secs as f64/1024.);
                rx=speed("network_rx_bytes");tx=speed("network_tx_bytes");
            }
        }
        points.push(json!({"ts":ts,"cpu":cpu,"ram":used(&v,"memory_total_bytes","memory_available_bytes"),"disk":used(&v,"filesystem_total_bytes","filesystem_available_bytes"),"rx":rx,"tx":tx}));
        prev=Some((ts,boot,v));
    }
    Ok(json!({"interval_seconds":300,"retention_days":7,"points":points}))
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn persistent_history_is_bounded_and_rates_respect_reboot(){
        let mut c=rusqlite::Connection::open_in_memory().unwrap();
        let sample=|ts,total,idle,rx|json!({"sample_ts":ts,"cpu_total_ticks":total,"cpu_idle_including_iowait_ticks":idle,"network_rx_bytes":rx,"network_tx_bytes":0,"memory_total_bytes":100,"memory_available_bytes":25,"filesystem_total_bytes":100,"filesystem_available_bytes":80});
        store(&mut c,&sample(300,100,60,0),"boot-a").unwrap();
        store(&mut c,&sample(301,100,60,0),"boot-a").unwrap();
        store(&mut c,&sample(600,200,100,307200),"boot-a").unwrap();
        store(&mut c,&sample(900,300,140,614400),"boot-b").unwrap();
        let v=history(&c,900).unwrap();let p=v["points"].as_array().unwrap();
        assert_eq!(p.len(),3);assert_eq!(p[1]["cpu"],60.);assert_eq!(p[1]["rx"],1.);
        assert!(p[2]["cpu"].is_null());assert!(p[2]["rx"].is_null());assert_eq!(p[2]["ram"],75.);
        assert!(!v.to_string().contains("boot-"));
        store(&mut c,&sample(1000000,400,200,0),"boot-b").unwrap();
        assert_eq!(c.query_row("SELECT count(*) FROM host_resource_history",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        assert_eq!(history(&c,1000000).unwrap()["points"].as_array().unwrap().len(),1);
    }
    #[test]fn counters_are_nullable_and_units_are_bytes(){
        assert_eq!(kb("MemTotal: 10 kB\n","MemTotal:"),Some(10240));
        assert_eq!(kb("MemTotal: invalid","MemTotal:"),None);
        let v=snapshot(Path::new("/tmp/fixture.sqlite"));
        assert_eq!(v["network_scope"],"host_non_loopback_cumulative");
        assert!(v["core_rss_bytes"].is_number()||v["core_rss_bytes"].is_null());
    }
}
