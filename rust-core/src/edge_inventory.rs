use super::settings::{bad, conflict};
#[path = "edge_identity.rs"]
mod identity;
use super::*;
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub(in crate::http) struct QueryEdge {
    action: String,
    node: String,
    id: String,
    mac: String,
}

pub(in crate::http) async fn mobile(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(q): Json<QueryEdge>,
) -> ApiResult {
    access(app, h, q, true).await
}
pub(in crate::http) async fn web_scan(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(q): Json<QueryEdge>,
) -> ApiResult {
    access(app, h, q, false).await
}
async fn access(app: Shared, h: HeaderMap, q: QueryEdge, mobile: bool) -> ApiResult {
    post_header(&h)?;
    work(app, move |a, db| {
        let user = if mobile {
            a.sessions
                .principal(db.connection(), &token(&h)?)
                .map_err(internal)?
                .ok_or_else(unauthorized)?
        } else {
            principal(a, db.connection(), &h)?.ok_or_else(unauth)?
        };
        if user.role != "admin" || !a.production || !a.admin_write || !a.writes_allowed() {
            return Err(denied());
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(denied)?;
        let root = home.join(".local/share/tuyaserver-edge");
        let lock = match open_root(&root) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Json(json!({"state":"missing","nodes":[]})));
            }
            Err(e) => return Err(internal(e)),
        };
        if !private(&lock.metadata().map_err(internal)?) {
            return Err(denied());
        }
        if q.action == "all" {
            lock.try_lock_shared().map_err(|_| conflict())?;
        } else {
            lock.try_lock().map_err(|_| conflict())?;
        }
        execute(&root, q, jiff::Timestamp::now().as_second())
    })
    .await
}
fn open_root(root: &Path) -> std::io::Result<fs::File> {
    // Validate the directory descriptor before taking a lock. A FIFO at the root
    // must not stall a worker, and a symlink must not redirect the lock.
    OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::DIRECTORY | rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(root)
}
fn dir(root: &Path, name: &str) -> std::result::Result<PathBuf, ApiError> {
    let p = root.join(name);
    if !p.exists() {
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&p)
            .map_err(internal)?
    }
    let m = p.symlink_metadata().map_err(internal)?;
    if !m.is_dir() || !private(&m) {
        return Err(denied());
    }
    Ok(p)
}
fn load(p: &Path) -> std::result::Result<Option<Value>, ApiError> {
    if !p.try_exists().map_err(internal)? {
        return Ok(None);
    }
    let f = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(p)
        .map_err(internal)?;
    let m = f.metadata().map_err(internal)?;
    if !private(&m) || !m.is_file() || m.len() > 300000 || m.nlink() != 1 {
        return Err(denied());
    }
    Ok(Some(
        serde_json::from_reader(f.take(300001)).map_err(internal)?,
    ))
}
fn save(p: &Path, x: &Value) -> ApiResult {
    let mut n = [0u8; 16];
    getrandom::getrandom(&mut n).map_err(internal)?;
    let tmp = p.with_extension(hex::encode(n));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(internal)?;
    let r = (|| {
        f.write_all(x.to_string().as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, p)?;
        fs::File::open(p.parent().unwrap())?.sync_all()
    })();
    if r.is_err() {
        let _ = fs::remove_file(tmp);
    }
    r.map_err(internal)?;
    Ok(Json(json!({"state":"saved"})))
}
// The two saved-inventory views must use the same allowlisted projection.
fn saved_view(site: &str, mac: &str, row: &Value) -> Option<Value> {
    if row["site"] != site || row["mac"] != mac || row["state"] != "added"
        || !row["node"].as_str().is_some_and(valid_id)
        || mac.len() != 17 || !mac.split(':').all(|s| s.len() == 2 && u8::from_str_radix(s,16).is_ok()) {
        return None;
    }
    let ip = row["ip"].as_str()?.parse::<Ipv4Addr>().ok().filter(|i| i.is_private())?;
    let mut view = json!({"site":site,"mac":mac,"state":"added","seen":row["seen"].as_i64(),"ip":ip});
    for key in ["node","protocol","name","vendor","model"] {
        view[key] = json!(row[key].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(96).collect::<String>());
    }
    identity::annotate(&mut view);
    if let Some(did)=crate::edge_transport::registration_hint(site,row["node"].as_str()?,mac,ip){
        view["native_device_id"]=json!(did);
        view["route_approved"]=json!(true);
    }
    Some(view)
}
// The catalogue belongs to the site. A second reachable node must not
// duplicate devices, and an offline node does not invalidate saved records.
fn all_saved(root: &Path, snap: &Value) -> ApiResult {
    let mut devices = Vec::new();
    let mut skipped = snap["skipped"].as_u64().unwrap_or_default();
    let mut truncated = snap["truncated"] == true;
    let inventory = root.join("inventory");
    if inventory.try_exists().map_err(internal)? {
        let meta = inventory.symlink_metadata().map_err(internal)?;
        if !meta.is_dir() || !private(&meta) {
            return Err(denied());
        }
        let sites = snap["nodes"].as_array().ok_or_else(bad)?.iter()
            .filter(|n| n["status"] != "revoked")
            .filter_map(|n| n["site"].as_str().filter(|s| valid_id(s)))
            .collect::<std::collections::BTreeSet<_>>();
        let mut bytes = 0;
        'sites: for site in sites {
            let catalog = match load(&inventory.join(format!("{site}.json"))) {
                Ok(Some(Value::Object(rows))) => rows,
                Ok(None) => continue,
                _ => { skipped += 1; continue; }
            };
            for (mac, row) in catalog {
                let Some(view) = saved_view(site, &mac, &row) else {
                    skipped += 1;
                    continue;
                };
                bytes += view.to_string().len() + 1;
                if bytes > 2_000_000 || devices.len() >= 4096 {
                    truncated = true;
                    break 'sites;
                }
                devices.push(view);
            }
        }
    }
    Ok(Json(json!({"state":"saved","devices":devices,"skipped":skipped,"truncated":truncated})))
}

