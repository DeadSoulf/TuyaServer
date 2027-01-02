//! HTTPS-only browser preview. Cookie audience is distinct from mobile bearer tokens.
//! The existing UI is rendered from a trusted local asset; unsupported routes fail closed.
use super::*;
#[path="web_admin.rs"]pub(super) mod administration;
#[path="web_settings.rs"]pub(super) mod settings;
#[path="web_energy.rs"]mod energy_admin;
#[path="web_registry.rs"]pub(super) mod registry;
#[path="web_cameras.rs"]pub(super) mod cameras;
#[path="web_video.rs"]mod video;
#[path="web_esphome.rs"]pub(super) mod esphome;
#[path="web_station.rs"]pub(super) mod station;
#[path="web_diagnostics.rs"]pub(super) mod diagnostics;
#[path="web_cloud.rs"]pub(super) mod cloud_admin;
#[path="yandex_manage.rs"]pub(super) mod yandex_manage;
#[path="web_icons.rs"]mod icons;
#[path="web_updates.rs"]mod updates;
#[path="web_edge.rs"]pub(super) mod edge;
use crate::{access::Policy,auth::Audience};
use axum::{extract::Request,response::Html};
use base64ct::{Base64,Encoding};
use rusqlite::{Connection,OptionalExtension};
use sha2::{Digest,Sha256};
use std::path::Path;

