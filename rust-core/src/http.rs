//! Native mobile API subset, exclusively on TLS loopback. Not production-ready.
use crate::{auth::{LoginResult, Sessions}, storage::Storage, history::{self, Domain, Outcome}};
use anyhow::Result;
use axum::{extract::{DefaultBodyLimit, State, Query}, http::{HeaderMap, HeaderValue, StatusCode, header}, middleware, response::{IntoResponse, Response}, routing::{get, post}, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{net::{Ipv4Addr, SocketAddr}, path::PathBuf, sync::Arc};
use tokio::sync::Semaphore;

struct App { db: PathBuf, sessions: Sessions, workers: Arc<Semaphore> }
type Shared = Arc<App>;
type ApiResult = std::result::Result<Json<Value>, ApiError>;
struct ApiError(StatusCode, &'static str);
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (self.0, Json(json!({"detail":self.1}))).into_response();
        if self.0 == StatusCode::UNAUTHORIZED {
            response.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        response
    }
}
fn internal(_: impl std::fmt::Display) -> ApiError { ApiError(StatusCode::INTERNAL_SERVER_ERROR,"Internal server error") }
fn unauthorized() -> ApiError { ApiError(StatusCode::UNAUTHORIZED,"Требуется мобильная авторизация") }
fn post_header(h: &HeaderMap) -> std::result::Result<(), ApiError> {
    if h.get("x-tuya-request").is_some_and(|v| v == "1") { Ok(()) }
    else { Err(ApiError(StatusCode::FORBIDDEN,"Требуется X-Tuya-Request")) }
}
fn token(h: &HeaderMap) -> std::result::Result<String, ApiError> {
    let value = h.get(header::AUTHORIZATION).and_then(|h| h.to_str().ok()).ok_or_else(unauthorized)?;
    let (scheme, token) = value.split_once(' ').ok_or_else(unauthorized)?;
    if !scheme.eq_ignore_ascii_case("Bearer") || token.len() != 43 ||
        !token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') { return Err(unauthorized()); }
    Ok(token.to_owned())
}
async fn work<F>(app: Shared, job: F) -> ApiResult where
    F: FnOnce(&App, &mut Storage) -> ApiResult + Send + 'static {
    let permit = app.workers.clone().try_acquire_owned().map_err(|_| ApiError(StatusCode::TOO_MANY_REQUESTS,"Подождите"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut db = Storage::open(&app.db).map_err(internal)?;
        job(&app, &mut db)
    }).await.map_err(internal)?
}
async fn health() -> Json<Value> {
    Json(json!({"status":"ok","api_version":1,"server_version":env!("CARGO_PKG_VERSION"),"migration_preview":true}))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login { username: String, password: String }
async fn login(State(app): State<Shared>, headers: HeaderMap, Json(body): Json<Login>) -> ApiResult {
    post_header(&headers)?;
    if !(1..=40).contains(&body.username.chars().count()) || !(1..=256).contains(&body.password.chars().count()) {
        return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY,"Некорректные поля запроса"));
    }
    work(app, move |app, db| match app.sessions.login(db.connection(), &body.username, &body.password).map_err(internal)? {
        LoginResult::Accepted(reply) => Ok(Json(serde_json::to_value(reply).map_err(internal)?)),
        LoginResult::Invalid => Err(ApiError(StatusCode::UNAUTHORIZED,"Неверный логин или пароль")),
        LoginResult::Limited => Err(ApiError(StatusCode::TOO_MANY_REQUESTS,"Подождите минуту")),
    }).await
}
async fn session(State(app): State<Shared>, headers: HeaderMap) -> ApiResult {
    let token = token(&headers)?;
    work(app, move |app, db| {
        let user = app.sessions.principal(db.connection(), &token).map_err(internal)?.ok_or_else(unauthorized)?;
        Ok(Json(json!({"user":user,"timezone":db.timezone().map_err(internal)?,"control_enabled":false})))
    }).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}