fn execute(root: &Path, q: QueryEdge, now: i64) -> ApiResult {
    let snap = snapshot(root).map_err(internal)?;
    if q.action == "all" { return all_saved(root, &snap); }
    if q.action == "nodes" {
        return Ok(Json(snap));
    }
    if !valid_id(&q.node) {
        return Err(bad());
    }
    let row = snap["nodes"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["node"] == q.node))
        .ok_or_else(denied)?;
    if row["status"] == "revoked" {
        return Err(denied());
    }
    let site = row["site"].as_str().ok_or_else(bad)?;
    let catalog = dir(root, "inventory")?.join(format!("{site}.json"));
    let mut db = load(&catalog)?.unwrap_or_else(|| json!({}));
    if q.action == "saved" {
        let mut devices = Vec::new();
        let mut skipped = 0;
        for (mac, row) in db.as_object().ok_or_else(bad)? {
            match saved_view(site, mac, row) {
                Some(view) => devices.push(view),
                None => skipped += 1,
            }
        }
        return Ok(Json(json!({"state":"saved","devices":devices,"skipped":skipped})));
    }
    if row["status"] != "recent" {
        return Ok(Json(json!({"state":"offline"})));
    }
    let file = format!("{}.json", q.node);
    let req = dir(root, "requests")?.join(&file);
    let res = dir(root, "results")?.join(file);
    let task = load(&req)?.unwrap_or(Value::Null);
    let answer = load(&res)?.unwrap_or(Value::Null);
    let expires = task["expires"].as_i64().unwrap_or(0);
    let ready = answer["id"] == task["id"]
        && answer["seen"]
            .as_i64()
            .is_some_and(|s| s <= now && s >= expires - 180 && s <= expires);
    if q.action == "start" {
        if expires > now && (!ready || expires > now + 150) {
            return Ok(Json(json!({"state":"pending","id":task["id"]})));
        }
        let mut bytes = [0u8; 16];
        getrandom::getrandom(&mut bytes).map_err(internal)?;
        let id = hex::encode(bytes);
        let _ = save(&req, &json!({"id":id,"expires":now+180}))?;
        return Ok(Json(json!({"state":"pending","id":id})));
    }
    if q.id.len() != 32 || task["id"] != q.id || expires <= now {
        return Ok(Json(json!({"state":"expired"})));
    }
    if !ready {
        return Ok(Json(json!({"state":"pending","id":q.id})));
    }
    if answer["error"].as_str().is_some_and(|e| !e.is_empty()) {
        return Ok(Json(json!({"state":"unavailable"})));
    }
    let mut rows = Vec::new();
    let mut keys = std::collections::HashSet::new();
    for d in answer["devices"]
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .take(512)
    {
        let mac = d["mac"].as_str().ok_or_else(bad)?;
        if mac.len() != 17
            || !mac
                .split(':')
                .all(|s| s.len() == 2 && u8::from_str_radix(s, 16).is_ok())
            || !keys.insert(mac)
        {
            continue;
        }
        let ip = d["ip"]
            .as_str()
            .and_then(|i| i.parse::<Ipv4Addr>().ok())
            .filter(|i| i.is_private())
            .ok_or_else(bad)?;
        let old = &db[mac];
        let ambiguous = answer["devices"].as_array().ok_or_else(bad)?.iter().any(|v|
            (v["mac"]==d["mac"]) != (v["ip"]==d["ip"]))
            || db.as_object().ok_or_else(bad)?.iter().any(|(k,v)|k!=mac && v["ip"]==d["ip"]);
        let state = if ambiguous {
            "address_conflict"
        } else if old.is_null() {
            "new"
        } else if old["ip"] == d["ip"] {
            "added"
        } else {
            "address_changed"
        };
        let mut view = json!({"node":q.node,"site":site,"mac":mac,"ip":ip,"state":state,"seen":answer["seen"]});
        for k in ["name", "vendor", "model", "protocol"] {
            view[k] = json!(d[k]
                .as_str()
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_control())
                .take(96)
                .collect::<String>())
        }
        rows.push(view);
    }
    if q.action == "add" || q.action == "update" {
        let item = rows.iter().find(|d| d["mac"] == q.mac).ok_or_else(bad)?;
        if (q.action == "add" && item["state"] != "new")
            || (q.action == "update" && item["state"] != "address_changed")
        {
            return Err(conflict());
        }
        if db.as_object().ok_or_else(bad)?.len() >= 512 && q.action == "add" {
            return Err(conflict());
        }
        db[&q.mac] = item.clone();
        db[&q.mac]["state"] = json!("added");
        if db.to_string().len() > 290000 {
            return Err(conflict());
        }
        return save(&catalog, &db);
    }
    if q.action != "result" {
        return Err(bad());
    }
    for row in &mut rows { identity::annotate(row); }
    Ok(Json(
        json!({"state":"ready","devices":rows,"id":q.id,"seen":answer["seen"]}),
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn root_lock_requires_directory_and_does_not_wait() {
        let base = std::env::temp_dir().join(format!(
            "ts-edge-lock-{}-{}", std::process::id(), jiff::Timestamp::now().as_nanosecond()
        ));
        fs::DirBuilder::new().mode(0o700).create(&base).unwrap();
        let root = dir(&base, "hub").ok().unwrap();
        let alias = base.join("alias");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        assert!(open_root(&alias).is_err());
        let regular = base.join("file");
        fs::File::create(&regular).unwrap();
        assert!(open_root(&regular).is_err());
        let holder = open_root(&root).unwrap();
        holder.try_lock().unwrap();
        let reader = open_root(&root).unwrap();
        assert!(reader.try_lock_shared().is_err());
        drop(holder);
        reader.try_lock_shared().unwrap();
        drop(reader);
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn saved_views_never_return_raw_catalogue_rows() {
        let root = std::env::temp_dir().join(format!(
            "ts-saved-view-{}-{}", std::process::id(), jiff::Timestamp::now().as_nanosecond()
        ));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let now = jiff::Timestamp::now().as_second();
        let registry = dir(&root, "registry").ok().unwrap();
        assert!(save(&registry.join("node.json"),
            &json!({"Node":"node","Site":"site","Seen":now,"Revoked":false,
                "Report":{"Node":"node","Site":"site","Version":"0.1.4"}})).is_ok());
        let inventory = dir(&root, "inventory").ok().unwrap();
        let mac = "02:11:22:33:44:55";
        let row = json!({"site":"site","node":"node","mac":mac,"ip":"192.168.1.2",
            "state":"added","seen":now,"protocol":"arp","name":"hello\nworld",
            "unknown_private_field":"must not be returned","identity":{"hint":"fake"}});
        let mut invalid = row.clone();
        invalid["mac"] = json!("02:11:22:33:44:56");
        invalid["site"] = json!("other");
        let mut invalid_ip = row.clone();
        invalid_ip["mac"] = json!("02:11:22:33:44:57");
        invalid_ip["ip"] = json!("8.8.8.8");
        assert!(save(&inventory.join("site.json"),
            &json!({"02:11:22:33:44:55":row,"02:11:22:33:44:56":invalid,
                "02:11:22:33:44:57":invalid_ip})).is_ok());
        let query = |action: &str| execute(&root,
            QueryEdge { action: action.into(), node: "node".into(), ..Default::default() }, now
        ).ok().unwrap().0;
        let site = query("saved");
        let all = query("all");
        assert_eq!(site["devices"], all["devices"]);
        assert_eq!(site["skipped"], 2);
        assert_eq!(all["skipped"], 2);
        let rows = site["devices"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["name"], "helloworld");
        assert_eq!(rows[0]["identity"]["source"], "Локальный MAC");
        assert!(rows[0].get("unknown_private_field").is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn site_registry() {
        let root = std::env::temp_dir().join(format!(
            "ts-discovery-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_nanosecond()
        ));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let registry = dir(&root, "registry").ok().unwrap();
        let now = jiff::Timestamp::now().as_second();
        let mac = "02:11:22:33:44:55";
        for (n, site, ip, state) in [
            ("a", "home", "192.168.1.5", "new"),
            ("b", "flat", "192.168.1.5", "new"),
            ("c", "home", "192.168.1.6", "address_changed"),
        ] {
            let record = json!({"Node":n,"Site":site,"Seen":now,"Revoked":false,"Report":{"Node":n,"Site":site,"Version":"0.1.2"}});
            assert!(save(&registry.join(format!("{n}.json")), &record).is_ok());
            let call = |action: &str, id: &str, t| {
                execute(
                    &root,
                    QueryEdge {
                        action: action.into(),
                        id: id.into(),
                        node: n.into(),
                        mac: mac.into(),
                    },
                    t,
                )
            };
            let task = call("start", "", now).ok().unwrap().0;
            let id = task["id"].as_str().unwrap();
            assert_eq!(call("result", id, now).ok().unwrap().0["state"], "pending");
            assert_eq!(
                call("result", "bad", now).ok().unwrap().0["state"],
                "expired"
            );
            assert!(save(
                &root.join(format!("results/{n}.json")),
                &json!({"id":id,"seen":now,"devices":[{"ip":ip,"mac":mac,"protocol":"arp"}]})
            )
            .is_ok());
            assert_eq!(
                call("result", id, now).ok().unwrap().0["devices"][0]["state"],
                state
            );
            assert!(call(if state == "new" { "add" } else { "update" }, id, now).is_ok());
            assert!(call("add", id, now).is_err());
            for action in ["saved", "result"] {
                let data=call(action,id,now).ok().unwrap().0;
                assert_eq!(data["devices"][0]["identity"]["source"],"Локальный MAC");
            }
            assert_eq!(
                call("result", id, now).ok().unwrap().0["devices"][0]["state"],
                "added"
            );
            assert_eq!(
                call("result", id, now + 180).ok().unwrap().0["state"],
                "expired"
            );
            let duplicate=json!({"id":id,"seen":now,"devices":[{"ip":ip,"mac":mac},{"ip":ip,"mac":"02:AA:BB:11:22:33"}]});
            assert!(save(&root.join(format!("results/{n}.json")),&duplicate).is_ok());
            assert_eq!(call("result",id,now).ok().unwrap().0["devices"][0]["state"],"address_conflict");
            assert!(call("update",id,now).is_err());
        }
        assert!(execute(
            &root,
            QueryEdge {
                node: "../a".into(),
                ..Default::default()
            },
            now
        )
        .is_err());
        let list = || execute(&root, QueryEdge { action:"all".into(), ..Default::default() }, now).ok().unwrap().0;
        let saved = list();
        let rows = saved["devices"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0]["site"], rows[1]["site"]);
        assert_eq!(rows[0]["mac"],rows[1]["mac"]);
        assert!(rows.iter().all(|r| r["identity"]["source"]=="Локальный MAC"));
        let path=registry.join("b.json");
        let mut node=load(&path).ok().flatten().unwrap();
        node["Seen"]=json!(now-500);
        assert!(save(&path,&node).is_ok());
        assert_eq!(list()["devices"].as_array().unwrap().len(),2);
        node["Revoked"]=json!(true);
        assert!(save(&path,&node).is_ok());
        assert_eq!(list()["devices"].as_array().unwrap().len(),1);
        fs::remove_dir_all(root).unwrap();
    }
}