pub(super) struct Web { html:String,csp:HeaderValue,port:u16 }
impl Web{
    pub fn open(path:&Path,port:u16)->Result<Self>{
        let html=std::fs::read_to_string(path)?;
        if html.len()>1024*1024||html.matches("<script>").count()!=1||html.matches("</script>").count()!=1||!html.contains("UI 3"){anyhow::bail!("unexpected UI asset")}
        let html=html.replace("__TUYA_VERSION__",env!("CARGO_PKG_VERSION"))
            .replace("if(s.safety&&data.relay!==false){input.disabled=true;row.lastElementChild.disabled=true}","if(data.read_only||s.read_only||(s.safety&&data.relay!==false)){input.disabled=true;row.lastElementChild.disabled=true}") 
            .replace("finally{meterPolling=false}},10000);","finally{meterPolling=false}},1000);");
        let (_,s)=html.split_once("<script>").ok_or_else(||anyhow::anyhow!("missing script"))?;
        let (script,_)=s.split_once("</script>").ok_or_else(||anyhow::anyhow!("missing script end"))?;
        let hash=Base64::encode_string(&Sha256::digest(script.as_bytes()));
        let ws_hosts=allowed_hosts(port,true).or_else(|_|allowed_hosts(port,false))?.into_iter().map(|h|format!("wss://{h}")).collect::<Vec<_>>().join(" ");
        let csp=HeaderValue::from_str(&format!("default-src 'self'; script-src 'self' 'sha256-{hash}'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; media-src 'self' blob:; connect-src 'self' {ws_hosts}; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"))?;
        // Fixed notice outside the trusted script: backup reads, not a second active controller.
        let pos=html.find("<body>").ok_or_else(||anyhow::anyhow!("missing body"))?+6;
        let mut html=html;html.insert_str(pos,"<div role=\"status\" style=\"padding:8px;text-align:center;background:#493565;color:white\">Rust: тестовый режим · копия базы · управление оборудованием отключено</div>");
        Ok(Self{html,csp,port})
    }
}
// Populated only from the TLS socket after stripping incoming values.
const DIRECT_PEER:&str="x-tuya-verified-peer";
fn home_peer(h:&HeaderMap)->Option<Ipv4Addr>{
    h.get(DIRECT_PEER)?.to_str().ok()?.parse().ok()
}
fn mark_peer(req:&mut Request,production:bool){
    req.headers_mut().remove(DIRECT_PEER);
    if !production || ["forwarded","x-forwarded-for","x-real-ip","x-tuya-ingress"].iter().any(|k|req.headers().contains_key(*k)){return}
    let Some(peer)=req.extensions().get::<axum::extract::ConnectInfo<SocketAddr>>() else{return};
    let std::net::IpAddr::V4(ip)=peer.0.ip() else{return};
    if ip.is_private() && registry::networks().is_ok_and(|nets|nets.iter().any(|n|n.contains(ip))){
        if let Ok(v)=HeaderValue::from_str(&ip.to_string()){req.headers_mut().insert(DIRECT_PEER,v);}
    }
}
#[test]
fn remember_rejects_spoofed_headers(){
    let mut req=Request::builder().header(DIRECT_PEER,"192.168.1.2").header("x-forwarded-for","192.168.1.2").body(axum::body::Body::empty()).unwrap();
    mark_peer(&mut req,true);
    assert!(home_peer(req.headers()).is_none());
}
const COOKIE:&str="tuya_session";
fn cookie(h:&HeaderMap)->Option<String>{
    let mut token=None;
    for v in h.get_all(header::COOKIE).iter(){
        for pair in v.to_str().ok()?.split(';'){
            if let Some((k,v))=pair.trim().split_once('='){
                if k==COOKIE{
                    if token.is_some()||v.len()!=crate::auth::SESSION_TOKEN_LEN||!v.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')){return None}
                    token=Some(v.to_owned());
                }
            }
        }
    }
    token
}
fn denied()->ApiError{ApiError(StatusCode::FORBIDDEN,"Недостаточно прав")}
fn unauth()->ApiError{ApiError(StatusCode::UNAUTHORIZED,"Требуется вход")}
fn configured(app:&App)->std::result::Result<&Web,ApiError>{app.web.as_ref().ok_or(ApiError(StatusCode::NOT_FOUND,"Not found"))}
fn principal(app:&App,db:&Connection,h:&HeaderMap)->std::result::Result<Option<crate::auth::PublicAccount>,ApiError>{
    configured(app)?;
    match cookie(h){Some(t)=>app.sessions.principal_from(db,&t,Audience::Web,home_peer(h)).map_err(internal),None=>Ok(None)}
}
pub(super) fn allowed_hosts(port:u16,production:bool)->Result<std::collections::BTreeSet<String>>{
    let mut hosts=std::collections::BTreeSet::from([format!("127.0.0.1:{port}"),format!("localhost:{port}")]);
    if production{
        let configured=std::env::var("TUYA_RUST_HTTPS_HOSTS")?;
        for raw in configured.split(',').map(str::trim).filter(|x|!x.is_empty()){
            if raw.len()>253||!raw.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'.'|b'-')){anyhow::bail!("invalid HTTPS host")}
            hosts.insert(format!("{}:{port}",raw.to_ascii_lowercase()));
        }
        if hosts.len()<=2{anyhow::bail!("production HTTPS hosts required")}
    }
    Ok(hosts)
}
fn h_host_count(h:&HeaderMap)->usize{h.get_all(header::HOST).iter().count()}
pub(super) async fn guard(State(app):State<Shared>,mut req:Request,next:middleware::Next)->Response{
    mark_peer(&mut req,app.production);
    if req.uri().path().starts_with("/api/v1/"){return next.run(req).await}
    let Some(web)=&app.web else{return ApiError(StatusCode::NOT_FOUND,"Not found").into_response()};
    // HTTP/2 uses :authority rather than a separate Host header.
    let header_host=req.headers().get(header::HOST).and_then(|x|x.to_str().ok());
    let authority=req.uri().authority().map(|a|a.as_str());
    if h_host_count(req.headers())>1||header_host.zip(authority).is_some_and(|(h,a)|!h.eq_ignore_ascii_case(a)){return denied().into_response()}
    let Some(host)=header_host.or(authority)else{return denied().into_response()};
    if !allowed_hosts(web.port,app.production).is_ok_and(|h|h.contains(&host.to_ascii_lowercase())){return denied().into_response()}
    let h=req.headers();
    if h.get("x-tuya-ingress").is_some_and(|v|v=="mobile"){return ApiError(StatusCode::NOT_FOUND,"Not found").into_response()}
    if req.method()==axum::http::Method::POST{
        let origin_ok=h.get(header::ORIGIN).is_none_or(|v|v.to_str().ok().is_some_and(|o|o==format!("https://{host}")));
        if !origin_ok||h.get("sec-fetch-site").is_some_and(|v|v=="cross-site")||post_header(h).is_err()||
          !h.get(header::CONTENT_TYPE).and_then(|v|v.to_str().ok()).is_some_and(|v|v.split(';').next().is_some_and(|v|v.trim().eq_ignore_ascii_case("application/json"))){return denied().into_response()}
    }
    next.run(req).await
}
async fn home(State(app):State<Shared>)->std::result::Result<Response,ApiError>{
    let w=configured(&app)?;
    let html=if app.production{w.html.replace("Rust: тестовый режим · копия базы · управление оборудованием отключено","Rust: рабочий режим · кандидат версии · облачная синхронизация ограничена")}else if app.pilot.is_some(){w.html.replace("Rust: тестовый режим · копия базы · управление оборудованием отключено","Rust: тестовый режим · копия базы · управление только разрешёнными реле")}else{w.html.clone()};
    let mut response=Html(html).into_response();
    response.headers_mut().insert(header::CONTENT_SECURITY_POLICY,w.csp.clone());
    Ok(response)
}
async fn manifest()->Response{
    ([(header::CONTENT_TYPE,"application/manifest+json")],Json(json!({"id":"/","name":"HomeAiServer — умный дом","short_name":"HomeAiServer","lang":"ru","start_url":"/","scope":"/","display":"standalone","background_color":"#111827","theme_color":"#111827","icons":[{"src":"/app-icon-192.png?brand=homeaiserver","sizes":"192x192","type":"image/png","purpose":"any"},{"src":"/app-icon-512.png?brand=homeaiserver","sizes":"512x512","type":"image/png","purpose":"any"}],"prefer_related_applications":false}))).into_response()
}
async fn icon192()->Response{([(header::CONTENT_TYPE,"image/png")],icons::get(192).expect("embedded icon")).into_response()}
async fn icon512()->Response{([(header::CONTENT_TYPE,"image/png")],icons::get(512).expect("embedded icon")).into_response()}
async fn health(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    let remember=home_peer(&h).is_some();
    work(app,move|app,db|{
        configured(app)?;
        let setup:bool=db.connection().query_row("SELECT NOT EXISTS(SELECT 1 FROM admin WHERE id=1)",[],|r|r.get(0)).map_err(internal)?;
        Ok(Json(json!({"status":"ok","remember_lan":remember,"version":env!("CARGO_PKG_VERSION"),"setup_required":setup,"control_enabled":app.pilot.as_ref().is_some_and(|p|p.wifi_enabled()),"zigbee_control_enabled":app.pilot.as_ref().is_some_and(|p|p.zigbee_enabled()),"migration_preview":true,"runtime":"rust","production":app.production})))
    }).await
}
async fn session(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    work(app,move|app,db|{
        let user=principal(app,db.connection(),&h)?;
        Ok(Json(json!({"authenticated":user.is_some(),"user":user,"secure_transport":true,"secret_transport":true})))
    }).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WebLogin{#[serde(default="admin")]username:String,password:String,#[serde(default)]remember_lan:bool}
fn admin()->String{"admin".into()}
async fn login(State(app):State<Shared>,h:HeaderMap,Json(body):Json<WebLogin>)->std::result::Result<Response,ApiError>{
    if !(1..=40).contains(&body.username.chars().count())||!(1..=256).contains(&body.password.chars().count()){return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY,"Некорректные поля запроса"))}
    let data=work(app,move|app,db|{
        configured(app)?;
        let peer=if body.remember_lan{Some(home_peer(&h).ok_or_else(denied)?)}else{None};
        match app.sessions.login_from(db.connection(),&body.username,&body.password,Audience::Web,peer).map_err(internal)?{
            LoginResult::Accepted(r)=>{
                if let Some(old)=cookie(&h){app.sessions.revoke_for(&old,Audience::Web).map_err(internal)?;}
                Ok(Json(json!({"token":r.access_token,"user":r.user,"ttl":r.expires_in})))
            }
            LoginResult::Invalid=>Err(unauth()),
            LoginResult::Limited=>Err(ApiError(StatusCode::TOO_MANY_REQUESTS,"Подождите минуту")),
        }
    }).await?.0;
    let ttl=data["ttl"].as_u64().ok_or_else(||internal("missing ttl"))?;
    let token=data["token"].as_str().ok_or_else(||internal("missing token"))?;
    let mut r=Json(json!({"ok":true,"user":data["user"],"secure_transport":true,"secret_transport":true})).into_response();
    r.headers_mut().insert(header::SET_COOKIE,HeaderValue::from_str(&format!("{COOKIE}={token}; Path=/; Max-Age={ttl}; Secure; HttpOnly; SameSite=Strict")).map_err(internal)?);
    Ok(r)
}
async fn logout(State(app):State<Shared>,h:HeaderMap,Json(_):Json<Empty>)->std::result::Result<Response,ApiError>{
    let _=work(app,move|app,db|{
        principal(app,db.connection(),&h)?.ok_or_else(unauth)?;
        app.sessions.revoke_for(&cookie(&h).ok_or_else(unauth)?,Audience::Web).map_err(internal)?;
        Ok(Json(json!({"ok":true})))
    }).await?;
    let mut r=Json(json!({"ok":true})).into_response();
    r.headers_mut().insert(header::SET_COOKIE,HeaderValue::from_static("tuya_session=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Strict"));
    Ok(r)
}
#[path="web_reads.rs"] mod reads;
#[path="web_control.rs"] mod relay_control;
pub(in crate::http) use reads::{fresh,live_wifi,live_zigbee};
use reads::{modules,cost,devices,zigbee,live,favorites,order,preferences,events,users,diagnostics,energy,consumption,climate,yandex,energy_history,climate_history};
use relay_control::{wifi_switch,zig_switch,bulk_get,bulk_switch};