async fn logout(State(app): State<Shared>, headers: HeaderMap, Json(_body): Json<Empty>) -> ApiResult {
    post_header(&headers)?;
    let token = token(&headers)?;
    work(app, move |app, db| {
        app.sessions.principal(db.connection(), &token).map_err(internal)?.ok_or_else(unauthorized)?;
        app.sessions.revoke(&token).map_err(internal)?;
        Ok(Json(json!({"ok":true})))
    }).await
}
async fn favorites(State(app): State<Shared>, headers: HeaderMap) -> ApiResult {
    let token = token(&headers)?;
    work(app, move |app, db| {
        let user = app.sessions.principal(db.connection(), &token).map_err(internal)?.ok_or_else(unauthorized)?;
        Ok(Json(serde_json::to_value(db.favorites(&user.username).map_err(internal)?).map_err(internal)?))
    }).await
}
#[derive(Deserialize)]
struct HistoryQuery { did:String, metric:Option<String>, period:Option<String> }
async fn read_history(app: Shared, headers: HeaderMap, q: HistoryQuery, domain: Domain) -> ApiResult {
    let token = token(&headers)?;
    work(app, move |app,db| {
        let user = app.sessions.principal(db.connection(), &token).map_err(internal)?.ok_or_else(unauthorized)?;
        let metric=q.metric.as_deref().unwrap_or(match domain{Domain::Energy=>"usage",Domain::Climate=>"temperature"});
        match history::history(db,&user.username,domain,&q.did,metric,q.period.as_deref().unwrap_or("day")).map_err(internal)? {
            Outcome::Found(v)=>Ok(Json(v)),
            Outcome::Denied=>Err(ApiError(StatusCode::FORBIDDEN,"Нет доступа к устройству")),
            Outcome::Invalid(s)=>Err(ApiError(StatusCode::BAD_REQUEST,s)),
        }
    }).await
}
async fn energy_history(State(app): State<Shared>, headers: HeaderMap, Query(q): Query<HistoryQuery>) -> ApiResult {
    read_history(app,headers,q,Domain::Energy).await
}
async fn climate_history(State(app): State<Shared>, headers: HeaderMap, Query(q): Query<HistoryQuery>) -> ApiResult {
    read_history(app,headers,q,Domain::Climate).await
}
async fn local_inventory(State(app): State<Shared>, headers: HeaderMap) -> ApiResult {
    let token=token(&headers)?;
    work(app,move |app,db|{
        let user=app.sessions.principal(db.connection(),&token).map_err(internal)?.ok_or_else(unauthorized)?;
        Ok(Json(json!({"devices":db.local_inventory(&user.username).map_err(internal)?,"timezone":db.timezone().map_err(internal)?,"cloud_available":false,"migration_preview":true})))
    }).await
}
async fn security(req: axum::extract::Request, next: middleware::Next) -> Response {
    let mut response = next.run(req).await;
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"));
    response
}
pub async fn serve_preview(db: PathBuf, port: u16, cert: PathBuf, key: PathBuf) -> Result<()> {
    // Validate schema and integrity before accepting requests. Only a separate SQLite backup is supported.
    Storage::open(&db)?.check()?;
    let tls = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key).await?;
    let app = Arc::new(App { db, sessions: Sessions::default(), workers: Arc::new(Semaphore::new(2)) });
    let router = Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/auth/session", get(session))
        .route("/api/v1/auth/logout", post(logout))
        .route("/api/v1/favorites", get(favorites))
        .route("/api/v1/energy/history", get(energy_history))
        .route("/api/v1/climate/history", get(climate_history))
        .route("/api/v1/preview/local-inventory", get(local_inventory))
        .layer(DefaultBodyLimit::max(4096))
        .layer(middleware::from_fn(security))
        .with_state(app);
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    println!("Rust migration TLS preview on loopback port {port}; no device control");
    axum_server::bind_rustls(addr, tls).serve(router.into_make_service()).await?;
    Ok(())
}
