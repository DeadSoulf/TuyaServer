//! Continuous native cache polling on an explicitly isolated private SQLite copy.
use crate::{
    cache::{Cache, Identity, Observation},
    control::Network,
    poll::{Job, Kind, Poller},
    storage::Storage,
    tuya_tcp::{read_gateway, read_sample},
    vault::Vault,
};
use anyhow::{bail, Result};
use rustix::fs::{flock, open, FlockOperation, Mode, OFlags};
use std::{
    collections::BTreeMap,
    fs::File,
    net::Ipv4Addr,
    os::unix::fs::MetadataExt,
    path::Path,
    thread,
    time::{Duration, Instant},
};
#[derive(Default, serde::Serialize)]
struct Timing {
    attempts: u64,
    total_ms: u64,
    max_ms: u64,
    last_ms: u64,
    gaps: u64,
    total_gap_ms: u64,
    max_gap_ms: u64,
}
impl Timing {
    fn record(&mut self, elapsed: Duration, gap: Option<Duration>) {
        let ms = elapsed.as_millis().min(u64::MAX as u128) as u64;
        self.attempts = self.attempts.saturating_add(1);
        self.total_ms = self.total_ms.saturating_add(ms);
        self.max_ms = self.max_ms.max(ms);
        self.last_ms = ms;
        if let Some(gap) = gap {
            let ms = gap.as_millis().min(u64::MAX as u128) as u64;
            self.gaps = self.gaps.saturating_add(1);
            self.total_gap_ms = self.total_gap_ms.saturating_add(ms);
            self.max_gap_ms = self.max_gap_ms.max(ms);
        }
    }
}
// Optional phase queries that repeatedly yield no DP6 must not consume every
// normal status cycle. A direct phase report is always accepted, even in cooldown.
#[derive(Default)]
struct PhaseRetry {
    next: BTreeMap<String, (Instant, u32)>,
}
impl PhaseRetry {
    fn due(&self, source: &str, now: Instant) -> bool {
        self.next.get(source).is_none_or(|(t, _)| now >= *t)
    }
    fn observe(&mut self, source: &str, probe: bool, has_phase: bool, now: Instant) {
        if has_phase {
            self.next.remove(source);
        } else if probe {
            let misses = self
                .next
                .get(source)
                .map_or(0, |(_, n)| *n)
                .saturating_add(1);
            let secs = (15u64 << misses.saturating_sub(1).min(5)).min(300);
            self.next
                .insert(source.to_owned(), (now + Duration::from_secs(secs), misses));
        }
    }
    fn retain(&mut self, targets: &BTreeMap<String, Endpoint>) {
        self.next.retain(|s, _| targets.contains_key(s));
    }
}
#[derive(PartialEq, Eq)]
struct Endpoint {
    job: Job,
    did: String,
    address: Ipv4Addr,
    version: String,
    category: String,
    model: String,
    product: String,
    encrypted: Vec<u8>,
    cid: Option<String>,
}
// Source identifiers are stable, but address, protocol, key or profile may change.
fn reconcile_targets(
    poll: &mut Poller,
    phase: &mut PhaseRetry,
    old: &BTreeMap<String, Endpoint>,
    new: &BTreeMap<String, Endpoint>,
    now: Instant,
) {
    for (source, endpoint) in new {
        if old.get(source).is_some_and(|previous| previous != endpoint) {
            poll.invalidate(source);
            phase.next.remove(source);
        }
    }
    phase.retain(new);
    poll.reconcile(new.values().map(|e| e.job.clone()), now);
}
fn valid(s: &str, child: bool) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-') || (child && b == b':'))
}
fn valid_poll_identity(kind: Kind, cid: Option<&str>) -> bool {
    match kind {
        Kind::Relay | Kind::Climate => cid.is_some_and(|id| valid(id, true)),
        Kind::Meter | Kind::Local | Kind::Gateway => cid.is_none(),
    }
}
fn inventory(db: &Storage, networks: &[Network]) -> Result<BTreeMap<String, Endpoint>> {
    let mut out = BTreeMap::new();
    let mut q=db.connection().prepare("SELECT id,COALESCE(category,''),COALESCE(model,''),COALESCE(product,''),address,version,local_key FROM devices WHERE local_key IS NOT NULL AND version IN ('3.4','3.5') ORDER BY id")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let did: String = r.get(0)?;
        let category: String = r.get(1)?;
        let model: String = r.get(2)?;
        let product: String = r.get(3)?;
        let Some(addr) = r
            .get::<_, Option<String>>(4)?
            .and_then(|x| x.parse::<Ipv4Addr>().ok())
        else {
            continue;
        };
        if !valid(&did, false) || !crate::edge_transport::allowed_device_address(networks,&did,addr) {
            continue;
        }
        let version: String = r.get(5)?;
        let encrypted: Vec<u8> = r.get(6)?;
        let kind = if category == "wg2" {
            Kind::Gateway
        } else if matches!(
            model.as_str(),
            "TO-Q-SY1-JWT" | "TO-Q-SYS-JWT" | "KWS-306WF"
        ) {
            Kind::Meter
        } else {
            Kind::Local
        };
        let source = format!("wifi:{did}");
        out.insert(
            source.clone(),
            Endpoint {
                job: Job { source, kind },
                did: did.clone(),
                address: addr,
                version: version.clone(),
                category: category.clone(),
                model: model.clone(),
                product: product.clone(),
                encrypted: encrypted.clone(),
                cid: None,
            },
        );
        if kind == Kind::Gateway {
            // Mains relays remain scheduled even if gateway scan fails or reports offline.
            // A known battery climate sensor is polled only when explicitly online (15 min).
            let mut q=db.connection().prepare("SELECT cid,category FROM zigbee_nodes WHERE gateway_id=?1 AND ((category='kg' AND product='LnAjU2Xj3hTvIHQ1') OR (online=1 AND category='wsdcg' AND product='vtA4pDd6PLUZzXgZ')) ORDER BY cid")?;
            for row in q.query_map([&did], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                let (cid, cat) = row?;
                if !valid(&cid, true) {
                    continue;
                }
                let source = format!("zigbee:{did}/{cid}");
                let kind = if cat == "kg" {
                    Kind::Relay
                } else {
                    Kind::Climate
                };
                out.insert(
                    source.clone(),
                    Endpoint {
                        job: Job { source, kind },
                        did: did.clone(),
                        address: addr,
                        version: version.clone(),
                        category: category.clone(),
                        model: model.clone(),
                        product: product.clone(),
                        encrypted: encrypted.clone(),
                        cid: Some(cid),
                    },
                );
            }
        }
    }
    Ok(out)
}
fn lock(path: &Path) -> Result<File> {
    let fd = open(
        path,
        OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )?;
    let f = File::from(fd);
    let m = f.metadata()?;
    if !m.is_file()
        || m.nlink() != 1
        || m.uid() != rustix::process::getuid().as_raw()
        || m.mode() & 0o077 != 0
    {
        bail!("invalid controller lock")
    }
    flock(&f, FlockOperation::NonBlockingLockExclusive)?;
    Ok(f)
}
pub(crate) fn lock_private(parent: &Path) -> Result<File> {
    let m = std::fs::symlink_metadata(parent)?;
    if !m.is_dir() || m.uid() != rustix::process::getuid().as_raw() || m.mode() & 0o077 != 0 {
        bail!("pilot directory must be private")
    }
    lock(&parent.join("rust-controller.lock"))
}
/// Pilot only: a private copy named rust-pilot.sqlite, in an explicitly private
/// directory. Python must be stopped for physical access; file lock coordinates
/// native processes only until Python participates. No physical writes.
pub fn run(
    path: &Path,
    key: &Path,
    networks: &[Network],
    seconds: u64,
) -> Result<serde_json::Value> {
    if networks.is_empty() || seconds > 3600 {
        bail!("invalid network or duration")
    }
    if path.file_name().and_then(|x| x.to_str()) != Some("rust-pilot.sqlite") {
        bail!("only rust-pilot.sqlite is supported")
    }
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("missing pilot directory"))?;
    let _lock = lock_private(parent)?;
    let mut result = run_owned(
        path,
        key,
        networks,
        seconds,
        &std::sync::atomic::AtomicBool::new(false),
        &crate::controller_lock::Controller::default(),
        None,
    )?;
    result["status"] = serde_json::json!("ok");
    Ok(result)
}
pub(crate) fn run_owned(
    path: &Path,
    key: &Path,
    networks: &[Network],
    seconds: u64,
    stop: &std::sync::atomic::AtomicBool,
    serial: &crate::controller_lock::Controller,
    metrics: Option<&std::sync::Mutex<serde_json::Value>>,
) -> Result<serde_json::Value> {
    let mut cache = Cache::open(path)?;
    let db = Storage::open(path)?;
    let vault = Vault::open(key)?;
    let start = Instant::now();
    let epoch_start = jiff::Timestamp::now().as_second().saturating_add(1);
    let mut poll = Poller::default();
    let mut targets = inventory(&db, networks)?;
    // A new production installation can start before devices are registered.
    poll.reconcile(targets.values().map(|e| e.job.clone()), start);
    let mut discovery = if std::env::var("TUYA_RUST_PASSIVE_DISCOVERY").as_deref() == Ok("1") {
        Some(crate::discovery::Discovery::open()?)
    } else {
        None
    };
    let mut recovered = 0u64;
    let (mut queue_at, mut queue_completed, mut queue_errors) = (None, 0u64, 0u64);
    let (mut host_at, mut host_errors) = (None, 0u64);
    let listener_id = std::env::var("TUYA_EXPERIMENTAL_ZIGBEE_LISTENER_GATEWAY")
        .ok()
        .filter(|s| !s.is_empty());
    if listener_id.as_ref().is_some_and(|id| {
        !valid(id, false)
            || seconds == 0
            || path.file_name().and_then(|p| p.to_str()) != Some("rust-pilot.sqlite")
    }) {
        bail!("persistent Zigbee listener requires finite isolated pilot")
    }
    let mut listener: Option<crate::zigbee_listener::Listener> = None;
    let mut listener_at = None;
    let mut listener_errors = 0u64;

    let alerts = std::env::var("TUYA_RUST_ALERTS").as_deref() == Ok("1");
    let mut alert_at = None;
    let mut alert_events = 0usize;
    let mut compound_errors = 0u64;
    let mut refreshed = start;
    let mut pruned = None;
    let (mut ok, mut failed, mut stale) = (0u64, 0u64, 0u64);
    let mut stats: BTreeMap<&str, [u64; 3]> = BTreeMap::new();
    let mut timing: BTreeMap<&str, Timing> = BTreeMap::new();
    let mut last_report = None;
    let mut last_log = None;
    let mut invalid_keys = 0u64;
    let auto_reports = std::env::var("TUYA_RUST_ZIGBEE_REPORTS").as_deref() == Ok("1");
    let (mut reports_recorded, mut report_errors) = (0u64, 0u64);
    let mut phase_reports = 0u64;
    let mut phase_retry = PhaseRetry::default();
    let (mut phase_probe_cycles, mut phase_status_cycles) = (0u64, 0u64);
    let report = |elapsed: u64,
                  ok: u64,
                  failed: u64,
                  stale: u64,
                  invalid_keys: u64,
                  phase_reports: u64,
                  jobs: usize,
                  recovered: u64,
                  alert_events: usize,
                  stats: &BTreeMap<&str, [u64; 3]>| {
        serde_json::json!({"status":if ok==0{"waiting_for_confirmed_reads"}else{"running"},"uptime_seconds":elapsed,"successful_cache_updates":ok,"failed_reads_recorded":failed,"skipped_updates":stale,"invalid_key_attempts":invalid_keys,"confirmed_phase_reports":phase_reports,"configured_jobs":jobs,"recovered_addresses":recovered,"alert_events":alert_events,"by_kind_success_failure_skipped":stats})
    };
    loop {
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            break;
        }
        let now = Instant::now();
        if seconds > 0 && now.duration_since(start) >= Duration::from_secs(seconds) {
            break;
        }
        if last_report.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(5)) {
            let mut value = report(
                now.duration_since(start).as_secs(),
                ok,
                failed,
                stale,
                invalid_keys,
                phase_reports,
                targets.len(),
                recovered,
                alert_events,
                &stats,
            );
            value["reported_at"] = serde_json::json!(jiff::Timestamp::now().as_second());
            value["zigbee_auto_reports"] = serde_json::json!(reports_recorded);
            value["zigbee_report_errors"] = serde_json::json!(report_errors);
            value["zigbee_auto_reports_enabled"] = serde_json::json!(auto_reports);
            value["compound_errors"] = serde_json::json!(compound_errors);
            value["host_history_errors"] = serde_json::json!(host_errors);
            value["zigbee_listener"] = listener
                .as_ref()
                .map(|l| l.status())
                .unwrap_or(serde_json::json!({"enabled":false}));
            value["zigbee_listener_errors"] = serde_json::json!(listener_errors);
            value["queue_completed"] = serde_json::json!(queue_completed);
            value["queue_errors"] = serde_json::json!(queue_errors);
            value["by_kind_timing"] = serde_json::json!(&timing);
            value["phase_probe_cycles"] = serde_json::json!(phase_probe_cycles);
            value["phase_status_cycles"] = serde_json::json!(phase_status_cycles);
            if let Some(shared) = metrics {
                *shared
                    .lock()
                    .map_err(|_| anyhow::anyhow!("metrics lock poisoned"))? = value.clone()
            }
            if last_log.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(60)) {
                println!(
                    "{}",
                    serde_json::json!({"kind":"poll_progress","metrics":value})
                );
                last_log = Some(now);
            }
            last_report = Some(now);
        }
        // Same lock covers discovery, status reads, SQLite commits and complete
        // manual control transactions. Do not hold it during idle sleep.
        let guard = match serial.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::WouldBlock) => {
                thread::sleep(Duration::from_millis(50));
                continue;
            }
            Err(_) => bail!("controller lock poisoned"),
        };
        if let Some(did) = &listener_id {
            if listener_at.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(5)) {
                let next = targets
                    .get(&format!("wifi:{did}"))
                    .filter(|e| e.job.kind == Kind::Gateway)
                    .and_then(|e| {
                        let profiles =
                            crate::scene_values::diagnostic_profiles(db.connection(), did).ok()?;
                        if profiles.is_empty() {
                            return None;
                        }
                        Some(crate::zigbee_listener::Config {
                            did: did.clone(),
                            address: e.address,
                            version: e.version.clone(),
                            encrypted: e.encrypted.clone(),
                            model: e.model.clone(),
                            product: e.product.clone(),
                            profiles,
                        })
                    });
                if listener.as_ref().map(|l| &l.config) != next.as_ref()
                    || listener.as_ref().is_some_and(|l| !l.alive())
                {
                    listener.take();
                    if let Some(config) = next {
                        match vault
                            .local_key(&config.encrypted)
                            .and_then(|key| crate::zigbee_listener::Listener::start(config, key))
                        {
                            Ok(l) => listener = Some(l),
                            Err(_) => listener_errors = listener_errors.saturating_add(1),
                        }
                    }
                }
                listener_at = Some(now);
            }
            if let Some(l) = &listener {
                let e = &l.config;
                let address = e.address.to_string();
                let id = Identity {
                    did: &e.did,
                    address: &address,
                    version: &e.version,
                    encrypted: &e.encrypted,
                    category: "wg2",
                    model: &e.model,
                    product: &e.product,
                };
                let reports = l.drain();
                if !reports.is_empty() {
                    match cache.auto_reports(&id, &e.profiles, &reports) {
                        Ok(n) => reports_recorded = reports_recorded.saturating_add(n as u64),
                        Err(_) => listener_errors = listener_errors.saturating_add(1),
                    }
                }
            }
        }
        if host_at.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(300)) {
            if crate::host_metrics::record(cache.writer(), path).is_err() {
                host_errors = host_errors.saturating_add(1)
            }
            host_at = Some(now);
        }
        if queue_at.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(5)) {
            match crate::event_queue::drain(cache.writer(), jiff::Timestamp::now().as_second()) {
                Ok(n) => queue_completed = queue_completed.saturating_add(n as u64),
                Err(_) => queue_errors = queue_errors.saturating_add(1),
            }
            queue_at = Some(now);
        }
        if pruned.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(86400)) {
            let epoch = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs() as i64;
            cache.prune(epoch)?;
            pruned = Some(now);
        }
        if alerts && alert_at.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(30)) {
            let camera_stats = crate::frigate::alert_stats(cache.writer());
            let epoch = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs() as i64;
            let mut tx = cache
                .writer()
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let mut values = crate::automation::alert_catalog_since(&tx, epoch, true, epoch_start)?;
            if let Some(rows) = camera_stats {
                crate::automation::apply_camera_stats(&mut values, &rows);
            }
            if std::env::var("TUYA_RUST_COMBINED_YANDEX").as_deref() == Ok("1")
                || path.parent().is_some_and(crate::yandex::live_enabled)
            {
                if let Some(parent) = path.parent() {
                    if let Ok(cloud) = crate::automation::cloud_alerts(
                        &tx,
                        &vault,
                        &parent.join("yandex_inventory.enc"),
                        epoch,
                        Some(epoch_start),
                    ) {
                        values.extend(cloud);
                    }
                }
            }
            alert_events += crate::automation::evaluate(&tx, epoch, &values)?;
            // An invalid compound rule must not stop the existing poller or notifications.
            {
                let sp = tx.savepoint()?;
                match crate::automation::compound_evaluate(&sp, epoch, &values)
                    .and_then(|n| Ok(n + crate::scheduled::simulate_due(&sp, epoch, epoch_start)?))
                {
                    Ok(n) => {
                        sp.commit()?;
                        alert_events += n;
                    }
                    Err(_) => {
                        sp.finish()?;
                        compound_errors = compound_errors.saturating_add(1);
                    }
                }
            }
            tx.commit()?;
            alert_at = Some(now);
        }
        if now.duration_since(refreshed) >= Duration::from_secs(5) {
            if let Some(discovery) = &mut discovery {
                if discovery.recover(&db, cache.writer(), &vault, networks)? {
                    recovered += 1;
                }
            }
            let next_targets = inventory(&db, networks)?;
            reconcile_targets(&mut poll, &mut phase_retry, &targets, &next_targets, now);
            targets = next_targets;
            refreshed = now;
        }
        if serial.take_meter_refresh() {
            poll.refresh_meters(now)
        }
        let Some(j) = poll.next(now) else {
            drop(guard);
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        // Read target metadata again under the shared lock; the inventory
        // may have changed during a previous control or discovery operation.
        let e = targets
            .get(&j.source)
            .ok_or_else(|| anyhow::anyhow!("target missing"))?;
        let address = e.address.to_string();
        let id = Identity {
            did: &e.did,
            address: &address,
            version: &e.version,
            encrypted: &e.encrypted,
            category: &e.category,
            model: &e.model,
            product: &e.product,
        };
        // Revalidate the identity before any packet, not merely at cache commit:
        // registry/key changes may have happened since the last reconciliation.
        let current:bool=db.connection().query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND address=?2 AND version=?3 AND local_key=?4 AND COALESCE(category,'')=?5 AND COALESCE(model,'')=?6 AND COALESCE(product,'')=?7)",rusqlite::params![id.did,id.address,id.version,id.encrypted,id.category,id.model,id.product],|r|r.get(0))?;
        let child_current = if let Some(cid) = e.cid.as_deref() {
            db.connection().query_row("SELECT EXISTS(SELECT 1 FROM zigbee_nodes WHERE gateway_id=?1 AND cid=?2 AND ((?3='relay' AND category='kg' AND product='LnAjU2Xj3hTvIHQ1') OR (?3='climate' AND category='wsdcg' AND product='vtA4pDd6PLUZzXgZ' AND online=1)))",rusqlite::params![id.did,cid,if j.kind==Kind::Relay{"relay"}else{"climate"}],|r|r.get::<_,bool>(0))?
        } else {
            true
        };
        if !current
            || !child_current
            || e.job.kind != j.kind
            || !valid_poll_identity(j.kind, e.cid.as_deref())
        {
            stale += 1;
            poll.finish(&j, false, Instant::now());
            let next_targets = inventory(&db, networks)?;
            reconcile_targets(
                &mut poll,
                &mut phase_retry,
                &targets,
                &next_targets,
                Instant::now(),
            );
            targets = next_targets;
            continue;
        }
        let began = Instant::now();
        let profiles =
            if auto_reports && matches!(j.kind, Kind::Gateway | Kind::Relay | Kind::Climate) {
                match crate::scene_values::diagnostic_profiles(db.connection(), &e.did) {
                    Ok(p) => p,
                    Err(_) => {
                        report_errors += 1;
                        Default::default()
                    }
                }
            } else {
                Default::default()
            };
        let (success, applied) = match (j.kind, vault.local_key(&e.encrypted)) {
            (kind, Ok(key))
                if !profiles.is_empty()
                    && matches!(kind, Kind::Gateway | Kind::Relay | Kind::Climate) =>
            {
                let known = profiles.keys().cloned().collect();
                let cid = e.cid.as_deref();
                let read =
                    crate::tuya_tcp::read_poll_reports(e.address, &e.version, key, cid, &known);
                let (success, applied, reports) = match (kind, cid, read) {
                    (Kind::Gateway, _, Ok((v, reports))) => {
                        let nodes: BTreeMap<String, bool> = serde_json::from_value(v)?;
                        (
                            true,
                            cache.apply(&id, Observation::Gateway(&nodes))?,
                            reports,
                        )
                    }
                    (Kind::Relay, Some(cid), Ok((dp, reports))) if dp["1"].is_boolean() => (
                        true,
                        cache.apply(&id, Observation::Relay(cid, &dp))?,
                        reports,
                    ),
                    (Kind::Climate, Some(cid), Ok((dp, reports)))
                        if dp["103"].as_i64().is_some_and(|v| (-20..=60).contains(&v))
                            || dp["101"].as_i64().is_some_and(|v| (0..=100).contains(&v)) =>
                    {
                        (
                            true,
                            cache.apply(&id, Observation::Climate(cid, &dp))?,
                            reports,
                        )
                    }
                    (Kind::Gateway, _, _) => {
                        (false, cache.apply(&id, Observation::GatewayFailed)?, vec![])
                    }
                    (Kind::Relay, Some(cid), _) => (
                        false,
                        cache.apply(&id, Observation::RelayFailed(cid))?,
                        vec![],
                    ),
                    (Kind::Climate, Some(cid), _) => (
                        false,
                        cache.apply(&id, Observation::ClimateFailed(cid))?,
                        vec![],
                    ),
                    _ => bail!("invalid poll target"),
                };
                if applied && !reports.is_empty() {
                    match cache.auto_reports(&id, &profiles, &reports) {
                        Ok(n) => reports_recorded += n as u64,
                        Err(_) => report_errors += 1,
                    }
                }
                (success, applied)
            }

            (Kind::Gateway, Ok(key)) => match read_gateway(e.address, &e.version, key) {
                Ok(nodes) => (true, cache.apply(&id, Observation::Gateway(&nodes))?),
                Err(_) => (false, cache.apply(&id, Observation::GatewayFailed)?),
            },
            (Kind::Relay, Ok(key)) => {
                let cid = e
                    .cid
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("missing child"))?;
                match read_sample(e.address, &e.version, key, Some(cid)) {
                    Ok(dp) if dp.get("1").and_then(serde_json::Value::as_bool).is_some() => {
                        (true, cache.apply(&id, Observation::Relay(cid, &dp))?)
                    }
                    _ => (false, cache.apply(&id, Observation::RelayFailed(cid))?),
                }
            }
            (Kind::Climate, Ok(key)) => {
                let cid = e
                    .cid
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("missing child"))?;
                match read_sample(e.address, &e.version, key, Some(cid)) {
                    Ok(dp)
                        if dp
                            .get("103")
                            .and_then(serde_json::Value::as_i64)
                            .is_some_and(|v| (-20..=60).contains(&v))
                            || dp
                                .get("101")
                                .and_then(serde_json::Value::as_i64)
                                .is_some_and(|v| (0..=100).contains(&v)) =>
                    {
                        (true, cache.apply(&id, Observation::Climate(cid, &dp))?)
                    }
                    _ => (false, cache.apply(&id, Observation::ClimateFailed(cid))?),
                }
            }
            (Kind::Meter, Ok(key))
                if e.model == "TO-Q-SYS-JWT"
                    && e.product == "npz3qtdolailwnw3"
                    && e.category == "dlq" =>
            {
                let probe = phase_retry.due(&j.source, began);
                if probe {
                    phase_probe_cycles += 1
                } else {
                    phase_status_cycles += 1
                }
                match crate::tuya_tcp::read_sys_sample(e.address, &e.version, key, probe) {
                    Ok(dp) => {
                        let applied = cache.apply(&id, Observation::SysFresh(&dp))?;
                        let has_phase = dp.get("6").and_then(crate::sampling::phase).is_some();
                        phase_retry.observe(&j.source, probe, applied && has_phase, Instant::now());
                        if applied && has_phase {
                            phase_reports += 1;
                        }
                        (true, applied)
                    }
                    Err(_) => (false, cache.apply(&id, Observation::LocalFailed)?),
                }
            }
            (_, Ok(key)) => match read_sample(e.address, &e.version, key, None) {
                Ok(dp) => (true, cache.apply(&id, Observation::Local(&dp))?),
                Err(_) => (false, cache.apply(&id, Observation::LocalFailed)?),
            },
            (_, Err(_)) => {
                invalid_keys += 1;
                (false, false)
            }
        };
        let k = match j.kind {
            Kind::Meter => "meter",
            Kind::Local => "local",
            Kind::Gateway => "gateway",
            Kind::Relay => "relay",
            Kind::Climate => "climate",
        };
        let counters = stats.entry(k).or_insert([0; 3]);
        if !applied {
            stale += 1;
            counters[2] += 1
        } else if success {
            ok += 1;
            counters[0] += 1
        } else {
            failed += 1;
            counters[1] += 1
        }
        let end = Instant::now();
        let label = if k == "meter" && e.model == "TO-Q-SYS-JWT" {
            "sys_meter"
        } else {
            k
        };
        timing.entry(label).or_default().record(
            end.duration_since(began),
            if success && applied {
                poll.age(&j.source, end)
            } else {
                None
            },
        );
        poll.finish(&j, success && applied, end);
        drop(guard);
        thread::sleep(Duration::from_millis(15)); // Give an explicit command a bounded opportunity to acquire the shared lock.
    }
    let mut final_report = report(
        start.elapsed().as_secs(),
        ok,
        failed,
        stale,
        invalid_keys,
        phase_reports,
        targets.len(),
        recovered,
        alert_events,
        &stats,
    );
    final_report["by_kind_timing"] = serde_json::json!(&timing);
    final_report["phase_probe_cycles"] = serde_json::json!(phase_probe_cycles);
    final_report["phase_status_cycles"] = serde_json::json!(phase_status_cycles);
    final_report["compound_errors"] = serde_json::json!(compound_errors);
    final_report["zigbee_auto_reports"] = serde_json::json!(reports_recorded);
    final_report["zigbee_report_errors"] = serde_json::json!(report_errors);
    final_report["zigbee_auto_reports_enabled"] = serde_json::json!(auto_reports);
    final_report["status"] = serde_json::json!("stopped");
    final_report["kind"] = serde_json::json!("poll_final");
    if let Some(shared) = metrics {
        *shared
            .lock()
            .map_err(|_| anyhow::anyhow!("metrics lock poisoned"))? = final_report.clone()
    }
    Ok(final_report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[test]
    fn poll_identity_never_confuses_children_and_gateways() {
        for kind in [Kind::Climate, Kind::Relay] {
            assert!(!valid_poll_identity(kind, None));
            assert!(!valid_poll_identity(kind, Some("")));
            assert!(valid_poll_identity(kind, Some("child:1")));
        }
        assert!(valid_poll_identity(Kind::Gateway, None));
        assert!(!valid_poll_identity(Kind::Gateway, Some("child:1")));
    }
    #[test]
    fn phase_cooldown_does_not_postpone_status_or_direct_reports() {
        let mut p = PhaseRetry::default();
        let now = Instant::now();
        let s = "wifi:sys";
        assert!(p.due(s, now));
        p.observe(s, true, false, now);
        assert!(!p.due(s, now + Duration::from_secs(1)));
        p.observe(s, false, false, now + Duration::from_secs(5));
        assert!(p.due(s, now + Duration::from_secs(15)));
        p.observe(s, true, false, now + Duration::from_secs(15));
        p.observe(s, false, true, now + Duration::from_secs(16));
        assert!(p.due(s, now + Duration::from_secs(16)));
    }
    #[test]
    fn phase_probe_backoff_is_bounded_and_resets_on_direct_report() {
        let mut p = PhaseRetry::default();
        let mut now = Instant::now();
        let s = "wifi:sys";
        for delay in [15, 30, 60, 120, 240, 300, 300] {
            assert!(p.due(s, now));
            p.observe(s, true, false, now);
            p.observe(s, false, false, now + Duration::from_secs(1));
            assert!(!p.due(s, now + Duration::from_secs(delay - 1)));
            now += Duration::from_secs(delay);
        }
        p.observe(s, true, false, now);
        p.observe(s, false, true, now + Duration::from_secs(1));
        now += Duration::from_secs(1);
        assert!(p.due(s, now));
        p.observe(s, true, false, now);
        assert!(p.due(s, now + Duration::from_secs(15)));
    }
    #[test]
    fn timing_counts_success_gaps_separately() {
        let mut t = Timing::default();
        t.record(Duration::from_millis(200), None);
        t.record(
            Duration::from_millis(800),
            Some(Duration::from_millis(5100)),
        );
        assert_eq!(
            (
                t.attempts,
                t.total_ms,
                t.max_ms,
                t.last_ms,
                t.gaps,
                t.total_gap_ms,
                t.max_gap_ms
            ),
            (2, 1000, 800, 800, 1, 5100, 5100)
        );
    }
    #[test]
    fn native_lock_is_exclusive() {
        let dir = std::env::temp_dir().join(format!(
            "tuya-lock-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let lock = lock_private(&dir).unwrap();
        assert!(lock_private(&dir).is_err());
        drop(lock);
        assert!(lock_private(&dir).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