async fn unsupported(req:Request)->ApiError{if req.uri().path().starts_with("/api/v1/"){ApiError(StatusCode::NOT_FOUND,"Not found")}else{ApiError(StatusCode::NOT_IMPLEMENTED,"Маршрут пока не перенесён в Rust")}}
async fn onvif_discover(State(app):State<Shared>,h:HeaderMap,Json(_):Json<Value>)->ApiResult{
    post_header(&h)?; let before=h.clone();
    let _=work(app.clone(),move|app,db|{if principal(app,db.connection(),&before)?.ok_or_else(unauth)?.role!="admin"||!app.production{return Err(denied())}Ok(Json(json!(true)))}).await?;
    let production=app.production;
    let result=tokio::task::spawn_blocking(move||crate::onvif::scan(production)).await.map_err(internal)?;
    work(app,move|app,db|{
        if principal(app,db.connection(),&h)?.ok_or_else(unauth)?.role!="admin"||!app.production{return Err(denied())}
        result.map(Json).map_err(|e|match e{
            crate::onvif::ScanError::Disabled=>ApiError(StatusCode::FORBIDDEN,"Поиск отключён"),
            crate::onvif::ScanError::Config=>ApiError(StatusCode::BAD_REQUEST,"Настройте разрешённую локальную сеть"),
            crate::onvif::ScanError::Busy=>ApiError(StatusCode::TOO_MANY_REQUESTS,"Повторите поиск позднее"),
            crate::onvif::ScanError::Unavailable=>ApiError(StatusCode::BAD_GATEWAY,"ONVIF-поиск недоступен")
        })
    }).await
}
async fn cameras_discover(State(app):State<Shared>,h:HeaderMap,Json(_):Json<Value>)->ApiResult{
    post_header(&h)?; let before=h.clone();
    let _=work(app.clone(),move|app,db|{if principal(app,db.connection(),&before)?.ok_or_else(unauth)?.role!="admin"||!app.production{return Err(denied())}Ok(Json(json!(true)))}).await?;
    let production=app.production;
    let result=tokio::task::spawn_blocking(move||crate::onvif::scan_cameras(production)).await.map_err(internal)?;
    work(app,move|app,db|{
        if principal(app,db.connection(),&h)?.ok_or_else(unauth)?.role!="admin"||!app.production{return Err(denied())}
        let found=result.map_err(|e|match e{
            crate::onvif::ScanError::Disabled=>ApiError(StatusCode::FORBIDDEN,"Поиск отключён"),
            crate::onvif::ScanError::Config=>ApiError(StatusCode::BAD_REQUEST,"Настройте разрешённую локальную сеть"),
            crate::onvif::ScanError::Busy=>ApiError(StatusCode::TOO_MANY_REQUESTS,"Повторите поиск позднее"),
            crate::onvif::ScanError::Unavailable=>ApiError(StatusCode::BAD_GATEWAY,"Поиск камер недоступен")
        })?;
        cameras::annotate_discovery(db.connection(),found)
    }).await
}
async fn frigate_status(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    let before=h.clone();
    let _=work(app.clone(),move|app,db|{let _=principal(app,db.connection(),&before)?.ok_or_else(unauth)?;Ok(Json(json!(true)))}).await?;
    let production=app.production;
    let result=tokio::task::spawn_blocking(move||crate::frigate::probe(production)).await.map_err(internal)?;
    work(app,move|app,db|{let u=principal(app,db.connection(),&h)?.ok_or_else(unauth)?;cameras::status_for(db.connection(),&u,result)}).await
}
async fn frigate_frame(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(id):axum::extract::Path<String>)->std::result::Result<Response,ApiError>{
    let check=|app:Shared,h:HeaderMap,id:String|async move{
    let _=work(app.clone(),move|app,db|{let u=principal(app,db.connection(),&h)?.ok_or_else(unauth)?;if !cameras::view_allowed(db.connection(),&u,&id).map_err(internal)?{return Err(denied())}if !crate::frigate::live_registered(db.connection(),&id).map_err(internal)?{return Err(ApiError(StatusCode::NOT_FOUND,"Камера недоступна"))}Ok(Json(json!(true)))}).await?;
    Ok::<(),ApiError>(())};
    check(app.clone(),h.clone(),id.clone()).await?;
    let fetch_id=id.clone();
    let production=app.production;
    let bytes=tokio::task::spawn_blocking(move||crate::frigate::frame(production,&fetch_id)).await.map_err(internal)?.map_err(|e|match e{
        crate::frigate::FrameError::Invalid=>ApiError(StatusCode::BAD_REQUEST,"Некорректное имя камеры"),
        crate::frigate::FrameError::Disabled=>ApiError(StatusCode::SERVICE_UNAVAILABLE,"Камеры не подключены"),
        crate::frigate::FrameError::Busy=>ApiError(StatusCode::TOO_MANY_REQUESTS,"Подождите"),
        crate::frigate::FrameError::Unavailable=>ApiError(StatusCode::BAD_GATEWAY,"Кадр недоступен")
    })?;
    check(app,h,id).await?;
    Ok(([(header::CONTENT_TYPE,"image/jpeg"),(header::CACHE_CONTROL,"no-store"),(header::X_CONTENT_TYPE_OPTIONS,"nosniff")],bytes).into_response())
}
pub(super) fn routes()->Router<Shared>{
    Router::new().merge(cameras::routes()).merge(video::routes()).route("/",get(home)).route("/manifest.webmanifest",get(manifest)).route("/app-icon-192.png",get(icon192)).route("/app-icon-512.png",get(icon512))
        .route("/api/health",get(health)).route("/api/updates/check",get(updates::check)).route("/api/updates/staged",get(updates::staged_status)).route("/api/updates/install-staged",post(updates::install_staged)).route("/api/session",get(session)).route("/api/login",post(login)).route("/api/logout",post(logout))
        .route("/api/edge/nodes",get(edge::nodes)).route("/api/edge/discovery",post(edge::inventory::web_scan)).route("/api/modules",get(modules)).route("/api/frigate/status",get(frigate_status)).route("/api/onvif/discover",post(onvif_discover)).route("/api/cameras/discover",post(cameras_discover)).route("/api/frigate/cameras/{id}/frame",get(frigate_frame)).route("/api/energy/cost",get(cost)).route("/api/devices",get(devices)).route("/api/zigbee",get(zigbee)).route("/api/cards/live",get(live))
        .route("/api/favorites",get(favorites)).route("/api/device-order",get(order)).route("/api/card-preferences",get(preferences))
        .route("/api/events",get(events)).route("/api/users",get(users)).route("/api/diagnostics",get(diagnostics))
        .route("/api/yandex/account",get(yandex)).route("/api/energy",get(energy)).route("/api/energy/consumption",get(consumption)).route("/api/climate",get(climate)).route("/api/energy/history",get(energy_history)).route("/api/climate/history",get(climate_history))
        .route("/api/bulk-relays",get(bulk_get).post(bulk_switch)).route("/api/devices/{id}/switch",post(wifi_switch)).route("/api/zigbee/{id}/relay-switch",post(zig_switch))
        .merge(administration::routes())
        .merge(settings::routes()).merge(energy_admin::routes()).merge(registry::routes()).merge(esphome::routes()).merge(station::routes()).merge(diagnostics::routes()).merge(cloud_admin::routes()).merge(yandex_manage::web_routes())
        .fallback(unsupported)
}
#[path="web_inventory.rs"]pub(super) mod inventory;
