//! Camera registry. Desired settings are independent from active Frigate state.
use super::*;
#[path = "web_cameras/streams.rs"]
pub(in crate::http) mod streams;
#[path = "web_cameras/verify.rs"]
pub(in crate::http) mod verify;
use crate::vault::Vault;
use rusqlite::{params, Connection, OptionalExtension};
use std::{io::Read, net::Ipv4Addr, os::unix::fs::MetadataExt, sync::Mutex, time::Duration};
static LOCK: Mutex<()> = Mutex::new(());
use crate::camera_migration::{DetectionSettings, DETECTION_TABLE, TABLE};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct Save {
    id: String,
    revision: i64,
    name: String,
    address: String,
    port: u16,
    main_path: String,
    #[serde(default)]
    sub_path: String,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    password: Option<String>,
    enabled: bool,
    mode: String,
    days: u16,
    #[serde(default)]
    transport: Option<String>,
    #[serde(default)]
    detect_objects: Option<bool>,
    #[serde(default)]
    mac: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct Change {
    id: String,
    revision: i64,
}
#[derive(serde::Serialize, Deserialize, zeroize::ZeroizeOnDrop)]
struct Secret {
    username: String,
    password: String,
}
#[derive(zeroize::ZeroizeOnDrop)]
struct Row {
    id: String,
    revision: i64,
    name: String,
    address: String,
    port: u16,
    main_path: String,
    sub_path: String,
    enabled: bool,
    mode: String,
    days: u16,
    archived: bool,
    saved_revision: i64,
    transport: String,
    detect_objects: bool,
    mac: String,
}
fn invalid() -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, "Некорректные параметры камеры")
}
fn denied() -> ApiError {
    ApiError(StatusCode::FORBIDDEN, "Недостаточно прав")
}
fn conflict() -> ApiError {
    ApiError(
        StatusCode::CONFLICT,
        "Настройки изменились или операция выполняется",
    )
}
fn upstream() -> ApiError {
    ApiError(
        StatusCode::BAD_GATEWAY,
        "Frigate не подтвердил изменение. Проверьте настройки и состояние модуля перед повтором.",
    )
}
const OPTIONS:&str="CREATE TABLE IF NOT EXISTS camera_options(id TEXT PRIMARY KEY REFERENCES camera_registry(id),transport TEXT NOT NULL DEFAULT 'rtsp_tcp',detect_objects INTEGER NOT NULL DEFAULT 0)";
const RESTART_TABLE:&str="CREATE TABLE IF NOT EXISTS camera_frigate_restart(id TEXT PRIMARY KEY REFERENCES camera_registry(id),revision INTEGER NOT NULL)";
const IDENTITY:&str="CREATE TABLE IF NOT EXISTS camera_identity(id TEXT PRIMARY KEY REFERENCES camera_registry(id),mac TEXT NOT NULL)";
fn restart_table_exists(c: &Connection) -> Result<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='camera_frigate_restart')",[],|r|r.get(0))?)
}
fn restart_pending(c: &Connection, id: &str) -> Result<bool> {
    if !restart_table_exists(c)? {
        return Ok(false);
    }
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM camera_frigate_restart WHERE id=?1)",
        [id],
        |r| r.get(0),
    )?)
}
fn identity_exists(c: &Connection) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='camera_identity')",
        [],
        |r| r.get(0),
    )?)
}
fn camera_mac(s: &str) -> Option<String> {
    let s = s.replace('-', ":").to_ascii_lowercase();
    let parts = s.split(':').collect::<Vec<_>>();
    if parts.len() != 6
        || parts
            .iter()
            .any(|p| p.len() != 2 || !p.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return None;
    }
    let bytes = parts
        .iter()
        .map(|p| u8::from_str_radix(p, 16))
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?;
    if bytes[0] & 1 != 0 || bytes.iter().all(|b| *b == 0) {
        return None;
    }
    Some(s)
}
pub(in crate::http) fn plan_sources(c: &Connection) -> Result<std::collections::BTreeSet<String>> {
    let mut out = std::collections::BTreeSet::new();
    if exists(c)? {
        let mut q =
            c.prepare("SELECT id FROM camera_registry WHERE archived=0 ORDER BY id LIMIT 129")?;
        for id in q.query_map([], |r| r.get::<_, String>(0))? {
            let id = id?;
            if !id_ok(&id) || out.len() >= 128 {
                anyhow::bail!("invalid camera plan registry")
            }
            out.insert(format!("camera:{id}"));
        }
    }
    Ok(out)
}
fn options_exist(c: &Connection) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='camera_options')",
        [],
        |r| r.get(0),
    )?)
}
fn options(c: &Connection, r: &mut Row) -> Result<()> {
    if options_exist(c)? {
        if let Some((t, d)) = c
            .query_row(
                "SELECT transport,detect_objects FROM camera_options WHERE id=?1",
                [&r.id],
                |x| Ok((x.get::<_, String>(0)?, x.get::<_, bool>(1)?)),
            )
            .optional()?
        {
            r.transport = t;
            r.detect_objects = d;
        }
    }
    if identity_exists(c)? {
        r.mac = c
            .query_row(
                "SELECT mac FROM camera_identity WHERE id=?1",
                [&r.id],
                |x| x.get(0),
            )
            .optional()?
            .unwrap_or_default();
    }
    Ok(())
}
fn transport_ok(t: &str) -> bool {
    matches!(
        t,
        "rtsp_tcp" | "rtsp_udp" | "http_mjpeg" | "http_flv" | "rtmp"
    )
}
fn paths_match_transport(t: &str, main: &str, sub: &str) -> bool {
    t.starts_with("rtsp_") || !main.starts_with("onvif:") && !sub.starts_with("onvif:")
}
fn scheme(t: &str) -> &str {
    match t {
        "http_mjpeg" | "http_flv" => "http",
        "rtmp" => "rtmp",
        _ => "rtsp",
    }
}
fn preset(t: &str) -> &str {
    match t {
        "rtsp_udp" => "preset-rtsp-udp",
        "http_mjpeg" => "preset-http-mjpeg-generic",
        "http_flv" => "preset-http-reolink",
        "rtmp" => "preset-rtmp-generic",
        _ => "preset-rtsp-generic",
    }
}
fn id_ok(id: &str) -> bool {
    id.len() == 36
        && id.starts_with("cam_")
        && id[4..]
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn protected_path(p: &str) -> bool {
    p.is_empty() || p.starts_with("path:") || p.starts_with("onvif:")
}
fn path_ok(p: &str) -> bool {
    p.starts_with('/')
        && !p.starts_with("//")
        && p.len() <= 512
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-_.~?&=+%:,$;".contains(&b))
}
// Auto-discovered paths can contain proprietary embedded credentials. Encrypt the entire
// path, bind it to the exact camera address/RTSP port, and never project plaintext.
#[derive(serde::Serialize, Deserialize, zeroize::ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
struct SealedPath {
    kind: String,
    address: String,
    port: u16,
    path: String,
}
fn plain_path(p: &str) -> bool {
    let l = p.to_ascii_lowercase();
    path_ok(p)
        && ![
            "password", "passwd", "pwd=", "user=", "username", "token=", "auth=", "secret=", "key=",
        ]
        .iter()
        .any(|k| l.contains(k))
        && !l.contains('%')
}
fn sealed_camera_path(
    v: &Vault,
    address: &str,
    port: u16,
    path: &str,
) -> std::result::Result<String, ApiError> {
    if !path_ok(path) {
        return Err(invalid());
    }
    let value = SealedPath {
        kind: "camera-path-v1".into(),
        address: address.into(),
        port,
        path: path.into(),
    };
    let raw = zeroize::Zeroizing::new(serde_json::to_vec(&value).map_err(internal)?);
    Ok(format!(
        "path:{}",
        String::from_utf8(v.encrypt_camera(&raw).map_err(internal)?).map_err(internal)?
    ))
}
fn seal_path(
    app: &App,
    address: &str,
    port: u16,
    path: &str,
) -> std::result::Result<String, ApiError> {
    if !path_ok(path) {
        return Err(invalid());
    }
    let value = SealedPath {
        kind: "onvif-path-v1".into(),
        address: address.into(),
        port,
        path: path.into(),
    };
    let raw = zeroize::Zeroizing::new(serde_json::to_vec(&value).map_err(internal)?);
    let token = vault(app)?.encrypt_camera(&raw).map_err(internal)?;
    Ok(format!(
        "onvif:{}",
        String::from_utf8(token).map_err(internal)?
    ))
}
fn resolve_path(
    app: &App,
    address: &str,
    port: u16,
    path: &str,
) -> std::result::Result<zeroize::Zeroizing<String>, ApiError> {
    resolve_path_with_vault(&vault(app)?, address, port, path)
}
fn resolve_path_with_vault(
    v: &Vault,
    address: &str,
    port: u16,
    path: &str,
) -> std::result::Result<zeroize::Zeroizing<String>, ApiError> {
    if let Some((kind, token)) = path
        .strip_prefix("onvif:")
        .map(|t| ("onvif-path-v1", t))
        .or_else(|| path.strip_prefix("path:").map(|t| ("camera-path-v1", t)))
    {
        if token.len() > 4096 {
            return Err(invalid());
        }
        let raw = v.camera_secret(token.as_bytes()).map_err(|_| invalid())?;
        let p: SealedPath = serde_json::from_slice(&raw).map_err(|_| invalid())?;
        if p.kind != kind || p.address != address || p.port != port || !path_ok(&p.path) {
            return Err(invalid());
        }
        return Ok(zeroize::Zeroizing::new(p.path.clone()));
    }
    if !plain_path(path) {
        return Err(invalid());
    }
    Ok(zeroize::Zeroizing::new(path.to_owned()))
}
fn prepare_path(
    v: &Vault,
    address: &str,
    port: u16,
    input: &str,
    old: Option<&Row>,
    prior: Option<&str>,
) -> std::result::Result<String, ApiError> {
    if input.is_empty() {
        return Ok(String::new());
    }
    if input.starts_with("path:") {
        return Err(invalid());
    }
    let selected = if input == "stored:" {
        old.filter(|r| r.address == address && r.port == port)
            .ok_or_else(invalid)?;
        prior.filter(|p| !p.is_empty()).ok_or_else(invalid)?
    } else {
        input
    };
    if input != "stored:" && !selected.starts_with("onvif:") {
        if !path_ok(selected) || selected.contains('%') {
            return Err(invalid());
        }
        return sealed_camera_path(v, address, port, selected);
    }
    let clear = resolve_path_with_vault(v, address, port, selected)?;
    if selected.starts_with("onvif:") {
        return Ok(selected.to_owned());
    }
    sealed_camera_path(v, address, port, &clear)
}
fn credentials(s: &Secret) -> bool {
    s.username.len() <= 128
        && s.password.len() <= 256
        && !s.username.chars().any(char::is_control)
        && !s.password.chars().any(char::is_control)
        && (s.password.is_empty() || !s.username.is_empty())
}
fn encoded(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char)
        } else {
            out.push_str(&format!("%{b:02X}"))
        }
    }
    out
}
fn url(row: &Row, path: &str, secret: &Secret) -> zeroize::Zeroizing<String> {
    let auth = zeroize::Zeroizing::new(if secret.username.is_empty() {
        String::new()
    } else {
        format!(
            "{}:{}@",
            encoded(&secret.username),
            encoded(&secret.password)
        )
    });
    zeroize::Zeroizing::new(format!(
        "{}://{}{}:{}{}",
        scheme(&row.transport),
        auth.as_str(),
        row.address,
        row.port,
        path
    ))
}
fn address_ok(s: &str, nets: &[crate::control::Network]) -> bool {
    s.parse::<Ipv4Addr>()
        .is_ok_and(|ip| ip.is_private() && nets.iter().any(|n| n.contains(ip)))
}
fn exists(c: &Connection) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='camera_registry')",
        [],
        |r| r.get(0),
    )?)
}
fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        id: r.get(0)?,
        revision: r.get(1)?,
        name: r.get(2)?,
        address: r.get(3)?,
        port: r.get(4)?,
        main_path: r.get(5)?,
        sub_path: r.get(6)?,
        enabled: r.get(7)?,
        mode: r.get(8)?,
        days: r.get(9)?,
        archived: r.get(10)?,
        saved_revision: r.get(11)?,
        transport: "rtsp_tcp".into(),
        detect_objects: false,
        mac: String::new(),
    })
}
const SELECT:&str="SELECT id,revision,name,address,port,main_path,sub_path,enabled,mode,days,archived,saved_revision FROM camera_registry";
fn get_row(c: &Connection, id: &str) -> Result<Option<Row>> {
    if !exists(c)? {
        return Ok(None);
    }
    let mut found = c
        .query_row(&format!("{SELECT} WHERE id=?1"), [id], row)
        .optional()?;
    if let Some(r) = found.as_mut() {
        options(c, r)?;
    }
    Ok(found)
}
fn public(r: &Row) -> Value {
    json!({"id":r.id,"revision":r.revision,"name":r.name,"address":r.address,"port":r.port,"main_path":if r.main_path.is_empty(){""}else{"stored:"},"sub_path":if r.sub_path.is_empty(){""}else{"stored:"},"has_substream":!r.sub_path.is_empty(),"transport":r.transport,"detect_objects":r.detect_objects,"mac":r.mac,"enabled":r.enabled,"mode":r.mode,"days":r.days,"archived":r.archived,"saved_revision":r.saved_revision,"pending":r.revision!=r.saved_revision,"restart_required":false})
}
fn vault(app: &App) -> std::result::Result<Vault, ApiError> {
    Vault::open(&app.db.parent().ok_or_else(invalid)?.join("master.key")).map_err(internal)
}
// Single bounded SQL projection for the list (no per-camera metadata queries
// and no loading/decrypting raw stream paths). Legacy optional tables can
// be absent until the first save on an upgraded database.
fn list(c: &Connection) -> ApiResult {
    let mut rows = Vec::new();
    if exists(c).map_err(internal)? {
        let has_options = options_exist(c).map_err(internal)?;
        let has_identity = identity_exists(c).map_err(internal)?;
        let opts = if has_options {
            "COALESCE(o.transport,'rtsp_tcp'),COALESCE(o.detect_objects,0)"
        } else {
            "'rtsp_tcp',0"
        };
        let mac = if has_identity {
            "COALESCE(i.mac,'')"
        } else {
            "''"
        };
        let has_restart = restart_table_exists(c).map_err(internal)?;
        let restart = if has_restart {
            "EXISTS(SELECT 1 FROM camera_frigate_restart f WHERE f.id=r.id)"
        } else {
            "0"
        };
        let joins = format!(
            "{}{}",
            if has_options {
                " LEFT JOIN camera_options o ON o.id=r.id"
            } else {
                ""
            },
            if has_identity {
                " LEFT JOIN camera_identity i ON i.id=r.id"
            } else {
                ""
            }
        );
        let sql=format!("SELECT r.id,r.revision,r.name,r.address,r.port,CASE WHEN r.main_path<>'' THEN 'stored:' ELSE '' END,CASE WHEN r.sub_path<>'' THEN 'stored:' ELSE '' END,r.enabled,r.mode,r.days,r.archived,r.saved_revision,{opts},{mac},{restart} FROM camera_registry r{joins} ORDER BY r.archived,r.name,r.id LIMIT 128");
        let mut q = c.prepare(&sql).map_err(internal)?;
        for r in q
            .query_map([], |x| {
                let mut r = row(x)?;
                r.transport = x.get(12)?;
                r.detect_objects = x.get(13)?;
                r.mac = x.get(14)?;
                Ok((r, x.get::<_, bool>(15)?))
            })
            .map_err(internal)?
        {
            let (r, restart) = r.map_err(internal)?;
            let mut value = public(&r);
            value["restart_required"] = json!(restart && r.revision == r.saved_revision);
            rows.push(value);
        }
    }
    Ok(Json(json!({"cameras":rows})))
}
// Match configured endpoints by IP. Stored MAC is only an advisory hint for
// a possible address change; multiple channels on one NVR are legitimate.
// Only administrative metadata is selected, no paths or credential blobs.
pub(in crate::http) fn annotate_discovery(c: &Connection, mut result: Value) -> ApiResult {
    let mut by_ip = std::collections::BTreeMap::<String, Vec<Value>>::new();
    let mut by_mac = std::collections::BTreeMap::<String, Vec<Value>>::new();
    if exists(c).map_err(internal)? {
        let query = if identity_exists(c).map_err(internal)? {
            "SELECT r.id,r.name,r.address,r.port,r.enabled,r.archived,COALESCE(i.mac,'') FROM camera_registry r LEFT JOIN camera_identity i ON i.id=r.id ORDER BY r.archived,r.name,r.id LIMIT 129"
        } else {
            "SELECT id,name,address,port,enabled,archived,'' FROM camera_registry ORDER BY archived,name,id LIMIT 129"
        };
        let mut stmt = c.prepare(query).map_err(internal)?;
        let entries = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, u16>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, bool>(5)?,
                    r.get::<_, String>(6)?,
                ))
            })
            .map_err(internal)?;
        for (i, entry) in entries.enumerate() {
            if i >= 128 {
                return Err(internal("camera registry exceeds limit"));
            }
            let (id, name, address, port, enabled, archived, mac) = entry.map_err(internal)?;
            let ip = address.parse::<Ipv4Addr>().map_err(internal)?.to_string();
            let value = json!({"id":id,"name":name,"port":port,"enabled":enabled,"archived":archived,"address":ip,"mac":mac});
            if let Some(mac) = camera_mac(&mac) {
                by_mac.entry(mac).or_default().push(value.clone());
            }
            by_ip.entry(ip).or_default().push(value);
        }
    }
    for group in ["devices", "stream_candidates", "other_hosts"] {
        if let Some(rows) = result[group].as_array_mut() {
            for row in rows {
                let matches = row["address"]
                    .as_str()
                    .and_then(|a| by_ip.get(a))
                    .cloned()
                    .unwrap_or_default();
                // MAC is a hint only. Multiple NVR channels can share one MAC.
                let moved = row["mac"]
                    .as_str()
                    .and_then(camera_mac)
                    .and_then(|m| by_mac.get(&m))
                    .map(|v| {
                        v.iter()
                            .filter(|x| x["address"] != row["address"])
                            .cloned()
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                row["possible_address_changes"] = json!(moved);
                let state = if matches.iter().any(|r| r["archived"] == false) {
                    "added"
                } else if !matches.is_empty() {
                    "archived"
                } else {
                    "new"
                };
                row["registry_status"] = json!(state);
                row["registered_cameras"] = json!(matches);
            }
        }
    }
    Ok(Json(result))
}
pub(in crate::http) fn grant_known(c: &Connection, id: &str) -> Result<bool> {
    if !exists(c)? {
        return Ok(false);
    }
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM camera_registry WHERE id=?1 AND archived=0)",
        [id],
        |r| r.get(0),
    )?)
}
pub(in crate::http) fn grant_catalog(c: &Connection) -> Result<Vec<Value>> {
    if !exists(c)? {
        return Ok(vec![]);
    }
    let mut q = c.prepare(
        "SELECT id,name FROM camera_registry WHERE archived=0 ORDER BY name,id LIMIT 128",
    )?;
    let rows=q.query_map([],|r|Ok(json!({"source":format!("camera:{}",r.get::<_,String>(0)?),"name":r.get::<_,String>(1)?,"location":"Камеры","switch_available":false})))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}
