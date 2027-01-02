//! Native mobile API subset, exclusively on TLS loopback. Not production-ready.
use crate::{
    auth::{LoginResult, Sessions},
    history::{Domain, Outcome},
    storage::Storage,
};
use anyhow::Result;
use axum::{
    extract::{DefaultBodyLimit, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::Arc,
};
use tokio::sync::Semaphore;

#[path = "http_upgrade.rs"]
mod http_upgrade;
#[path = "mobile.rs"]
mod mobile;
#[path = "web.rs"]
mod web;
struct App {
    production: bool,
    write_serial: Option<Arc<crate::controller_lock::Controller>>,
    cloud_sync: Option<(
        std::sync::mpsc::SyncSender<crate::yandex::SyncReply>,
        Arc<std::sync::Mutex<Value>>,
    )>,
    station_lock: std::sync::Mutex<()>,
    poll_metrics: Option<Arc<std::sync::Mutex<Value>>>,
    diagnostics: Option<web::diagnostics::Diagnostics>,
    live_since: Option<i64>,
    smartlife: std::sync::Mutex<crate::smartlife::SmartLife>,
    discovery_hints: std::sync::Mutex<crate::driver_hints::Pending>,
    admin_write: bool,
    preference_lock: Option<std::fs::File>,
    web: Option<web::Web>,
    db: PathBuf,
    sessions: Sessions,
    workers: Arc<Semaphore>,
    cloud: Option<(PathBuf, PathBuf)>,
    pilot: Option<crate::control_pilot::Pilot>,
}
type Shared = Arc<App>;
type ApiResult = std::result::Result<Json<Value>, ApiError>;
struct ApiError(StatusCode, &'static str);
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (self.0, Json(json!({"detail":self.1}))).into_response();
        if self.0 == StatusCode::UNAUTHORIZED {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        response
    }
}
fn internal(_: impl std::fmt::Display) -> ApiError {
    ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
}
fn unauthorized() -> ApiError {
    ApiError(StatusCode::UNAUTHORIZED, "Требуется мобильная авторизация")
}
fn post_header(h: &HeaderMap) -> std::result::Result<(), ApiError> {
    if h.get("x-tuya-request").is_some_and(|v| v == "1") {
        Ok(())
    } else {
        Err(ApiError(StatusCode::FORBIDDEN, "Требуется X-Tuya-Request"))
    }
}
fn token(h: &HeaderMap) -> std::result::Result<String, ApiError> {
    if h.get_all(header::AUTHORIZATION).iter().count() != 1 {
        return Err(unauthorized());
    }
    let value = h
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .ok_or_else(unauthorized)?;
    let (scheme, token) = value.split_once(' ').ok_or_else(unauthorized)?;
    if !scheme.eq_ignore_ascii_case("Bearer")
        || token.len() != crate::auth::SESSION_TOKEN_LEN
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(unauthorized());
    }
    Ok(token.to_owned())
}
impl App {
    fn writes_allowed(&self) -> bool {
        self.preference_lock.is_some() || self.write_serial.is_some()
    }
    fn write_guard(&self) -> std::result::Result<Option<std::sync::MutexGuard<'_, ()>>, ApiError> {
        if !self.writes_allowed() {
            return Err(ApiError(
                StatusCode::FORBIDDEN,
                "Изменения в режиме просмотра запрещены",
            ));
        }
        self.write_serial
            .as_ref()
            .map(|lock| {
                lock.try_lock().map_err(|_| {
                    ApiError(
                        StatusCode::CONFLICT,
                        "Контроллер занят; повторите изменение",
                    )
                })
            })
            .transpose()
    }
    // Metadata-only device label/placement edits wait up to 8 s for controller polling.
    // Controller::metadata preserves command reservation/freeze priority.
    fn label_write_guard(
        &self,
    ) -> std::result::Result<Option<std::sync::MutexGuard<'_, ()>>, ApiError> {
        if !self.writes_allowed() {
            return Err(ApiError(
                StatusCode::FORBIDDEN,
                "Изменения в режиме просмотра запрещены",
            ));
        }
        self.write_serial
            .as_ref()
            .map(|lock| {
                lock.metadata(std::time::Duration::from_secs(8))
                    .ok_or(ApiError(
                        StatusCode::CONFLICT,
                        "Контроллер занят; повторите изменение",
                    ))
            })
            .transpose()
    }
    // Only camera registry save/archive use this path, not physical commands
    // or upstream Frigate apply/restart. Keep the original exclusive lock.
    fn camera_write_guard(
        &self,
    ) -> std::result::Result<Option<std::sync::MutexGuard<'_, ()>>, ApiError> {
        if !self.writes_allowed() {
            return Err(ApiError(
                StatusCode::FORBIDDEN,
                "Изменения в режиме просмотра запрещены",
            ));
        }
        self.write_serial
            .as_ref()
            .map(|lock| {
                lock.metadata(std::time::Duration::from_secs(8))
                    .ok_or(ApiError(
                        StatusCode::CONFLICT,
                        "Контроллер занят; камера не сохранена. Повторите изменение",
                    ))
            })
            .transpose()
    }
}
async fn work<F>(app: Shared, job: F) -> ApiResult
where
    F: FnOnce(&App, &mut Storage) -> ApiResult + Send + 'static,
{
    let permit = app
        .workers
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError(StatusCode::TOO_MANY_REQUESTS, "Подождите"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut db = Storage::open(&app.db).map_err(internal)?;
        job(&app, &mut db)
    })
    .await
    .map_err(internal)?
}
async fn health() -> Json<Value> {
    Json(
        json!({"status":"ok","api_version":1,"server_version":env!("CARGO_PKG_VERSION"),"migration_preview":true}),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    username: String,
    password: String,
}
async fn login(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Login>,
) -> ApiResult {
    post_header(&headers)?;
    if !(1..=40).contains(&body.username.chars().count())
        || !(1..=256).contains(&body.password.chars().count())
    {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Некорректные поля запроса",
        ));
    }
    work(app, move |app, db| {
        match app
            .sessions
            .login(db.connection(), &body.username, &body.password)
            .map_err(internal)?
        {
            LoginResult::Accepted(reply) => {
                Ok(Json(serde_json::to_value(reply).map_err(internal)?))
            }
            LoginResult::Invalid => Err(ApiError(
                StatusCode::UNAUTHORIZED,
                "Неверный логин или пароль",
            )),
            LoginResult::Limited => {
                Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "Подождите минуту"))
            }
        }
    })
    .await
}
async fn session(State(app): State<Shared>, headers: HeaderMap) -> ApiResult {
    let token = token(&headers)?;
    work(app, move |app, db| {
        let user = app.sessions.principal(db.connection(), &token).map_err(internal)?.ok_or_else(unauthorized)?;
        Ok(Json(json!({"user":user,"timezone":db.timezone().map_err(internal)?,"control_enabled":app.pilot.as_ref().is_some_and(|p|p.mobile_enabled()) && matches!(user.role.as_str(),"admin"|"operator")})))
    }).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}
