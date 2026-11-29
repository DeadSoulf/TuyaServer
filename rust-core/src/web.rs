//! HTTPS-only browser preview. Cookie audience is distinct from mobile bearer tokens.
//! The existing UI is rendered from a trusted local asset; unsupported routes fail closed.
use super::*;
#[path="web_admin.rs"]mod administration;
#[path="web_settings.rs"]mod settings;
#[path="web_energy.rs"]mod energy_admin;
#[path="web_registry.rs"]mod registry;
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
        let html=html.replace("__TUYA_VERSION__",env!("CARGO_PKG_VERSION"));
        let (_,s)=html.split_once("<script>").ok_or_else(||anyhow::anyhow!("missing script"))?;
        let (script,_)=s.split_once("</script>").ok_or_else(||anyhow::anyhow!("missing script end"))?;
        let hash=Base64::encode_string(&Sha256::digest(script.as_bytes()));
        let csp=HeaderValue::from_str(&format!("default-src 'self'; script-src 'self' 'sha256-{hash}'; style-src 'self' 'unsafe-inline'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"))?;
        // Fixed notice outside the trusted script: backup reads, not a second active controller.
        let pos=html.find("<body>").ok_or_else(||anyhow::anyhow!("missing body"))?+6;
        let mut html=html;html.insert_str(pos,"<div role=\"status\" style=\"padding:8px;text-align:center;background:#493565;color:white\">Rust: тестовый режим · копия базы · управление оборудованием отключено</div>");
        Ok(Self{html,csp,port})
    }
}
const COOKIE:&str="tuya_session";
fn cookie(h:&HeaderMap)->Option<String>{
    let mut token=None;
    for v in h.get_all(header::COOKIE).iter(){
        for pair in v.to_str().ok()?.split(';'){
            if let Some((k,v))=pair.trim().split_once('='){
                if k==COOKIE{
                    if token.is_some()||v.len()!=43||!v.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_')){return None}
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
    match cookie(h){Some(t)=>app.sessions.principal_for(db,&t,Audience::Web).map_err(internal),None=>Ok(None)}
}
pub(super) async fn guard(State(app):State<Shared>,req:Request,next:middleware::Next)->Response{
    if req.uri().path().starts_with("/api/v1/"){return next.run(req).await}
    let Some(web)=&app.web else{return ApiError(StatusCode::NOT_FOUND,"Not found").into_response()};
    let host=req.headers().get(header::HOST).and_then(|x|x.to_str().ok()).unwrap_or("");
    if host!=format!("127.0.0.1:{}",web.port)&&host!=format!("localhost:{}",web.port){return denied().into_response()}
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
    let mut response=Html(w.html.clone()).into_response();
    response.headers_mut().insert(header::CONTENT_SECURITY_POLICY,w.csp.clone());
    Ok(response)
}
async fn manifest()->Response{
    ([(header::CONTENT_TYPE,"application/manifest+json")],Json(json!({"id":"/","name":"TuyaServer — умный дом","short_name":"TuyaServer","lang":"ru","start_url":"/","scope":"/","display":"standalone","background_color":"#111827","theme_color":"#111827","prefer_related_applications":false}))).into_response()
}
async fn health(State(app):State<Shared>)->ApiResult{
    work(app,|app,db|{
        configured(app)?;
        let setup:bool=db.connection().query_row("SELECT NOT EXISTS(SELECT 1 FROM admin WHERE id=1)",[],|r|r.get(0)).map_err(internal)?;
        Ok(Json(json!({"status":"ok","version":env!("CARGO_PKG_VERSION"),"setup_required":setup,"control_enabled":false,"zigbee_control_enabled":false,"migration_preview":true})))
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
struct WebLogin{#[serde(default="admin")]username:String,password:String}
fn admin()->String{"admin".into()}
async fn login(State(app):State<Shared>,h:HeaderMap,Json(body):Json<WebLogin>)->std::result::Result<Response,ApiError>{
    if !(1..=40).contains(&body.username.chars().count())||!(1..=256).contains(&body.password.chars().count()){return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY,"Некорректные поля запроса"))}
    let data=work(app,move|app,db|{
        configured(app)?;
        match app.sessions.login_for(db.connection(),&body.username,&body.password,Audience::Web).map_err(internal)?{
            LoginResult::Accepted(r)=>{
                if let Some(old)=cookie(&h){app.sessions.revoke_for(&old,Audience::Web).map_err(internal)?;}
                Ok(Json(json!({"token":r.access_token,"user":r.user})))
            }
            LoginResult::Invalid=>Err(unauth()),
            LoginResult::Limited=>Err(ApiError(StatusCode::TOO_MANY_REQUESTS,"Подождите минуту")),
        }
    }).await?.0;
    let token=data["token"].as_str().ok_or_else(||internal("missing token"))?;
    let mut r=Json(json!({"ok":true,"user":data["user"],"secure_transport":true,"secret_transport":true})).into_response();
    r.headers_mut().insert(header::SET_COOKIE,HeaderValue::from_str(&format!("{COOKIE}={token}; Path=/; Max-Age=43200; Secure; HttpOnly; SameSite=Strict")).map_err(internal)?);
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
#[derive(Clone,Copy)]enum Read{Devices,Zigbee,Live,Favorites,Order,Preferences,Events,Users,Diagnostics,Energy,Climate,Yandex,Consumption}
async fn read(app:Shared,h:HeaderMap,which:Read)->ApiResult{
    work(app,move|app,db|{
        // Session, role and resource projection all use a single SQLite read snapshot.
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=principal(app,&tx,&h)?.ok_or_else(unauth)?;
        let policy=Policy::load(&tx,&u.username).map_err(internal)?;
        if matches!(which,Read::Events|Read::Users|Read::Diagnostics)&&u.role!="admin"{return Err(denied())}
        let value=match which{
            Read::Yandex=>{
                let Some((key,path))=&app.cloud else{return Err(ApiError(StatusCode::SERVICE_UNAVAILABLE,"Облачный кэш не настроен"))};
                let vault=crate::vault::Vault::open(key).map_err(internal)?;
                let data=crate::cloud_cache::inventory_in(&tx,&vault,path,&u.username).map_err(internal)?;
                let mut devices=vec![];
                for d in data["devices"].as_array().expect("cloud devices"){
                    let id=d["id"].as_str().and_then(|s|s.strip_prefix("yandex:")).unwrap_or("");
                    let values:Vec<_>=d["metrics"].as_array().into_iter().flatten().map(|m|json!({"instance":m["id"],"value":m["value"],"unit":m["unit"],"type":"devices.properties.float","last_updated":null})).collect();
                    devices.push(json!({"id":id,"name":d["name"],"display_name":d["name"],"room":d["location"],"display_location":d["location"],"type":d["kind"],"state":"unknown","visible":true,"values":values,"functions":[],"device_info":{},"source_key":d["id"]}));
                }
                json!({"authorized":!devices.is_empty(),"checked_at":data["checked_at"],"devices":devices,"scope":"iot:view","sync":{"result":"waiting","interval":120,"error":null},"migration_preview":true})
            },
            Read::Consumption=>mobile::consumption_in(&tx,&policy,jiff::Timestamp::now().as_second())?,
            Read::Energy=>inventory::energy(&tx,&policy)?,
            Read::Climate=>mobile::climate_in(app,&tx,&policy,&u.username)?,
            Read::Devices=>inventory::wifi(&tx,&policy)?,
            Read::Zigbee=>inventory::zigbee(&tx,&policy)?,
            Read::Live=>json!({"wifi":inventory::wifi(&tx,&policy)?,"zigbee":inventory::zigbee(&tx,&policy)?}),
            Read::Favorites=>{
                let mut q=tx.prepare(if u.owner{"SELECT source FROM device_favorites WHERE ?1='admin' ORDER BY source"}else{"SELECT source FROM user_favorites WHERE username=?1 ORDER BY source"}).map_err(internal)?;
                let rows=q.query_map([&u.username],|r|r.get::<_,String>(0)).map_err(internal)?;
                let mut out=Vec::new();for row in rows{let s=row.map_err(internal)?;if policy.can_view(&s){out.push(s)}}
                json!({"sources":out})
            },
            Read::Order=>{
                let row:Option<(String,i64)>=tx.query_row("SELECT keys_json,revision FROM device_order WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(internal)?;
                let (s,revision)=row.unwrap_or(("[]".into(),0));let mut order:Vec<String>=serde_json::from_str(&s).map_err(internal)?;order.retain(|s|policy.can_view(s));json!({"order":order,"revision":revision})
            },
            Read::Preferences=>{
                let mut q=tx.prepare("SELECT source,hidden_json,revision FROM card_preferences").map_err(internal)?;
                let rows=q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,i64>(2)?))).map_err(internal)?;
                let mut cards=serde_json::Map::new();
                for row in rows{let(s,h,r)=row.map_err(internal)?;if policy.can_view(&s){let h=match h{Some(h)=>serde_json::to_value(serde_json::from_str::<Vec<String>>(&h).map_err(internal)?).map_err(internal)?,None=>Value::Null};cards.insert(s,json!({"hidden":h,"revision":r}));}}
                json!({"cards":cards})
            },
            Read::Events=>{
                let mut q=tx.prepare("SELECT ts,message FROM events ORDER BY id DESC LIMIT 100").map_err(internal)?;
                let rows=q.query_map([],|r|Ok(json!({"ts":r.get::<_,String>(0)?,"message":r.get::<_,String>(1)?}))).map_err(internal)?;
                json!(rows.collect::<rusqlite::Result<Vec<_>>>().map_err(internal)?)
            },
            Read::Users=>{
                let mut q=tx.prepare("SELECT username,role,enabled FROM users ORDER BY username").map_err(internal)?;
                let mut users=vec![json!({"username":"admin","role":"admin","enabled":true,"owner":true})];
                let rows=q.query_map([],|r|Ok(json!({"username":r.get::<_,String>(0)?,"role":r.get::<_,String>(1)?,"enabled":r.get::<_,i64>(2)?==1,"owner":false}))).map_err(internal)?;
                users.extend(rows.collect::<rusqlite::Result<Vec<_>>>().map_err(internal)?);json!({"users":users})
            },
            Read::Diagnostics=>{
                let check:String=tx.query_row("PRAGMA quick_check(1)",[],|r|r.get(0)).map_err(internal)?;
                let count:i64=tx.query_row("SELECT count(*) FROM devices",[],|r|r.get(0)).map_err(internal)?;
                json!({"version":env!("CARGO_PKG_VERSION"),"database":check,"devices":count,"tinytuya":"Rust preview","mode":"local","networks":[]})
            },
        };
        tx.commit().map_err(internal)?;Ok(Json(value))
    }).await
}
macro_rules! handler{($name:ident,$v:ident)=>{async fn $name(State(app):State<Shared>,h:HeaderMap)->ApiResult{read(app,h,Read::$v).await}}}
handler!(devices,Devices);handler!(zigbee,Zigbee);handler!(live,Live);handler!(favorites,Favorites);handler!(order,Order);handler!(preferences,Preferences);handler!(events,Events);handler!(users,Users);handler!(diagnostics,Diagnostics);handler!(energy,Energy);handler!(consumption,Consumption);handler!(climate,Climate);handler!(yandex,Yandex);
async fn history(app:Shared,h:HeaderMap,q:HistoryQuery,domain:Domain)->ApiResult{
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let user=principal(app,&tx,&h)?.ok_or_else(unauth)?;
        let metric=q.metric.as_deref().unwrap_or(match domain{Domain::Energy=>"usage",Domain::Climate=>"temperature"});
        let outcome=mobile::history_in(app,&tx,&user.username,domain,&q.did,metric,q.period.as_deref().unwrap_or("day")).map_err(internal)?;
        tx.commit().map_err(internal)?;
        match outcome{Outcome::Found(v)=>Ok(Json(v)),Outcome::Denied=>Err(denied()),Outcome::Invalid(s)=>Err(ApiError(StatusCode::BAD_REQUEST,s))}
    }).await
}
async fn energy_history(State(app):State<Shared>,h:HeaderMap,Query(q):Query<HistoryQuery>)->ApiResult{history(app,h,q,Domain::Energy).await}
async fn climate_history(State(app):State<Shared>,h:HeaderMap,Query(q):Query<HistoryQuery>)->ApiResult{history(app,h,q,Domain::Climate).await}
async fn unsupported(req:Request)->ApiError{if req.uri().path().starts_with("/api/v1/"){ApiError(StatusCode::NOT_FOUND,"Not found")}else{ApiError(StatusCode::NOT_IMPLEMENTED,"Маршрут пока не перенесён в Rust")}}
pub(super) fn routes()->Router<Shared>{
    Router::new().route("/",get(home)).route("/manifest.webmanifest",get(manifest))
        .route("/api/health",get(health)).route("/api/session",get(session)).route("/api/login",post(login)).route("/api/logout",post(logout))
        .route("/api/devices",get(devices)).route("/api/zigbee",get(zigbee)).route("/api/cards/live",get(live))
        .route("/api/favorites",get(favorites)).route("/api/device-order",get(order)).route("/api/card-preferences",get(preferences))
        .route("/api/events",get(events)).route("/api/users",get(users)).route("/api/diagnostics",get(diagnostics))
        .route("/api/yandex/account",get(yandex)).route("/api/energy",get(energy)).route("/api/energy/consumption",get(consumption)).route("/api/climate",get(climate)).route("/api/energy/history",get(energy_history)).route("/api/climate/history",get(climate_history))
        .merge(administration::routes())
        .merge(settings::routes()).merge(energy_admin::routes()).merge(registry::routes())
        .fallback(unsupported)
}
#[path="web_inventory.rs"]pub(super) mod inventory;