pub(in crate::http) fn view_allowed(
    c: &Connection,
    u: &crate::auth::PublicAccount,
    id: &str,
) -> Result<bool> {
    if u.role == "admin" {
        return Ok(true);
    }
    Ok(grant_known(c, id)? && crate::access::Policy::load(c, &u.username)?.can_view_camera(id))
}
pub(in crate::http) fn status_for(
    c: &Connection,
    u: &crate::auth::PublicAccount,
    value: Value,
) -> ApiResult {
    if u.role == "admin" {
        return Ok(Json(value));
    }
    let mut rows = vec![];
    for row in value["cameras"].as_array().into_iter().flatten() {
        if let Some(id) = row["id"].as_str() {
            if view_allowed(c, u, id).map_err(internal)? {
                rows.push(json!({"id":id,"state":row["state"]}))
            }
        }
    }
    Ok(Json(json!({"state":value["state"],"cameras":rows})))
}
pub(in crate::http) fn read_in(
    app: &App,
    c: &Connection,
    u: &crate::auth::PublicAccount,
) -> ApiResult {
    if !app.production {
        return Err(denied());
    }
    let mut value = list(c)?.0;
    if u.role == "admin" {
        let enabled = streams::ptz_enabled(app);
        value["ptz_control_enabled"] = json!(enabled);
        if let Ok(id) = std::env::var("TUYA_HIKVISION_PTZ_CAMERA_ID") {
            let ready = std::env::var_os("TUYA_HIKVISION_PTZ_HELPER")
                .map(std::path::PathBuf::from)
                .is_some_and(|p| p.is_absolute() && p.is_file());
            for row in value["cameras"].as_array_mut().into_iter().flatten() {
                let selected = row["id"].as_str() == Some(id.as_str());
                row["ptz_supported"] = json!(
                    enabled
                        && selected
                        && ready
                        && row["enabled"] == true
                        && row["archived"] == false
                        && row["pending"] == false
                );
                if selected {
                    row["ptz_protocol"] = json!("hcnetsdk");
                    row["ptz_hold"] = json!(enabled && ready && streams::native_hold_available());
                }
            }
        }
        return Ok(Json(value));
    }
    let mut rows = vec![];
    for row in value["cameras"].as_array().into_iter().flatten() {
        if let Some(id) = row["id"].as_str() {
            if view_allowed(c, u, id).map_err(internal)? {
                rows.push(json!({"id":id,"name":row["name"],"enabled":row["enabled"],"archived":false,"has_substream":row["has_substream"]}));
            }
        }
    }
    Ok(Json(json!({"cameras":rows,"ptz_control_enabled":false})))
}
fn new_id() -> std::result::Result<String, ApiError> {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).map_err(internal)?;
    Ok(format!("cam_{}", hex::encode(b)))
}
pub(in crate::http) fn save_in(
    app: &App,
    c: &Connection,
    _: &crate::auth::PublicAccount,
    mut b: Save,
) -> ApiResult {
    if !app.production {
        return Err(denied());
    }
    let nets = super::registry::networks().map_err(|_| invalid())?;
    let name = b.name.trim();
    if name.is_empty()
        || name.chars().count() > 100
        || name.chars().any(char::is_control)
        || !address_ok(&b.address, &nets)
        || b.port == 0
        || !matches!(b.mode.as_str(), "off" | "continuous" | "motion")
        || !(1..=365).contains(&b.days)
        || b.revision < 0
    {
        return Err(invalid());
    }
    c.execute_batch(TABLE).map_err(internal)?;
    let old = if b.id.is_empty() {
        if b.revision != 0 {
            return Err(conflict());
        }
        if c.query_row("SELECT count(*) FROM camera_registry", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(internal)?
            >= 128
        {
            return Err(conflict());
        }
        None
    } else {
        if !id_ok(&b.id) {
            return Err(invalid());
        }
        let r = get_row(c, &b.id).map_err(internal)?.ok_or_else(conflict)?;
        if r.revision != b.revision {
            return Err(conflict());
        }
        Some(r)
    };
    let id = if old.is_some() {
        b.id.clone()
    } else {
        new_id()?
    };
    let transport = b.transport.take().unwrap_or_else(|| {
        old.as_ref()
            .map(|r| r.transport.clone())
            .unwrap_or_else(|| "rtsp_tcp".into())
    });
    let detect = b
        .detect_objects
        .unwrap_or_else(|| old.as_ref().is_some_and(|r| r.detect_objects));
    if !transport_ok(&transport) {
        return Err(invalid());
    }
    // stored: is a per-field reference, valid only for this unchanged camera identity.
    // Never accept internal path: tokens from clients.
    let path_vault = vault(app)?;
    let main_path = prepare_path(
        &path_vault,
        &b.address,
        b.port,
        &b.main_path,
        old.as_ref(),
        old.as_ref().map(|r| r.main_path.as_str()),
    )?;
    let sub_path = prepare_path(
        &path_vault,
        &b.address,
        b.port,
        &b.sub_path,
        old.as_ref(),
        old.as_ref().map(|r| r.sub_path.as_str()),
    )?;
    if main_path.is_empty() {
        return Err(invalid());
    }
    // ONVIF tokens describe RTSP, not other protocols.
    if !paths_match_transport(&transport, &main_path, &sub_path) {
        return Err(invalid());
    }

    let token = match (b.username.take(), b.password.take()) {
        (Some(username), Some(password)) => {
            let s = Secret { username, password };
            if !credentials(&s) {
                return Err(invalid());
            }
            let raw = zeroize::Zeroizing::new(serde_json::to_vec(&s).map_err(internal)?);
            vault(app)?.encrypt_camera(&raw).map_err(internal)?
        }
        (None, None) if old.is_some() => {
            if !old.as_ref().is_some_and(|r| {
                r.address == b.address && r.port == b.port && r.transport == transport
            }) {
                return Err(invalid());
            }
            c.query_row(
                "SELECT secret FROM camera_registry WHERE id=?1",
                [&id],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .map_err(internal)?
        }
        (None, None) => {
            let raw = zeroize::Zeroizing::new(
                serde_json::to_vec(&Secret {
                    username: String::new(),
                    password: String::new(),
                })
                .map_err(internal)?,
            );
            vault(app)?.encrypt_camera(&raw).map_err(internal)?
        }
        _ => return Err(invalid()),
    };
    let mac = match b.mac.take() {
        Some(s) if s.is_empty() => String::new(),
        Some(s) => camera_mac(&s).ok_or_else(invalid)?,
        None => old
            .as_ref()
            .filter(|r| r.address == b.address)
            .map(|r| r.mac.clone())
            .unwrap_or_default(),
    };
    // Compare the clear path values, not randomized encrypted tokens. A no-op save
    // still goes through post-commit synchronization, so legacy pending rows recover.
    let same_path = |old: &str, new: &str| -> bool {
        if old.is_empty() || new.is_empty() {
            return old == new;
        }
        resolve_path_with_vault(&path_vault, &b.address, b.port, old)
            .ok()
            .zip(resolve_path_with_vault(&path_vault, &b.address, b.port, new).ok())
            .is_some_and(|(a, b)| a.as_str() == b.as_str())
    };
    let same_main = old.as_ref().is_some_and(|r| {
        r.address == b.address && r.port == b.port && same_path(&r.main_path, &main_path)
    });
    if let Some(r) = &old {
        if !r.archived
            && protected_path(&r.main_path)
            && protected_path(&r.sub_path)
            && same_main
            && same_path(&r.sub_path, &sub_path)
            && r.name == name
            && r.transport == transport
            && r.detect_objects == detect
            && r.mac == mac
            && r.enabled == b.enabled
            && r.mode == b.mode
            && r.days == b.days
        {
            let prior: Vec<u8> = c
                .query_row(
                    "SELECT secret FROM camera_registry WHERE id=?1",
                    [&id],
                    |x| x.get(0),
                )
                .map_err(internal)?;
            let a = path_vault.camera_secret(&prior).map_err(internal)?;
            let z = path_vault.camera_secret(&token).map_err(internal)?;
            if a.as_slice() == z.as_slice() {
                return Ok(Json(public(r)));
            }
        }
    }
    let rev = b.revision.checked_add(1).ok_or_else(invalid)?;
    c.execute("INSERT INTO camera_registry(id,revision,name,address,port,main_path,sub_path,secret,enabled,mode,days,archived) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,0) ON CONFLICT(id) DO UPDATE SET revision=excluded.revision,name=excluded.name,address=excluded.address,port=excluded.port,main_path=excluded.main_path,sub_path=excluded.sub_path,secret=excluded.secret,enabled=excluded.enabled,mode=excluded.mode,days=excluded.days,archived=0",params![id,rev,name,b.address,b.port,main_path,sub_path,token,b.enabled,b.mode,b.days]).map_err(internal)?;
    if old.as_ref().is_some_and(|r| {
        r.address != b.address || r.port != b.port || r.transport != transport || !same_main
    }) {
        if detection_settings(c, &id)?.is_some() {
            c.execute(
                "UPDATE camera_detection SET settings=?2 WHERE id=?1",
                params![
                    id,
                    serde_json::to_string(&DetectionSettings::default()).map_err(internal)?
                ],
            )
            .map_err(internal)?;
        }
    }
    c.execute_batch(OPTIONS).map_err(internal)?;
    c.execute("INSERT INTO camera_options(id,transport,detect_objects) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET transport=excluded.transport,detect_objects=excluded.detect_objects",params![id,transport,detect]).map_err(internal)?;
    c.execute_batch(IDENTITY).map_err(internal)?;
    if mac.is_empty() {
        c.execute("DELETE FROM camera_identity WHERE id=?1", [&id])
            .map_err(internal)?;
    } else {
        c.execute("INSERT INTO camera_identity(id,mac) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET mac=excluded.mac",params![id,mac]).map_err(internal)?;
    }
    Ok(Json(public(
        &get_row(c, &id).map_err(internal)?.ok_or_else(conflict)?,
    )))
}
pub(in crate::http) fn archive_in(
    app: &App,
    c: &Connection,
    _: &crate::auth::PublicAccount,
    b: Change,
) -> ApiResult {
    if !app.production {
        return Err(denied());
    }
    if !id_ok(&b.id) {
        return Err(invalid());
    }
    let r = get_row(c, &b.id).map_err(internal)?.ok_or_else(conflict)?;
    if r.revision != b.revision {
        return Err(conflict());
    }
    if r.archived && !r.enabled {
        return Ok(Json(public(&r)));
    }
    r.revision.checked_add(1).ok_or_else(invalid)?;
    c.execute(
        "UPDATE camera_registry SET archived=1,enabled=0,revision=revision+1 WHERE id=?1",
        [&b.id],
    )
    .map_err(internal)?;
    Ok(Json(public(
        &get_row(c, &b.id).map_err(internal)?.ok_or_else(conflict)?,
    )))
}
fn detection_settings(
    c: &Connection,
    id: &str,
) -> std::result::Result<Option<DetectionSettings>, ApiError> {
    let present:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='camera_detection')",[],|r|r.get(0)).map_err(internal)?;
    if !present {
        return Ok(None);
    }
    let raw: Option<String> = c
        .query_row(
            "SELECT settings FROM camera_detection WHERE id=?1",
            [id],
            |r| r.get(0),
        )
        .optional()
        .map_err(internal)?;
    raw.map(|raw| {
        if raw.len() > 2048 {
            return Err(invalid());
        }
        let settings: DetectionSettings = serde_json::from_str(&raw).map_err(internal)?;
        if !settings.valid() {
            return Err(invalid());
        }
        Ok(settings)
    })
    .transpose()
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DetectionChange {
    id: String,
    revision: i64,
    settings: DetectionSettings,
}
async fn web_detection(
    State(app): State<Shared>,
    h: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> ApiResult {
    work(app,move|a,db|{
  let c=db.connection();if !a.production||principal(a,c,&h)?.ok_or_else(unauth)?.role!="admin"{return Err(denied())}
  if !id_ok(&id){return Err(invalid())}let r=get_row(c,&id).map_err(internal)?.filter(|r|!r.archived).ok_or_else(conflict)?;
  let settings=detection_settings(c,&id)?;Ok(Json(json!({"id":id,"revision":r.revision,"configured":settings.is_some(),"settings":settings.unwrap_or_default()})))
 }).await
}
async fn web_detection_save(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<DetectionChange>,
) -> ApiResult {
    super::settings::mutate_camera(app,h,move|a,c,_|{
  if !a.production{return Err(denied())}
  if !id_ok(&b.id)||!b.settings.valid(){return Err(invalid())}
  let r=get_row(c,&b.id).map_err(internal)?.filter(|r|!r.archived&&r.revision==b.revision).ok_or_else(conflict)?;
  let existing=detection_settings(c,&b.id)?;
  if existing.as_ref().is_some_and(|x|serde_json::to_value(x).ok()==serde_json::to_value(&b.settings).ok()){return Ok(Json(json!({"id":b.id,"revision":r.revision,"pending":r.revision!=r.saved_revision})))}
  let revision=r.revision.checked_add(1).ok_or_else(invalid)?;
  c.execute_batch(DETECTION_TABLE).map_err(internal)?;
  c.execute("INSERT INTO camera_detection VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET settings=excluded.settings",params![b.id,serde_json::to_string(&b.settings).map_err(internal)?]).map_err(internal)?;
  c.execute("UPDATE camera_registry SET revision=?2 WHERE id=?1",params![b.id,revision]).map_err(internal)?;
  Ok(Json(json!({"id":b.id,"revision":revision,"pending":true})))
 }).await
}
fn config(r: &Row, s: &Secret) -> Value {
    let main = url(r, &r.main_path, s);
    // For Hikvision channel URLs use the same local go2rtc producer as live
    // playback. This avoids separate camera logins by Frigate FFmpeg.
    let channel = |path: &str| {
        path.to_ascii_lowercase()
            .strip_prefix("/streaming/channels/")
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
    };
    let restream = r.transport == "rtsp_tcp"
        && channel(&r.main_path)
        && (r.sub_path.is_empty() || channel(&r.sub_path));
    let input = |path: &str, suffix: &str, roles: &[&str]| {
        if restream {
            json!({"path":format!("rtsp://127.0.0.1:8554/{}{suffix}",r.id),"roles":roles,"input_args":"preset-rtsp-restream"})
        } else {
            json!({"path":path,"roles":roles,"input_args":preset(&r.transport)})
        }
    };
    let inputs = if r.sub_path.is_empty() {
        json!([input(main.as_str(), "", &["record", "detect"])])
    } else {
        let sub = url(r, &r.sub_path, s);
        json!([
            input(main.as_str(), "", &["record"]),
            input(sub.as_str(), "_sub", &["detect"])
        ])
    };
    let enabled = r.enabled && !r.archived;
    let mut streams = serde_json::Map::new();
    // Prefer native AAC. A separate on-demand audio producer lets go2rtc
    // convert G.711 without forcing a video transcode on H.264 cameras.
    let producers = |id: &str, path: &str, resize: &str| {
        let mut sources = vec![path.to_owned(), format!("ffmpeg:{id}#video=h264{resize}")];
        if r.transport != "http_mjpeg" {
            sources.push(format!("ffmpeg:{id}#audio=aac"));
        }
        json!(sources)
    };
    streams.insert(r.id.clone(), producers(&r.id, main.as_str(), "#width=1280"));
    if !r.sub_path.is_empty() {
        let sub = url(r, &r.sub_path, s);
        let id = format!("{}_sub", r.id);
        streams.insert(id.clone(), producers(&id, sub.as_str(), ""));
    }
    let mut result = json!({"requires_restart":1,"config_data":{"go2rtc":{"streams":streams},"cameras":{(r.id.clone()):{"enabled":enabled,"ffmpeg":{"inputs":inputs},"detect":{"enabled":enabled&&r.detect_objects,"fps":5},"objects":{"track":["person","car"]},"record":{"enabled":enabled&&r.mode!="off","continuous":{"days":if r.mode=="continuous"{r.days}else{0}}, "motion":{"days":if r.mode=="motion"{r.days}else{0}}}}}}});
    // MP4 cannot reliably carry the camera's raw MJPEG. Encode this explicit mode.
    if r.transport == "http_mjpeg" {
        result["config_data"]["cameras"][&r.id]["ffmpeg"]["output_args"]["record"] = json!([
            "-f",
            "segment",
            "-segment_time",
            "10",
            "-segment_format",
            "mp4",
            "-reset_timestamps",
            "1",
            "-strftime",
            "1",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-threads",
            "2",
            "-pix_fmt",
            "yuv420p",
            "-an"
        ]);
    } else {
        result["config_data"]["cameras"][&r.id]["ffmpeg"]["output_args"]["record"] =
            json!("preset-record-generic-audio-aac");
    }
    result
}
fn client() -> std::result::Result<(reqwest::blocking::Client, u16), ApiError> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let port = std::env::var("TUYA_FRIGATE_PORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|p| *p >= 1024)
        .ok_or_else(upstream)?;
    let c = reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(7))
        .build()
        .map_err(|_| upstream())?;
    Ok((c, port))
}
fn response(r: reqwest::blocking::Response) -> std::result::Result<Value, ApiError> {
    if !r.status().is_success() {
        return Err(upstream());
    }
    let mut bytes = zeroize::Zeroizing::new(Vec::new());
    r.take(65537)
        .read_to_end(&mut bytes)
        .map_err(|_| upstream())?;
    if bytes.len() > 65536 {
        return Err(upstream());
    }
    serde_json::from_slice(&bytes).map_err(|_| upstream())
}
fn archive_ready() -> bool {
    let p = std::path::Path::new("/mnt/video-archive");
    let Ok(a) = std::fs::metadata(p) else {
        return false;
    };
    let Ok(b) = std::fs::metadata("/") else {
        return false;
    };
    a.dev() != b.dev() && p.join("frigate").is_dir()
}
// These write-side helpers are called only under LOCK. No SQLite writer or
// controller guard is held over the loopback HTTP calls.
fn sync_authorized(
    app: &App,
    authorized: &impl Fn() -> std::result::Result<bool, ApiError>,
) -> std::result::Result<(), ApiError> {
    if !app.production || !app.admin_write || !app.writes_allowed() || !authorized()? {
        return Err(denied());
    }
    Ok(())
}
fn current_row(c: &Connection, b: &Change) -> std::result::Result<Row, ApiError> {
    if !id_ok(&b.id) {
        return Err(invalid());
    }
    get_row(c, &b.id)
        .map_err(internal)?
        .filter(|r| r.revision == b.revision)
        .ok_or_else(conflict)
}
fn mark_transferred(app: &App, row: &Row) -> std::result::Result<(), ApiError> {
    let mut cache = crate::cache::Cache::open(&app.db).map_err(internal)?;
    let tx = cache
        .writer()
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(internal)?;
    tx.execute_batch(RESTART_TABLE).map_err(internal)?;
    if tx
        .execute(
            "UPDATE camera_registry SET saved_revision=?2 WHERE id=?1 AND revision=?2",
            params![row.id, row.revision],
        )
        .map_err(internal)?
        != 1
    {
        return Err(conflict());
    }
    tx.execute("INSERT INTO camera_frigate_restart(id,revision) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET revision=excluded.revision",params![row.id,row.revision]).map_err(internal)?;
    tx.commit().map_err(internal)
}
fn transfer_locked(
    app: &App,
    c: &Connection,
    b: &Change,
    authorized: &impl Fn() -> std::result::Result<bool, ApiError>,
) -> std::result::Result<(), ApiError> {
    sync_authorized(app, authorized)?;
    if !archive_ready() {
        return Err(invalid());
    }
    let mut row = current_row(c, b)?;
    if row.saved_revision == row.revision {
        return Ok(());
    }
    let nets = super::registry::networks().map_err(|_| invalid())?;
    if !address_ok(&row.address, &nets) || row.port == 0 || !transport_ok(&row.transport) {
        return Err(invalid());
    }
    row.main_path = resolve_path(app, &row.address, row.port, &row.main_path)?.to_string();
    if !row.sub_path.is_empty() {
        row.sub_path = resolve_path(app, &row.address, row.port, &row.sub_path)?.to_string();
    }
    let token: Vec<u8> = c
        .query_row(
            "SELECT secret FROM camera_registry WHERE id=?1",
            [&row.id],
            |r| r.get(0),
        )
        .map_err(internal)?;
    let raw = vault(app)?.camera_secret(&token).map_err(internal)?;
    let s: Secret = serde_json::from_slice(&raw).map_err(internal)?;
    if !credentials(&s) {
        return Err(invalid());
    }
    let (client, port) = client()?;
    let ver = client
        .get(format!("http://127.0.0.1:{port}/api/version"))
        .timeout(Duration::from_secs(4))
        .send()
        .map_err(|_| upstream())?;
    if !ver.status().is_success() {
        return Err(upstream());
    }
    let mut version = String::new();
    ver.take(128)
        .read_to_string(&mut version)
        .map_err(|_| upstream())?;
    if !version
        .trim_matches(|c: char| c == '"' || c.is_whitespace())
        .starts_with("0.18.4")
    {
        return Err(upstream());
    }
    // Serialize only a fixed per-camera projection; never forward arbitrary YAML or URLs.
    let mut body = config(&row, &s);
    if let Some(settings) = detection_settings(c, &row.id)? {
        settings.project(&mut body["config_data"]["cameras"][&row.id], &row.id)
    }
    let encoded = zeroize::Zeroizing::new(serde_json::to_vec(&body).map_err(internal)?);
    use zeroize::Zeroize;
    if let Some(inputs) = body["config_data"]["cameras"][&row.id]["ffmpeg"]["inputs"].as_array_mut()
    {
        for input in inputs {
            if let Value::String(mut p) = std::mem::take(&mut input["path"]) {
                p.zeroize();
            }
        }
    }
    if let Some(streams) = body["config_data"]["go2rtc"]["streams"].as_object_mut() {
        for stream in streams.values_mut() {
            if let Some(items) = stream.as_array_mut() {
                for x in items {
                    if let Value::String(mut p) = std::mem::take(x) {
                        p.zeroize();
                    }
                }
            }
        }
    }
    sync_authorized(app, authorized)?;
    let result = response(
        client
            .put(format!("http://127.0.0.1:{port}/api/config/set"))
            .header("Content-Type", "application/json")
            .body(encoded.to_vec())
            .send()
            .map_err(|_| upstream())?,
    )?;
    if result["success"] != true {
        return Err(upstream());
    }
    // Once acknowledged, record this fact regardless of subsequent session revocation;
    // the restart will still require fresh authorization. On failure, a later retry is safe.
    mark_transferred(app, &row)
}
fn restart_locked(
    app: &App,
    c: &Connection,
    authorized: &impl Fn() -> std::result::Result<bool, ApiError>,
) -> std::result::Result<(), ApiError> {
    sync_authorized(app, authorized)?;
    if !archive_ready() {
        return Err(invalid());
    }
    let (client, port) = client()?;
    sync_authorized(app, authorized)?;
    let r = client
        .post(format!("http://127.0.0.1:{port}/api/restart"))
        .timeout(Duration::from_secs(4))
        .send()
        .map_err(|_| upstream())?;
    if response(r)?["success"] != true {
        return Err(upstream());
    }
    // The request was acknowledged, not necessarily completed. LOCK serializes
    // transfers/restarts; no later revision can be inserted while clearing markers.
    if restart_table_exists(c).map_err(internal)? {
        let mut cache = crate::cache::Cache::open(&app.db).map_err(internal)?;
        cache
            .writer()
            .execute("DELETE FROM camera_frigate_restart", [])
            .map_err(internal)?;
    }
    Ok(())
}
fn sync_revision_locked(
    app: &App,
    c: &Connection,
    b: &Change,
    authorized: &impl Fn() -> std::result::Result<bool, ApiError>,
) -> ApiResult {
    sync_authorized(app, authorized)?;
    let row = current_row(c, b)?;
    let mut error = None;
    if row.saved_revision != row.revision {
        if let Err(e) = transfer_locked(app, c, b, authorized) {
            if matches!(e.0, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                return Err(e);
            }
            error=Some("Настройки сохранены в HomeAiServer. Frigate не подтвердил передачу; повторите синхронизацию.");
        }
    }
    let row = current_row(c, b)?;
    let pending = row.saved_revision != row.revision;
    let mut restart_requested = false;
    if !pending && restart_pending(c, &b.id).map_err(internal)? && error.is_none() {
        match restart_locked(app,c,authorized){
   Ok(())=>restart_requested=true,
   Err(e) if matches!(e.0,StatusCode::UNAUTHORIZED|StatusCode::FORBIDDEN)=>return Err(e),
   Err(_)=>error=Some("Настройки переданы Frigate, но запрос перезапуска не подтверждён; повторите синхронизацию.")
  }
    }
    sync_authorized(app, authorized)?;
    let row = current_row(c, b)?;
    let pending = row.saved_revision != row.revision;
    let restart_required = !pending && restart_pending(c, &b.id).map_err(internal)?;
    Ok(Json(
        json!({"id":row.id,"revision":row.revision,"saved_revision":row.saved_revision,"saved":!pending,"pending":pending,"restart_required":restart_required,"restart_requested":restart_requested,"sync_error":error}),
    ))
}
pub(in crate::http) async fn mutate_and_sync(
    app: Shared,
    authenticate: impl Fn(&App, &Connection) -> std::result::Result<crate::auth::PublicAccount, ApiError>
        + Send
        + 'static,
    mutate: impl FnOnce(&App, &Connection, &crate::auth::PublicAccount) -> ApiResult + Send + 'static,
) -> ApiResult {
    work(app, move |app, db| {
        let c = db.connection();
        let actor = authenticate(app, c)?;
        if actor.role != "admin" || !app.production || !app.admin_write || !app.writes_allowed() {
            return Err(denied());
        }
        let _lock = LOCK.try_lock().map_err(|_| conflict())?;
        let mut result = {
            let _serial = app.camera_write_guard()?;
            let mut cache = crate::cache::Cache::open(&app.db).map_err(internal)?;
            let tx = cache
                .writer()
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(internal)?;
            let actor_now = authenticate(app, &tx)?;
            if actor_now != actor || actor_now.role != "admin" {
                return Err(denied());
            }
            let result = mutate(app, &tx, &actor_now)?;
            tx.commit().map_err(internal)?;
            result.0
        };
        let b = Change {
            id: result["id"].as_str().ok_or_else(invalid)?.to_owned(),
            revision: result["revision"].as_i64().ok_or_else(invalid)?,
        };
        let status = sync_revision_locked(app, c, &b, &|| Ok(authenticate(app, c)? == actor))?.0;
        for key in [
            "saved_revision",
            "saved",
            "pending",
            "restart_required",
            "restart_requested",
            "sync_error",
        ] {
            result[key] = status[key].clone();
        }
        Ok(Json(result))
    })
    .await
}
pub(in crate::http) fn apply_in(
    app: &App,
    c: &Connection,
    b: Change,
    authorized: impl Fn() -> std::result::Result<bool, ApiError>,
) -> ApiResult {
    sync_authorized(app, &authorized)?;
    let _lock = LOCK.try_lock().map_err(|_| conflict())?;
    sync_revision_locked(app, c, &b, &authorized)
}
pub(in crate::http) fn restart_in(
    app: &App,
    c: &Connection,
    authorized: impl Fn() -> std::result::Result<bool, ApiError>,
) -> ApiResult {
    sync_authorized(app, &authorized)?;
    let _lock = LOCK.try_lock().map_err(|_| conflict())?;
    restart_locked(app, c, &authorized)?;
    sync_authorized(app, &authorized)?;
    Ok(Json(
        json!({"restart_requested":true,"restart_required":false}),
    ))
}
async fn web_list(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    work(app, move |app, db| {
        let u = principal(app, db.connection(), &h)?.ok_or_else(unauth)?;
        read_in(app, db.connection(), &u)
    })
    .await
}
async fn web_save(State(app): State<Shared>, h: HeaderMap, Json(b): Json<Save>) -> ApiResult {
    super::settings::mutate_camera(app, h, move |app, c, u| save_in(app, c, u, b)).await
}
async fn web_archive(State(app): State<Shared>, h: HeaderMap, Json(b): Json<Change>) -> ApiResult {
    super::settings::mutate_camera(app, h, move |app, c, u| archive_in(app, c, u, b)).await
}
async fn web_apply(State(app): State<Shared>, h: HeaderMap, Json(b): Json<Change>) -> ApiResult {
    post_header(&h)?;
    work(app, move |app, db| {
        let c = db.connection();
        apply_in(app, c, b, || {
            Ok(principal(app, c, &h)?.is_some_and(|u| u.role == "admin"))
        })
    })
    .await
}
async fn web_restart(State(app): State<Shared>, h: HeaderMap, Json(_): Json<Empty>) -> ApiResult {
    post_header(&h)?;
    work(app, move |app, db| {
        restart_in(app, db.connection(), || {
            Ok(principal(app, db.connection(), &h)?.is_some_and(|u| u.role == "admin"))
        })
    })
    .await
}
static PTZ_CONTROL: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
async fn web_ptz(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<streams::PtzMove>,
) -> ApiResult {
    ptz_for(app, h, b, false).await
}
async fn mobile_ptz(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<streams::PtzMove>,
) -> ApiResult {
    ptz_for(app, h, b, true).await
}
fn ptz_admin(
    a: &App,
    c: &Connection,
    h: &HeaderMap,
    mobile: bool,
) -> std::result::Result<bool, ApiError> {
    if mobile {
        Ok(a.sessions
            .principal(c, &token(h)?)
            .map_err(internal)?
            .ok_or_else(unauthorized)?
            .role
            == "admin")
    } else {
        Ok(principal(a, c, h)?.ok_or_else(unauth)?.role == "admin")
    }
}
async fn ptz_for(app: Shared, h: HeaderMap, b: streams::PtzMove, mobile: bool) -> ApiResult {
    post_header(&h)?;
    let _ = work(app.clone(), {
        let h = h.clone();
        move |a, db| {
            if !streams::ptz_enabled(a) || !ptz_admin(a, db.connection(), &h, mobile)? {
                return Err(denied());
            }
            Ok(Json(json!(true)))
        }
    })
    .await?;
    let field = if mobile { "authorization" } else { "cookie" };
    let auth = h.get(field).ok_or_else(denied)?;
    let mut owner = [0u8; 32];
    owner.copy_from_slice(ring::digest::digest(&ring::digest::SHA256, auth.as_bytes()).as_ref());
    if b.is_hold_signal() {
        return b.signal(owner);
    }
    let permit = PTZ_CONTROL.try_acquire().map_err(|_| conflict())?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let db = Storage::open(&app.db).map_err(internal)?;
        let c = db.connection();
        streams::ptz_move_in(&app, c, b, owner, || ptz_admin(&app, c, &h, mobile))
    })
    .await
    .map_err(internal)?
}
async fn web_probe(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<streams::Probe>,
) -> ApiResult {
    post_header(&h)?;
    work(app, move |a, db| {
        streams::probe_in(a, b, || {
            Ok(principal(a, db.connection(), &h)?.is_some_and(|u| u.role == "admin"))
        })
    })
    .await
}
// Fixed vendor path hints; never discover credentials or initiate a connection.
fn vendor_presets() -> Value {
    json!({"presets":[
 {"vendor":"Hikvision","transport":"rtsp_tcp","port":554,"main_path":"/Streaming/Channels/101","sub_path":"/Streaming/Channels/102"},
 {"vendor":"Dahua","transport":"rtsp_tcp","port":554,"main_path":"/cam/realmonitor?channel=1&subtype=0","sub_path":"/cam/realmonitor?channel=1&subtype=1"},
 {"vendor":"Reolink","transport":"rtsp_tcp","port":554,"main_path":"/Preview_01_main","sub_path":"/Preview_01_sub"}
],"verified_stream":false})
}
async fn web_presets(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    work(app, move |a, db| {
        if !a.production || principal(a, db.connection(), &h)?.ok_or_else(unauth)?.role != "admin" {
            return Err(denied());
        }
        Ok(Json(vendor_presets()))
    })
    .await
}
async fn web_verify(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<verify::Verify>,
) -> ApiResult {
    post_header(&h)?;
    work(app, move |a, db| {
        verify::verify_in(a, b, || {
            Ok(principal(a, db.connection(), &h)?.is_some_and(|u| u.role == "admin"))
        })
    })
    .await
}
pub(in crate::http) static VERIFY_STREAMS: tokio::sync::Semaphore =
    tokio::sync::Semaphore::const_new(1);