async fn logout(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(_body): Json<Empty>,
) -> ApiResult {
    post_header(&headers)?;
    let token = token(&headers)?;
    work(app, move |app, db| {
        app.sessions
            .principal(db.connection(), &token)
            .map_err(internal)?
            .ok_or_else(unauthorized)?;
        app.sessions.revoke(&token).map_err(internal)?;
        Ok(Json(json!({"ok":true})))
    })
    .await
}
async fn favorites(State(app): State<Shared>, headers: HeaderMap) -> ApiResult {
    let token = token(&headers)?;
    work(app, move |app, db| {
        let tx = db.connection().unchecked_transaction().map_err(internal)?;
        let user = app
            .sessions
            .principal(&tx, &token)
            .map_err(internal)?
            .ok_or_else(unauthorized)?;
        let policy = crate::access::Policy::load(&tx, &user.username).map_err(internal)?;
        let result = mobile::favorites_list(&tx, &user, &policy).map_err(internal)?;
        tx.commit().map_err(internal)?;
        Ok(Json(result))
    })
    .await
}
#[derive(Deserialize)]
struct HistoryQuery {
    did: String,
    metric: Option<String>,
    period: Option<String>,
}
async fn read_history(
    app: Shared,
    headers: HeaderMap,
    q: HistoryQuery,
    domain: Domain,
) -> ApiResult {
    let token = token(&headers)?;
    work(app, move |app, db| {
        let tx = db.connection().unchecked_transaction().map_err(internal)?;
        let user = app
            .sessions
            .principal(&tx, &token)
            .map_err(internal)?
            .ok_or_else(unauthorized)?;
        let metric = q.metric.as_deref().unwrap_or(match domain {
            Domain::Energy => "usage",
            Domain::Climate => "temperature",
        });
        let result = mobile::history_in(
            app,
            &tx,
            &user.username,
            domain,
            &q.did,
            metric,
            q.period.as_deref().unwrap_or("day"),
        )
        .map_err(internal)?;
        tx.commit().map_err(internal)?;
        match result {
            Outcome::Found(v) => Ok(Json(v)),
            Outcome::Denied => Err(ApiError(StatusCode::FORBIDDEN, "Нет доступа к устройству")),
            Outcome::Invalid(s) => Err(ApiError(StatusCode::BAD_REQUEST, s)),
        }
    })
    .await
}
async fn energy_history(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<HistoryQuery>,
) -> ApiResult {
    read_history(app, headers, q, Domain::Energy).await
}
async fn climate_history(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<HistoryQuery>,
) -> ApiResult {
    read_history(app, headers, q, Domain::Climate).await
}
// Bind authentication and ACL projection to one SQLite snapshot. Recheck the
// session after releasing that snapshot so a revoked/replaced account cannot
// receive data gathered while its previous identity was still visible.
fn inventory_snapshot(
    app: &App,
    db: &Storage,
    token: &str,
    read: impl FnOnce(&rusqlite::Connection, &crate::auth::PublicAccount) -> ApiResult,
) -> ApiResult {
    let tx = db.connection().unchecked_transaction().map_err(internal)?;
    let user = app.sessions.principal(&tx, token).map_err(internal)?.ok_or_else(unauthorized)?;
    let result = read(&tx, &user)?;
    tx.commit().map_err(internal)?;
    if !app.sessions.principal(db.connection(), token).map_err(internal)?.is_some_and(|current| current == user) {
        return Err(unauthorized());
    }
    Ok(result)
}
async fn local_inventory(State(app): State<Shared>, headers: HeaderMap) -> ApiResult {
    let token = token(&headers)?;
    work(app, move |app, db| {
        inventory_snapshot(app, db, &token, |tx, user| {
            Ok(Json(json!({"devices":Storage::local_inventory_in(tx, &user.username).map_err(internal)?,"timezone":db.timezone().map_err(internal)?,"cloud_available":false,"migration_preview":true})))
        })
    }).await
}
async fn cloud_inventory(State(app): State<Shared>, headers: HeaderMap) -> ApiResult {
    let token = token(&headers)?;
    work(app, move |app, db| {
        inventory_snapshot(app, db, &token, |tx, user| {
            let Some((key, path)) = &app.cloud else {
                return Err(ApiError(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Cloud cache not configured",
                ));
            };
            let vault = crate::vault::Vault::open(key).map_err(internal)?;
            Ok(Json(
                crate::cloud_cache::inventory_in(tx, &vault, path, &user.username).map_err(internal)?,
            ))
        })
    })
    .await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RelayCommand {
    source: String,
    expected: bool,
    value: bool,
}
async fn relay_switch(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<RelayCommand>,
) -> ApiResult {
    post_header(&headers)?;
    let token = token(&headers)?;
    if body.source.len() > 300 || body.expected == body.value {
        return Err(ApiError(StatusCode::BAD_REQUEST, "Invalid command"));
    }
    work(app, move |app, db| {
        let user = app
            .sessions
            .principal(db.connection(), &token)
            .map_err(internal)?
            .ok_or_else(unauthorized)?;
        let Some(pilot) = app.pilot.as_ref().filter(|p| p.mobile_enabled()) else {
            return Err(ApiError(
                StatusCode::FORBIDDEN,
                "Native control is disabled",
            ));
        };
        if !crate::access::Policy::load(db.connection(), &user.username)
            .map_err(internal)?
            .control_granted(&body.source)
        {
            return Err(ApiError(StatusCode::FORBIDDEN, "Control denied"));
        }
        if app.live_since.is_some()
            && !web::fresh(
                app,
                db.connection(),
                &json!({"source_key":body.source}),
                body.source.starts_with("zigbee:"),
            )?
        {
            return Err(ApiError(StatusCode::CONFLICT, "Нет свежего состояния"));
        }
        let cmd = crate::control::Command {
            source: body.source,
            expected: body.expected,
            value: body.value,
        };
        let still_valid = || {
            Ok(app
                .sessions
                .principal(db.connection(), &token)?
                .is_some_and(|p| p == user))
        };
        use crate::control::Failure;
        match pilot
            .switch(db, &app.db, &user.username, &cmd, None, still_valid)
            .map_err(internal)?
        {
            Ok(value) => Ok(Json(json!({"ok":true,"id":cmd.source,"relay":value}))),
            Err(Failure::Invalid) => Err(ApiError(StatusCode::BAD_REQUEST, "Invalid command")),
            Err(Failure::Denied) => Err(ApiError(StatusCode::FORBIDDEN, "Control denied")),
            Err(Failure::Changed) => Err(ApiError(
                StatusCode::CONFLICT,
                "Состояние реле изменилось. Обновите показания",
            )),
            Err(Failure::Blocked) => Err(ApiError(
                StatusCode::CONFLICT,
                "Включение заблокировано защитой устройства",
            )),
            Err(Failure::Unconfirmed) => Err(ApiError(
                StatusCode::BAD_GATEWAY,
                "Command not confirmed; check physical state",
            )),
            Err(Failure::Busy) => Err(ApiError(
                StatusCode::CONFLICT,
                "Контроллер не освободился. Команда не отправлена",
            )),
        }
    })
    .await
}
async fn security(req: axum::extract::Request, next: middleware::Next) -> Response {
    let api = req.uri().path().starts_with("/api/");
    let mut response = next.run(req).await;
    if api
        && (response.status().is_client_error() || response.status().is_server_error())
        && !response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("application/json"))
    {
        let status = response.status();
        let detail =
            if status == StatusCode::UNPROCESSABLE_ENTITY || status == StatusCode::BAD_REQUEST {
                "Некорректные поля запроса"
            } else {
                "Ошибка запроса"
            };
        let (mut parts, _) = response.into_parts();
        parts.headers.remove(header::CONTENT_LENGTH);
        parts.headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        response = Response::from_parts(
            parts,
            axum::body::Body::from(json!({"detail":detail}).to_string()),
        );
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if !response
        .headers()
        .contains_key(header::CONTENT_SECURITY_POLICY)
    {
        response.headers_mut().insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
        );
    }
    response
        .headers_mut()
        .insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response.headers_mut().insert(
        "permissions-policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    response
}
pub async fn serve_preview(db: PathBuf, port: u16, cert: PathBuf, key: PathBuf) -> Result<()> {
    serve(
        db, port, cert, key, None, None, None, None, None, None, None, false,
    )
    .await
}
pub async fn serve_control_preview(
    db: PathBuf,
    port: u16,
    cert: PathBuf,
    key: PathBuf,
    vault: PathBuf,
) -> Result<()> {
    let pilot = crate::control_pilot::Pilot::open(&db, vault)?;
    serve(
        db,
        port,
        cert,
        key,
        Some(pilot),
        None,
        None,
        None,
        None,
        None,
        None,
        false,
    )
    .await
}
/// One isolated native process owns the database and runs TLS plus the read-only
/// LAN poller. Explicit shared-lock control pilot; no OAuth refresh.
pub async fn serve_combined(
    db: PathBuf,
    port: u16,
    cert: PathBuf,
    key: PathBuf,
    vault: PathBuf,
    seconds: u64,
) -> Result<()> {
    serve_combined_inner(db, port, cert, key, vault, seconds, false).await
}
pub async fn serve_production(
    db: PathBuf,
    port: u16,
    cert: PathBuf,
    key: PathBuf,
    vault: PathBuf,
) -> Result<()> {
    if std::env::var("TUYA_RUST_PRODUCTION").as_deref() != Ok("1") {
        anyhow::bail!("explicit production activation required")
    }
    if db.file_name().and_then(|s| s.to_str()) != Some("tuyaserver.sqlite3")
        || db
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            != Some("data")
        || db.parent().map(|p| p.join("master.key")).as_ref() != Some(&vault)
    {
        anyhow::bail!("production data paths invalid")
    }
    serve_combined_inner(db, port, cert, key, vault, 0, true).await
}
// Validate mode/opt-ins before acquiring resources or contacting devices.
fn validate_combined_mode(db: &std::path::Path, seconds: u64, production: bool) -> Result<bool> {
    if std::env::var("TUYA_RUST_COMBINED").as_deref() != Ok("1")
        || (!production && db.file_name().and_then(|s| s.to_str()) != Some("rust-pilot.sqlite"))
        || seconds > 86400
    {
        anyhow::bail!("explicit isolated combined pilot required")
    }
    if seconds > 3600 {
        if std::env::var("TUYA_RUST_SOAK").as_deref() != Ok("1") {
            anyhow::bail!("extended duration requires explicit soak opt-in")
        }
        for flag in [
            "TUYA_RUST_CONTROL_PILOT",
            "TUYA_RUST_COMBINED_CONTROL",
            "TUYA_RUST_ALERTS",
            "TUYA_RUST_COMBINED_YANDEX",
            "TUYA_RUST_MANUAL_READ",
            "TUYA_RUST_PASSIVE_DISCOVERY",
            "TUYA_RUST_STATION_DIAGNOSTICS",
            "TUYA_RUST_SCENE_CAPTURE",
            "TUYA_RUST_ZIGBEE_REPORTS",
        ] {
            if std::env::var(flag).as_deref() == Ok("1") {
                anyhow::bail!("extended soak requires read-only local polling")
            }
        }
    }
    if std::env::var("TUYA_EXPERIMENTAL_ZIGBEE_LISTENER_GATEWAY").is_ok_and(|s| !s.is_empty())
        && (production
            || seconds == 0
            || seconds > 3600
            || [
                "TUYA_RUST_CONTROL_PILOT",
                "TUYA_RUST_COMBINED_CONTROL",
                "TUYA_RUST_COMBINED_WRITE",
                "TUYA_RUST_ALERTS",
                "TUYA_RUST_ZIGBEE_REPORTS",
                "TUYA_RUST_MANUAL_READ",
                "TUYA_RUST_SCENE_CAPTURE",
            ]
            .iter()
            .any(|f| std::env::var(f).as_deref() == Ok("1")))
    {
        anyhow::bail!("experimental Zigbee listener requires finite read-only isolated pilot")
    }
    let writes = std::env::var("TUYA_RUST_COMBINED_WRITE").as_deref() == Ok("1");
    let requested_writes = ["TUYA_PREVIEW_ADMIN_WRITE", "TUYA_PREVIEW_FAVORITES_WRITE"]
        .iter()
        .any(|flag| std::env::var(flag).as_deref() == Ok("1"));
    if (requested_writes && !writes)
        || writes && seconds > 3600
        || !production && std::env::var("TUYA_RUST_YANDEX_REFRESH").as_deref() == Ok("1")
    {
        anyhow::bail!("combined writes require explicit opt-in and are excluded from extended soak; OAuth refresh disabled")
    }
    Ok(writes)
}
async fn serve_combined_inner(
    db: PathBuf,
    port: u16,
    cert: PathBuf,
    key: PathBuf,
    vault: PathBuf,
    seconds: u64,
    production: bool,
) -> Result<()> {
    use std::sync::atomic::{AtomicBool, Ordering};
    let writes = validate_combined_mode(&db, seconds, production)?;
    let parent = db
        .parent()
        .ok_or_else(|| anyhow::anyhow!("missing pilot directory"))?;
    if production {
        if std::env::var_os("TUYA_PREVIEW_WEB_UI").is_none() {
            anyhow::bail!("production UI required")
        }
        let _ = web::allowed_hosts(port, true)?;
        let _: Ipv4Addr = std::env::var("TUYA_RUST_BIND_IPV4")?.parse()?;
    }
    let _lock = crate::permanent::lock_private(parent)?;
    let _ = crate::cache::Cache::open(&db)?;
    Storage::open(&db)?.check()?;
    let _ = crate::vault::Vault::open(&vault)?;
    let networks = std::env::var("TUYA_NETWORKS")?
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            crate::control::Network::parse(s.trim())
                .ok_or_else(|| anyhow::anyhow!("invalid network"))
        })
        .collect::<Result<Vec<_>>>()?;
    // An unconfigured production server may serve the UI with zero allowed LAN targets.
    // Combined preview and physical control still require an explicit allowlist.
    if networks.is_empty()
        && (!production || std::env::var("TUYA_RUST_CONTROL_PILOT").as_deref() == Ok("1"))
    {
        anyhow::bail!("empty network allowlist")
    }
    // Fail before contacting hardware if the TLS material or web asset is invalid.
    let _ = axum_server::tls_rustls::RustlsConfig::from_pem_file(&cert, &key).await?;
    if let Some(path) = std::env::var_os("TUYA_PREVIEW_WEB_UI") {
        let _ = web::Web::open(std::path::Path::new(&path), port)?;
    }
    let serial = Arc::new(crate::controller_lock::Controller::default());
    let pilot = if std::env::var("TUYA_RUST_CONTROL_PILOT").as_deref() == Ok("1") {
        if std::env::var("TUYA_RUST_COMBINED_CONTROL").as_deref() != Ok("1") {
            anyhow::bail!("combined physical control requires second explicit opt-in")
        }
        Some(crate::control_pilot::Pilot::open_owned(
            &db,
            vault.clone(),
            serial.clone(),
            production,
        )?)
    } else {
        None
    };
    let dir = parent.to_path_buf();
    let cloud_enabled = std::env::var("TUYA_RUST_COMBINED_YANDEX").as_deref() == Ok("1")
        || production && crate::yandex::live_enabled(&dir);
    if cloud_enabled {
        // Only an explicitly copied private token and cache may be used here.
        if std::env::var_os("TUYA_PREVIEW_VAULT")
            .map(PathBuf::from)
            .as_ref()
            != Some(&vault)
            || std::env::var_os("TUYA_PREVIEW_YANDEX_CACHE")
                .map(PathBuf::from)
                .as_ref()
                != Some(&dir.join("yandex_inventory.enc"))
        {
            anyhow::bail!("combined cloud cache paths must name private pilot copies")
        }
        if !production {
            let _ = crate::vault::Vault::open(&vault)?
                .read_json_bytes(&dir.join("yandex_oauth.enc"))?;
        }
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (cloud, cloud_sync) = if cloud_enabled {
        let flag = stop.clone();
        let copy = db.clone();
        let key = vault.clone();
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let state = Arc::new(std::sync::Mutex::new(
            json!({"result":"waiting","interval":120,"error":null}),
        ));
        let progress = state.clone();
        (
            Some(tokio::task::spawn_blocking(move || {
                crate::yandex::combined_readonly(
                    &copy, &key, &dir, &flag, receiver, &progress, production,
                )
            })),
            Some((sender, state)),
        )
    } else {
        (None, None)
    };
    let diagnostics = if std::env::var("TUYA_RUST_MANUAL_READ").as_deref() == Ok("1") {
        Some(web::diagnostics::Diagnostics {
            key: vault.clone(),
            networks: networks.clone(),
            serial: serial.clone(),
        })
    } else {
        None
    };
    let metrics = Arc::new(std::sync::Mutex::new(json!({"status":"starting"})));
    let report = metrics.clone();
    let flag = stop.clone();
    let copy = db.clone();
    let write_serial = if writes { Some(serial.clone()) } else { None };
    let scheduler = if production
        && writes
        && std::env::var("TUYA_PREVIEW_ADMIN_WRITE").as_deref() == Ok("1")
        && pilot.is_some()
        && !crate::scheduled::allowed().is_empty()
    {
        let p = crate::control_pilot::Pilot::open_owned(
            &db,
            vault.clone(),
            serial.clone(),
            production,
        )?;
        let copy = db.clone();
        let lock = serial.clone();
        let stop = stop.clone();
        let start = jiff::Timestamp::now().as_second().saturating_add(1);
        Some(tokio::task::spawn_blocking(move || {
            if crate::scheduled::run(&copy, &p, &lock, &stop, start).is_err() {
                eprintln!("Schedule worker stopped: local execution unavailable")
            }
        }))
    } else {
        None
    };
    let esp = if production {
        let copy = db.clone();
        let key = vault.clone();
        let nets = networks.clone();
        let stop = stop.clone();
        Some(tokio::task::spawn_blocking(move || {
            if crate::esphome_store::run(&copy, &key, &nets, &stop).is_err() {
                eprintln!("ESPHome monitor stopped")
            }
        }))
    } else {
        None
    };
    let edge_monitor = if production {
        let copy = db.clone();
        let stop = stop.clone();
        Some(tokio::task::spawn_blocking(move || {
            if web::edge::monitor::run(&copy, &stop).is_err() {
                eprintln!("Edge connection monitor stopped")
            }
        }))
    } else { None };
    let mut worker = tokio::task::spawn_blocking(move || {
        crate::permanent::run_owned(
            &copy,
            &vault,
            &networks,
            seconds,
            &flag,
            &serial,
            Some(&report),
        )
    });
    let handle = axum_server::Handle::new();
    let live_since = jiff::Timestamp::now().as_second().saturating_add(1);
    let server = serve(
        db,
        port,
        cert,
        key,
        pilot,
        Some(live_since),
        Some(handle.clone()),
        diagnostics,
        Some(metrics),
        cloud_sync,
        write_serial,
        production,
    );
    tokio::pin!(server);
    let result = tokio::select! {
        r=&mut worker=>{
            stop.store(true,Ordering::Release);
            handle.graceful_shutdown(Some(std::time::Duration::from_secs(45)));
            let http=server.await;
            http.and_then(|_|r.map_err(anyhow::Error::from).and_then(|x|x).map(|v|println!("{v}")))
        }
        r=&mut server=>{
            stop.store(true,Ordering::Release);
            let poll=worker.await;
            r.and_then(|_|poll.map_err(anyhow::Error::from).and_then(|x|x).map(|v|println!("{v}")))
        }
    };
    if let Some(s) = edge_monitor { s.await?; }
    if let Some(s) = esp {
        s.await?;
    }
    if let Some(s) = scheduler {
        s.await?;
    }
    if let Some(c) = cloud {
        c.await??;
    }
    result
}
async fn serve(
    db: PathBuf,
    port: u16,
    cert: PathBuf,
    key: PathBuf,
    pilot: Option<crate::control_pilot::Pilot>,
    live_since: Option<i64>,
    handle: Option<axum_server::Handle<SocketAddr>>,
    diagnostics: Option<web::diagnostics::Diagnostics>,
    poll_metrics: Option<Arc<std::sync::Mutex<Value>>>,
    cloud_sync: Option<(
        std::sync::mpsc::SyncSender<crate::yandex::SyncReply>,
        Arc<std::sync::Mutex<Value>>,
    )>,
    write_serial: Option<Arc<crate::controller_lock::Controller>>,
    production: bool,
) -> Result<()> {
    // Validate schema and integrity before accepting requests. Only a separate SQLite backup is supported.
    Storage::open(&db)?.check()?;
    let tls = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key).await?;
    let cloud = match (
        std::env::var_os("TUYA_PREVIEW_VAULT"),
        std::env::var_os("TUYA_PREVIEW_YANDEX_CACHE"),
    ) {
        (Some(k), Some(p)) => Some((PathBuf::from(k), PathBuf::from(p))),
        (None, None) => None,
        _ => anyhow::bail!("both cloud cache paths required"),
    };
    let web = match std::env::var_os("TUYA_PREVIEW_WEB_UI") {
        Some(path) if pilot.is_none() || live_since.is_some() => {
            Some(web::Web::open(std::path::Path::new(&path), port)?)
        }
        Some(_) => anyhow::bail!("browser preview cannot run with control pilot"),
        None => None,
    };
    let preference_lock = if live_since.is_some() {
        None
    } else {
        mobile::preference_lock(&db, pilot.is_some())?
    };
    let admin_write = std::env::var("TUYA_PREVIEW_ADMIN_WRITE").as_deref() == Ok("1");
    let app = Arc::new(App {
        production,
        write_serial,
        cloud_sync,
        station_lock: std::sync::Mutex::new(()),
        poll_metrics,
        diagnostics,
        live_since,
        smartlife: std::sync::Mutex::new(crate::smartlife::SmartLife::default()),
        discovery_hints: Default::default(),
        admin_write,
        preference_lock,
        web,
        db,
        sessions: Sessions::default(),
        workers: Arc::new(Semaphore::new(2)),
        cloud,
        pilot,
    });
    let router = Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/auth/session", get(session))
        .route("/api/v1/auth/logout", post(logout))
        .route("/api/v1/favorites", get(favorites))
        .route("/api/v1/energy/history", get(energy_history))
        .route("/api/v1/climate/history", get(climate_history))
        .route("/api/v1/preview/local-inventory", get(local_inventory))
        .route("/api/v1/preview/cloud-inventory", get(cloud_inventory))
        .route("/api/v1/devices/switch", post(relay_switch))
        .merge(web::routes())
        .merge(mobile::routes())
        .layer(DefaultBodyLimit::max(4096))
        .layer(middleware::from_fn_with_state(app.clone(), web::guard))
        .layer(middleware::from_fn(security))
        .with_state(app);
    let addr = SocketAddr::from((
        if production {
            std::env::var("TUYA_RUST_BIND_IPV4")?.parse::<Ipv4Addr>()?
        } else {
            Ipv4Addr::LOCALHOST
        },
        port,
    ));
    println!("Rust migration TLS preview on loopback port {port}");
    if production {
        let acceptor = axum_server::tls_rustls::RustlsAcceptor::new(tls).acceptor(
            http_upgrade::HttpsOnly::new(web::allowed_hosts(port, true)?),
        );
        axum_server::bind(addr)
            .acceptor(acceptor)
            .handle(handle.unwrap_or_default())
            .serve(router.into_make_service_with_connect_info::<SocketAddr>())
            .await?;
    } else {
        axum_server::bind_rustls(addr, tls)
            .handle(handle.unwrap_or_default())
            .serve(router.into_make_service_with_connect_info::<SocketAddr>())
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Deliberately unusable path. Tests use in-memory SQLite or stop before work().
    pub(super) fn read_only_app() -> App {
        App {
            production: false,
            write_serial: None,
            cloud_sync: None,
            station_lock: Default::default(),
            poll_metrics: None,
            diagnostics: None,
            live_since: None,
            smartlife: Default::default(),
            discovery_hints: Default::default(),
            admin_write: false,
            preference_lock: None,
            web: None,
            db: PathBuf::new(),
            sessions: Sessions::default(),
            workers: Arc::new(Semaphore::new(1)),
            cloud: None,
            pilot: None,
        }
    }

    #[test]
    fn bearer_requires_one_well_formed_authorization_header() -> Result<()> {
        let value = "a".repeat(crate::auth::SESSION_TOKEN_LEN);
        let mut headers = HeaderMap::new();
        assert!(matches!(
            token(&headers),
            Err(ApiError(StatusCode::UNAUTHORIZED, _))
        ));
        for invalid in [
            format!("Basic {value}"),
            format!("Bearer  {value}"),
            format!("Bearer {value}a"),
            format!("Bearer !{}", &value[1..]),
        ] {
            headers.insert(header::AUTHORIZATION, HeaderValue::from_str(&invalid)?);
            assert!(matches!(
                token(&headers),
                Err(ApiError(StatusCode::UNAUTHORIZED, _))
            ));
        }
        let valid = HeaderValue::from_str(&format!("bEaReR {value}"))?;
        headers.insert(header::AUTHORIZATION, valid.clone());
        assert_eq!(token(&headers).ok(), Some(value));
        headers.append(header::AUTHORIZATION, valid);
        assert!(matches!(
            token(&headers),
            Err(ApiError(StatusCode::UNAUTHORIZED, _))
        ));
        Ok(())
    }

    #[test]
    fn inventory_snapshot_rejects_recreated_account_and_never_projects_new_role() -> Result<()> {
        use std::fs;
        use std::os::unix::fs::DirBuilderExt;
        struct Fixture(PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
        }
        let temp = std::env::temp_dir().join(format!(
            "tuya-inventory-session-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos()
        ));
        fs::DirBuilder::new().mode(0o700).create(&temp)?;
        let dir = Fixture(temp);
        let path = dir.0.join("fixture.sqlite");
        let writer = rusqlite::Connection::open(&path)?;
        writer.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA user_version=22;
             CREATE TABLE users(username TEXT PRIMARY KEY,role TEXT,enabled INTEGER,password TEXT,revision INTEGER);
             CREATE TABLE family_access(username TEXT,source TEXT,level TEXT);
             CREATE TABLE yandex_visible(cloud_id TEXT);
             CREATE TABLE devices(id TEXT PRIMARY KEY,name TEXT,connection TEXT,checked_at TEXT,category TEXT);
             CREATE TABLE device_labels(source TEXT PRIMARY KEY,alias TEXT,location TEXT);
             CREATE TABLE zigbee_nodes(gateway_id TEXT,cid TEXT,name TEXT,online INTEGER,read_at TEXT);
             INSERT INTO devices VALUES('private','Private','online',NULL,'other');
             INSERT INTO devices VALUES('allowed','Allowed','online',NULL,'other');
             INSERT INTO family_access VALUES('member','wifi:allowed','view');"
        )?;
        writer.execute("INSERT INTO users VALUES('member','viewer',1,?1,1)", [crate::auth::hash_password("old-password")?])?;
        let app = read_only_app();
        let db = Storage::open(&path)?;
        let LoginResult::Accepted(old) = app.sessions.login(db.connection(), "member", "old-password")? else {
            anyhow::bail!("fixture login rejected");
        };
        let replacement = crate::auth::hash_password("new-password")?;
        let result = inventory_snapshot(&app, &db, &old.access_token, |tx, user| {
            // A committed replacement on another SQLite connection between
            // session validation and policy projection used to expose its ACL.
            writer.execute("DELETE FROM users WHERE username='member'", []).map_err(internal)?;
            writer.execute("INSERT INTO users VALUES('member','admin',1,?1,1)", [&replacement]).map_err(internal)?;
            let inventory = Storage::local_inventory_in(tx, &user.username).map_err(internal)?;
            assert_eq!(inventory.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), vec!["wifi:allowed"]);
            Ok(Json(json!({"devices": inventory})))
        });
        assert!(matches!(result, Err(ApiError(StatusCode::UNAUTHORIZED, _))));
        let denied_again = inventory_snapshot(&app, &db, &old.access_token, |_, _| {
            panic!("revoked session reached inventory")
        });
        assert!(matches!(denied_again, Err(ApiError(StatusCode::UNAUTHORIZED, _))));
        let LoginResult::Accepted(new) = app.sessions.login(db.connection(), "member", "new-password")? else {
            anyhow::bail!("replacement login rejected");
        };
        let result = inventory_snapshot(&app, &db, &new.access_token, |tx, user| {
            let inventory = Storage::local_inventory_in(tx, &user.username).map_err(internal)?;
            Ok(Json(json!({"devices": inventory})))
        });
        assert!(matches!(result, Ok(Json(ref value)) if value["devices"].as_array().is_some_and(|d|d.len()==2)));
        Ok(())
    }

    #[tokio::test]
    async fn errors_keep_auth_challenge_and_hide_internal_details() -> Result<()> {
        let auth = unauthorized().into_response();
        assert_eq!(auth.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(auth.headers()[header::WWW_AUTHENTICATE], "Bearer");
        let response = internal("sensitive database details").into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!response.headers().contains_key(header::WWW_AUTHENTICATE));
        let body = axum::body::to_bytes(response.into_body(), 1024).await?;
        assert_eq!(
            serde_json::from_slice::<Value>(&body)?,
            json!({"detail":"Internal server error"})
        );
        Ok(())
    }

    #[tokio::test]
    async fn saturated_workers_reject_before_database_access() -> Result<()> {
        let app = Arc::new(read_only_app());
        let _permit = app.workers.acquire().await?;
        let result = work(app.clone(), |_, _| panic!("busy worker executed job")).await;
        assert!(matches!(
            result,
            Err(ApiError(StatusCode::TOO_MANY_REQUESTS, _))
        ));
        Ok(())
    }

    #[test]
    fn all_write_guards_reject_read_only_mode() {
        let app = read_only_app();
        for guard in [
            app.write_guard(),
            app.label_write_guard(),
            app.camera_write_guard(),
        ] {
            assert!(matches!(guard, Err(ApiError(StatusCode::FORBIDDEN, _))));
        }
    }
}
