//! Read-only status projection. Never serialize a registration or accept a path from HTTP.
use super::*;
#[path="edge_inventory.rs"] pub(in crate::http) mod inventory;
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

const LIMIT: usize = 128;
const MAX_BYTES: u64 = 16384;
const STALE_AFTER_SECONDS: i64 = 180;

pub(super) async fn nodes(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    work(app, move |app, db| {
        if principal(app, db.connection(), &h)?.ok_or_else(unauth)?.role != "admin" {
            return Err(denied());
        }
        if !app.production {
            return Ok(Json(json!({"state":"disabled","nodes":[]})));
        }
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let result = match home.filter(|p| p.is_absolute()) {
            Some(dir) => status_snapshot(&dir.join(".local/share/tuyaserver-edge")),
            None => Err(io::ErrorKind::InvalidInput.into()),
        };
        let mut result = match result {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => json!({"state":"missing","nodes":[]}),
            Err(_) => json!({"state":"unavailable","nodes":[]}),
        };
        monitor::attach_history(db.connection(), &mut result);
        Ok(Json(result))
    }).await
}

fn private(m: &fs::Metadata) -> bool {
    m.mode() & 0o077 == 0 && m.uid() == rustix::process::geteuid().as_raw()
}

// The Hub updates registry entries under an exclusive directory lock. Build
// a coherent, read-only monitor snapshot without stalling the HTTP worker.
fn status_snapshot(root: &Path) -> io::Result<Value> {
    use rustix::fs::OFlags;
    let root_lock = OpenOptions::new().read(true)
        .custom_flags((OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(root)?;
    if !private(&root_lock.metadata()?) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    root_lock.try_lock_shared().map_err(|_| io::ErrorKind::WouldBlock)?;
    snapshot(root)
}

fn snapshot(root: &Path) -> io::Result<Value> {
    let registry = root.join("registry");
    for dir in [root, registry.as_path()] {
        let m = fs::symlink_metadata(dir)?;
        if !m.is_dir() || !private(&m) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    let now = jiff::Timestamp::now().as_second();
    let mut nodes = Vec::new();
    let mut skipped = 0;
    let mut truncated = false;
    for (i, entry) in fs::read_dir(registry)?.enumerate() {
        if i >= LIMIT {
            truncated = true;
            break;
        }
        let path = entry?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        match read_node(&path, now) {
            Some(node) => nodes.push(node),
            None => skipped += 1,
        }
    }
    nodes.sort_by(|a,b| a["node"].as_str().cmp(&b["node"].as_str()));
    Ok(json!({"state":"ok","nodes":nodes,"skipped":skipped,"truncated":truncated,
        "checked_at":now,"stale_after_seconds":STALE_AFTER_SECONDS}))
}

fn read_node(path: &Path, now: i64) -> Option<Value> {
    use rustix::fs::OFlags;
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let file = OpenOptions::new().read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(path).ok()?;
    let m = file.metadata().ok()?;
    if !m.is_file() || !private(&m) || m.len() > MAX_BYTES || m.nlink() != 1 {
        return None;
    }
    let mut data = Vec::new();
    if file.take(MAX_BYTES + 1).read_to_end(&mut data).ok()? as u64 > MAX_BYTES {
        return None;
    }
    project(path.file_stem()?.to_str()?, &serde_json::from_slice(&data).ok()?, now)
}

#[path="edge_monitor.rs"]
pub(in crate::http) mod monitor;

fn valid_id(s: &str) -> bool {
    (1..=48).contains(&s.len()) && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b,b'_'|b'-'))
}

fn project(name: &str, row: &Value, now: i64) -> Option<Value> {
    let site = row["Site"].as_str()?;
    let seen = row["Seen"].as_i64()?;
    if !valid_id(name) || !valid_id(site) || row["Node"] != name || seen < 0 {
        return None;
    }
    let status = if row["Revoked"].as_bool()? { "revoked" }
        else if seen == 0 { "pending" }
        else if seen > now { "clock" }
        else if now - seen > STALE_AFTER_SECONDS { "stale" }
        else { "recent" };
    let report = &row["Report"];
    if seen > 0 && (report["Node"] != name || report["Site"] != site) {
        return None;
    }
    let version = report["Version"].as_str().filter(|s| seen > 0 && !s.is_empty()
        && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_+".contains(&b)));
    let memory = report["Memory"].as_u64().filter(|_| seen > 0);
    let load = report["Load"].as_str().filter(|s| seen > 0 && s.len() <= 128)
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0);
    Some(json!({"node":name,"site":site,"seen":seen,"status":status,
        "version":version,"memory_bytes":memory,"load_1m":load}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_snapshot_is_complete_or_busy() {
        use std::os::unix::fs::DirBuilderExt;
        let root = std::env::temp_dir().join(format!("tuya-edge-status-{}-{}",
            std::process::id(), jiff::Timestamp::now().as_nanosecond()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        fs::DirBuilder::new().mode(0o700).create(root.join("registry")).unwrap();
        let lock = fs::File::open(&root).unwrap();
        lock.try_lock().unwrap();
        assert_eq!(status_snapshot(&root).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        drop(lock);
        let data = status_snapshot(&root).unwrap();
        assert_eq!(data["state"], "ok");
        assert_eq!(data["nodes"], json!([]));
        assert_eq!(data["skipped"], 0);
        assert_eq!(data["truncated"], false);
        assert_eq!(data["stale_after_seconds"], 180);
        assert!(data["checked_at"].as_i64().is_some_and(|t| t > 0));
        // A corrupt entry must not make the snapshot appear complete.
        fs::write(root.join("registry/broken.json"), b"bad").unwrap();
        assert_eq!(status_snapshot(&root).unwrap()["skipped"], 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn registry_projection() {
        let mut r = json!({"Node":"a","Site":"b","Seen":100,"Revoked":false,"Fingerprint":[99],
            "Report":{"Node":"a","Site":"b","Version":"1.2","Memory":123,"Load":"0.5 9 8 1/2 3"}});
        assert_eq!(project("a",&r,280).unwrap(),json!({"node":"a","site":"b","seen":100,
            "status":"recent","memory_bytes":123,"version":"1.2","load_1m":0.5}));
        assert!(project("other",&r,281).is_none());
        assert_eq!(project("a",&r,281).unwrap()["status"],"stale");
        assert_eq!(project("a",&r,99).unwrap()["status"],"clock");
        r["Seen"] = json!(0);
        assert_eq!(project("a",&r,281).unwrap()["status"],"pending");
        r["Revoked"] = json!(true);
        assert_eq!(project("a",&r,281).unwrap()["status"],"revoked");
    }
}