async fn web_verify_streams(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<verify::VerifyStreams>,
) -> ApiResult {
    post_header(&h)?;
    let _ = work(app.clone(), {
        let h = h.clone();
        move |a, db| {
            if !a.production
                || principal(a, db.connection(), &h)?.ok_or_else(unauth)?.role != "admin"
            {
                return Err(denied());
            }
            Ok(Json(json!(true)))
        }
    })
    .await?;
    let permit = VERIFY_STREAMS.try_acquire().map_err(|_| {
        ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "Проверка видеопотоков уже выполняется",
        )
    })?;
    let result = tokio::task::spawn_blocking(move || {
        let db = Storage::open(&app.db).map_err(internal)?;
        let c = db.connection();
        verify::verify_streams_in(&app, c, b, || {
            Ok(principal(&app, c, &h)?.is_some_and(|u| u.role == "admin"))
        })
    })
    .await
    .map_err(internal)?;
    drop(permit);
    result
}
pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/cameras/presets", get(web_presets))
        .route("/api/cameras/verify", post(web_verify))
        .route("/api/cameras/verify-streams", post(web_verify_streams))
        .route("/api/cameras/probe", post(web_probe))
        .route("/api/cameras/ptz", post(web_ptz))
        .route("/api/v1/cameras/ptz", post(mobile_ptz))
        .route("/api/cameras/detection/{id}", get(web_detection))
        .route("/api/cameras/detection", post(web_detection_save))
        .route("/api/cameras", get(web_list).post(web_save))
        .route("/api/cameras/archive", post(web_archive))
        .route("/api/cameras/apply", post(web_apply))
        .route("/api/cameras/restart-frigate", post(web_restart))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_marks_registry_matches_without_secrets_or_collapsing_channels() {
        let db = Connection::open_in_memory().unwrap();
        let source = json!({"devices":[{"address":"192.168.1.2"},{"address":"192.168.1.3"}],"stream_candidates":[{"address":"192.168.1.4"}],"other_hosts":[{"address":"192.168.1.5"}]});
        let empty = annotate_discovery(&db, source.clone()).ok().unwrap().0;
        assert_eq!(empty["devices"][0]["registry_status"], "new");
        db.execute_batch(TABLE).unwrap();
        for (id, addr, name, archived, enabled) in [
            ("a", "192.168.1.2", "channel one", false, true),
            ("b", "192.168.1.2", "channel two", false, false),
            ("c", "192.168.1.4", "archived camera", true, false),
            ("d", "192.168.1.5", "manual camera", false, true),
        ] {
            db.execute("INSERT INTO camera_registry(id,revision,name,address,port,main_path,sub_path,secret,enabled,mode,days,archived) VALUES(?1,1,?2,?3,554,'/SECRET_PATH','',X'0102',?4,'continuous',30,?5)",params![id,name,addr,enabled,archived]).unwrap();
        }
        let out = annotate_discovery(&db, source).ok().unwrap().0;
        assert_eq!(out["devices"][0]["registry_status"], "added");
        assert_eq!(
            out["devices"][0]["registered_cameras"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(out["devices"][1]["registry_status"], "new");
        assert_eq!(out["stream_candidates"][0]["registry_status"], "archived");
        assert_eq!(out["other_hosts"][0]["registry_status"], "added");
        assert!(!out.to_string().contains("SECRET_PATH"));
        assert!(!out.to_string().contains("secret"));
    }
    #[test]
    fn vendor_hints_only_paths() {
        let v = vendor_presets();
        assert_eq!(v["verified_stream"], false);
        for p in v["presets"].as_array().unwrap() {
            assert_eq!(p["transport"], "rtsp_tcp");
            assert!(path_ok(p["main_path"].as_str().unwrap()));
            assert!(path_ok(p["sub_path"].as_str().unwrap()));
            assert_ne!(p["main_path"], p["sub_path"]);
            assert!(p.get("username").is_none());
            assert!(p.get("password").is_none())
        }
    }
    fn fixture() -> Row {
        Row {
            id: "cam_0123456789abcdef0123456789abcdef".into(),
            revision: 1,
            name: "Test".into(),
            address: "10.10.10.3".into(),
            port: 554,
            main_path: "/Streaming/Channels/101".into(),
            sub_path: "/Streaming/Channels/102".into(),
            enabled: true,
            mode: "continuous".into(),
            days: 30,
            archived: false,
            saved_revision: 0,
            transport: "rtsp_tcp".into(),
            detect_objects: false,
            mac: String::new(),
        }
    }
    #[test]
    fn paths_and_network() {
        for p in [
            "file:///x",
            "//evil",
            "/a\n",
            "/x#exec",
            "/a b",
            "/x@host",
            "/x{ENV}",
        ] {
            assert!(!path_ok(p))
        }
        assert!(path_ok("/cam/realmonitor?channel=1&subtype=0"));
        let n = [crate::control::Network::parse("10.10.10.0/24").unwrap()];
        assert!(address_ok("10.10.10.3", &n));
        assert!(!address_ok("127.0.0.1", &n));
        assert!(!address_ok("10.10.11.3", &n));
    }
    #[test]
    fn secret_projection_and_config() {
        let mut r = fixture();
        let s = Secret {
            username: "u@x".into(),
            password: "a b:#{}%".into(),
        };
        assert!(!public(&r).to_string().contains("password"));
        let c = config(&r, &s);
        let cam = &c["config_data"]["cameras"][&r.id];
        assert_eq!(cam["record"]["continuous"]["days"], 30);
        assert_eq!(
            c["config_data"]["go2rtc"]["streams"][&r.id][0],
            "rtsp://u%40x:a%20b%3A%23%7B%7D%25@10.10.10.3:554/Streaming/Channels/101"
        );
        r.archived = true;
        assert_eq!(
            config(&r, &s)["config_data"]["cameras"][&r.id]["record"]["enabled"],
            false
        );
    }
    #[test]
    fn audio_producers_and_recording() {
        let mut r = fixture();
        let s = Secret {
            username: "u".into(),
            password: "p".into(),
        };
        for transport in ["rtsp_tcp", "http_mjpeg"] {
            r.transport = transport.into();
            let v = config(&r, &s);
            let cfg = &v["config_data"];
            for id in [r.id.clone(), format!("{}_sub", r.id)] {
                let streams = &cfg["go2rtc"]["streams"][&id];
                assert!(streams[1].as_str().unwrap().contains("#video=h264"));
                if transport == "http_mjpeg" {
                    assert_eq!(streams.as_array().unwrap().len(), 2)
                } else {
                    assert_eq!(streams[2], format!("ffmpeg:{id}#audio=aac"))
                }
            }
            if transport == "rtsp_tcp" {
                assert_eq!(
                    cfg["cameras"][&r.id]["ffmpeg"]["output_args"]["record"],
                    "preset-record-generic-audio-aac"
                );
            }
        }
    }
    #[test]
    fn channel_restream_roles_and_fallback() {
        let mut r = fixture();
        let s = Secret {
            username: "u".into(),
            password: "p".into(),
        };
        let inputs =
            |r: &Row| config(r, &s)["config_data"]["cameras"][&r.id]["ffmpeg"]["inputs"].clone();
        let pair = inputs(&r);
        for (i, suffix, role) in [(0usize, "", "record"), (1, "_sub", "detect")] {
            assert_eq!(
                pair[i]["path"],
                format!("rtsp://127.0.0.1:8554/{}{suffix}", r.id)
            );
            assert_eq!(pair[i]["roles"], json!([role]));
            assert_eq!(pair[i]["input_args"], "preset-rtsp-restream");
        }
        r.sub_path.clear();
        assert_eq!(inputs(&r)[0]["roles"], json!(["record", "detect"]));
        r.main_path = "/live/stream".into();
        assert_eq!(inputs(&r)[0]["input_args"], "preset-rtsp-generic");
    }
    #[test]
    fn transport_and_detection_projection() {
        let mut r = fixture();
        let s = Secret {
            username: String::new(),
            password: String::new(),
        };
        for (t, scheme, preset) in [
            ("rtsp_udp", "rtsp", "preset-rtsp-udp"),
            ("http_mjpeg", "http", "preset-http-mjpeg-generic"),
            ("http_flv", "http", "preset-http-reolink"),
            ("rtmp", "rtmp", "preset-rtmp-generic"),
        ] {
            r.transport = t.into();
            r.detect_objects = true;
            let v = config(&r, &s);
            let c = &v["config_data"]["cameras"][&r.id];
            assert!(c["ffmpeg"]["inputs"][0]["path"]
                .as_str()
                .unwrap()
                .starts_with(&format!("{scheme}://")));
            assert_eq!(c["ffmpeg"]["inputs"][0]["input_args"], preset);
            assert_eq!(c["detect"]["enabled"], true);
            assert!(transport_ok(t));
        }
        assert!(!transport_ok("file"));
        assert!(!transport_ok("exec"));
    }
    #[test]
    fn legacy_projection_never_returns_path() {
        let mut r = fixture();
        r.main_path = "/stream?pass=synthetic_fixture".into();
        r.sub_path = "/hidden/synthetic_token".into();
        let v = public(&r);
        assert_eq!(v["main_path"], "stored:");
        assert_eq!(v["sub_path"], "stored:");
        assert!(!v.to_string().contains("synthetic"));
        r.sub_path.clear();
        let v = public(&r);
        assert_eq!(v["sub_path"], "");
        assert_eq!(v["has_substream"], false);
    }
    #[test]
    fn stored_paths_are_encrypted_and_bound_to_camera() {
        use std::{fs, io::Write, os::unix::fs::OpenOptionsExt};
        let dir = std::env::temp_dir().join(format!(
            "tuya-camera-path-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let key = dir.join("master.key");
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&key)
            .unwrap()
            .write_all(fernet::Fernet::generate_key().as_bytes())
            .unwrap();
        let v = Vault::open(&key).unwrap();
        for path in [
            "/stream?pass=synthetic_fixture",
            "/synthetic_fixture/stream",
            "/cam/realmonitor?channel=1&subtype=0",
        ] {
            let sealed = sealed_camera_path(&v, "192.168.100.10", 554, path)
                .ok()
                .unwrap();
            assert!(sealed.starts_with("path:"));
            assert!(!sealed.contains("synthetic_fixture"));
            assert_eq!(
                resolve_path_with_vault(&v, "192.168.100.10", 554, &sealed)
                    .ok()
                    .unwrap()
                    .as_str(),
                path
            );
            assert!(resolve_path_with_vault(&v, "192.168.100.11", 554, &sealed).is_err());
            assert!(resolve_path_with_vault(&v, "192.168.100.10", 555, &sealed).is_err());
        }
        let discovered = SealedPath {
            kind: "onvif-path-v1".into(),
            address: "192.168.100.10".into(),
            port: 554,
            path: "/onvif?token=synthetic".into(),
        };
        let raw = zeroize::Zeroizing::new(serde_json::to_vec(&discovered).unwrap());
        let onvif = format!(
            "onvif:{}",
            String::from_utf8(v.encrypt_camera(&raw).unwrap()).unwrap()
        );
        assert_eq!(
            resolve_path_with_vault(&v, "192.168.100.10", 554, &onvif)
                .ok()
                .unwrap()
                .as_str(),
            discovered.path
        );
        assert_eq!(
            prepare_path(&v, "192.168.100.10", 554, &onvif, None, None)
                .ok()
                .unwrap(),
            onvif
        );
        assert!(paths_match_transport("rtsp_tcp", &onvif, ""));
        assert!(!paths_match_transport("http_mjpeg", &onvif, ""));
        let mut c = fixture();
        c.main_path = resolve_path_with_vault(&v, "192.168.100.10", 554, &onvif)
            .ok()
            .unwrap()
            .to_string();
        c.sub_path.clear();
        let cfg = config(
            &c,
            &Secret {
                username: String::new(),
                password: String::new(),
            },
        );
        assert!(cfg["config_data"]["go2rtc"]["streams"][&c.id][0]
            .as_str()
            .unwrap()
            .ends_with(&discovered.path));
        assert!(resolve_path_with_vault(&v, "192.168.100.10", 554, "path:forged").is_err());
        assert!(prepare_path(&v, "192.168.100.10", 554, "/encoded%2Fpath", None, None).is_err());
        let token = prepare_path(
            &v,
            "192.168.100.10",
            554,
            "/stream?token=synthetic",
            None,
            None,
        )
        .ok()
        .unwrap();
        assert!(!token.contains("synthetic"));
        let mut old = fixture();
        old.address = "192.168.100.10".into();
        old.main_path = "/legacy?pass=synthetic_fixture".into();
        old.sub_path.clear();
        let kept = prepare_path(
            &v,
            &old.address,
            old.port,
            "stored:",
            Some(&old),
            Some(&old.main_path),
        )
        .ok()
        .unwrap();
        assert!(!kept.contains("synthetic"));
        assert_eq!(
            resolve_path_with_vault(&v, &old.address, old.port, &kept)
                .ok()
                .unwrap()
                .as_str(),
            old.main_path
        );
        assert!(prepare_path(
            &v,
            "192.168.100.11",
            old.port,
            "stored:",
            Some(&old),
            Some(&old.main_path)
        )
        .is_err());
        assert!(prepare_path(
            &v,
            &old.address,
            555,
            "stored:",
            Some(&old),
            Some(&old.main_path)
        )
        .is_err());
        assert!(prepare_path(&v, &old.address, old.port, "stored:", None, None).is_err());
        assert!(prepare_path(
            &v,
            &old.address,
            old.port,
            "stored:",
            Some(&old),
            Some(&old.sub_path)
        )
        .is_err());
        assert!(prepare_path(
            &v,
            &old.address,
            old.port,
            &kept,
            Some(&old),
            Some(&old.main_path)
        )
        .is_err());
        assert_eq!(
            prepare_path(
                &v,
                &old.address,
                old.port,
                "",
                Some(&old),
                Some(&old.sub_path)
            )
            .ok()
            .unwrap(),
            ""
        );

        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn mac_hints_not_identity_authority() {
        assert_eq!(
            camera_mac("02-AA-BB-CC-DD-EE").as_deref(),
            Some("02:aa:bb:cc:dd:ee")
        );
        assert!(camera_mac("ff:ff:ff:ff:ff:ff").is_none());
        assert!(camera_mac("00:00:00:00:00:00").is_none());
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(TABLE).unwrap();
        c.execute_batch(IDENTITY).unwrap();
        let r = fixture();
        c.execute("INSERT INTO camera_registry VALUES(?1,1,'Fixture','10.10.10.3',554,'/x','',X'00',1,'off',1,0,0)",[&r.id]).unwrap();
        c.execute(
            "INSERT INTO camera_identity VALUES(?1,'02:aa:bb:cc:dd:ee')",
            [&r.id],
        )
        .unwrap();
        let out = annotate_discovery(
            &c,
            json!({"devices":[{"address":"10.10.10.4","mac":"02:AA:BB:CC:DD:EE"}]}),
        )
        .ok()
        .unwrap()
        .0;
        assert_eq!(out["devices"][0]["registry_status"], "new");
        assert_eq!(out["devices"][0]["possible_address_changes"][0]["id"], r.id);
        assert_eq!(get_row(&c, &r.id).unwrap().unwrap().address, "10.10.10.3");
        assert!(plan_sources(&c)
            .unwrap()
            .contains(&format!("camera:{}", r.id)));
    }
    #[test]
    fn list_projection_legacy_and_optional_joins() {
        let c = Connection::open_in_memory().unwrap();
        assert_eq!(list(&c).ok().unwrap().0["cameras"], json!([]));
        c.execute_batch(TABLE).unwrap();
        let r = fixture();
        c.execute("INSERT INTO camera_registry VALUES(?1,1,'Fixture','10.10.10.3',554,'/legacy-secret','/secondary-secret',X'00',1,'off',1,0,0)",[&r.id]).unwrap();
        for stage in 0..3 {
            if stage == 1 {
                c.execute_batch(OPTIONS).unwrap();
                c.execute(
                    "INSERT INTO camera_options VALUES(?1,'rtsp_udp',1)",
                    [&r.id],
                )
                .unwrap();
            }
            if stage == 2 {
                c.execute_batch(IDENTITY).unwrap();
                c.execute(
                    "INSERT INTO camera_identity VALUES(?1,'02:aa:bb:cc:dd:ee')",
                    [&r.id],
                )
                .unwrap();
            }
            let projected = list(&c).ok().unwrap().0;
            assert_eq!(
                projected["cameras"][0],
                public(&get_row(&c, &r.id).unwrap().unwrap())
            );
            assert!(!projected.to_string().contains("secret"));
        }
    }
    #[test]
    fn restart_marker_is_separate_from_saved_revision() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(TABLE).unwrap();
        let r = fixture();
        c.execute("INSERT INTO camera_registry VALUES(?1,1,'Fixture','10.10.10.3',554,'/stream','',X'00',1,'off',1,0,1)",[&r.id]).unwrap();
        assert!(!restart_pending(&c, &r.id).unwrap());
        let public_row = || list(&c).ok().unwrap().0["cameras"][0].clone();
        assert_eq!(public_row()["restart_required"], false);
        assert_eq!(public_row()["pending"], false);
        c.execute_batch(RESTART_TABLE).unwrap();
        c.execute("INSERT INTO camera_frigate_restart VALUES(?1,1)", [&r.id])
            .unwrap();
        assert_eq!(public_row()["restart_required"], true);
        assert_eq!(public_row()["pending"], false);
        c.execute("UPDATE camera_registry SET revision=2 WHERE id=?1", [&r.id])
            .unwrap();
        assert_eq!(public_row()["restart_required"], false);
        assert_eq!(public_row()["pending"], true);
    }
    #[test]
    fn registry_schema() {
        let c = Connection::open_in_memory().unwrap();
        assert!(!exists(&c).unwrap());
        c.execute_batch(TABLE).unwrap();
        assert!(exists(&c).unwrap());
        assert!(get_row(&c, &fixture().id).unwrap().is_none());
    }
}
