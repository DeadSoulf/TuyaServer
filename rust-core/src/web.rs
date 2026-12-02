//! HTTPS-only browser preview. Cookie audience is distinct from mobile bearer tokens.
//! The existing UI is rendered from a trusted local asset; unsupported routes fail closed.
use super::*;
#[path="web_admin.rs"]pub(super) mod administration;
#[path="web_settings.rs"]pub(super) mod settings;
#[path="web_energy.rs"]mod energy_admin;
#[path="web_registry.rs"]mod registry;
#[path="web_esphome.rs"]mod esphome;
#[path="web_station.rs"]pub(super) mod station;
#[path="web_diagnostics.rs"]pub(super) mod diagnostics;
#[path="web_cloud.rs"]pub(super) mod cloud_admin;
#[path="yandex_manage.rs"]pub(super) mod yandex_manage;
#[path="web_icons.rs"]mod icons;
#[path="web_updates.rs"]mod updates;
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
pub(super) async fn guard(State(app):State<Shared>,req:Request,next:middleware::Next)->Response{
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
    ([(header::CONTENT_TYPE,"application/manifest+json")],Json(json!({"id":"/","name":"TuyaServer — умный дом","short_name":"TuyaServer","lang":"ru","start_url":"/","scope":"/","display":"standalone","background_color":"#111827","theme_color":"#111827","icons":[{"src":"/app-icon-192.png","sizes":"192x192","type":"image/png","purpose":"any"},{"src":"/app-icon-512.png","sizes":"512x512","type":"image/png","purpose":"any"}],"prefer_related_applications":false}))).into_response()
}
async fn icon192()->Response{([(header::CONTENT_TYPE,"image/png")],icons::get(192).expect("embedded icon")).into_response()}
async fn icon512()->Response{([(header::CONTENT_TYPE,"image/png")],icons::get(512).expect("embedded icon")).into_response()}
async fn health(State(app):State<Shared>)->ApiResult{
    work(app,|app,db|{
        configured(app)?;
        let setup:bool=db.connection().query_row("SELECT NOT EXISTS(SELECT 1 FROM admin WHERE id=1)",[],|r|r.get(0)).map_err(internal)?;
        Ok(Json(json!({"status":"ok","version":env!("CARGO_PKG_VERSION"),"setup_required":setup,"control_enabled":app.pilot.as_ref().is_some_and(|p|p.wifi_enabled()),"zigbee_control_enabled":app.pilot.as_ref().is_some_and(|p|p.zigbee_enabled()),"migration_preview":true,"runtime":"rust","production":app.production})))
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
#[derive(Clone,Copy)]enum Read{Modules,Cost,Devices,Zigbee,Live,Favorites,Order,Preferences,Events,Users,Diagnostics,Energy,Climate,Yandex,Consumption}
async fn read(app:Shared,h:HeaderMap,which:Read)->ApiResult{
    work(app,move|app,db|{
        // Session, role and resource projection all use a single SQLite read snapshot.
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=principal(app,&tx,&h)?.ok_or_else(unauth)?;
        let policy=Policy::load(&tx,&u.username).map_err(internal)?;
        if matches!(which,Read::Events|Read::Users|Read::Diagnostics)&&u.role!="admin"{return Err(denied())}
        let value=match which{
            Read::Modules=>crate::modules::catalog(u.role=="admin"),
            Read::Cost=>mobile::cost_in(&tx,&policy,&u.username,jiff::Timestamp::now().as_second())?,
            Read::Yandex=>cloud_admin::account(app,&tx,&u,&policy)?,
            Read::Consumption=>mobile::consumption_in(&tx,&policy,jiff::Timestamp::now().as_second())?,
            Read::Energy=>inventory::energy(&tx,&policy)?,
            Read::Climate=>mobile::climate_in(app,&tx,&policy,&u.username)?,
            Read::Devices=>live_wifi(app,&tx,&policy,&u.username)?,
            Read::Zigbee=>live_zigbee(app,&tx,&policy,&u.username)?,
            Read::Live=>json!({"wifi":live_wifi(app,&tx,&policy,&u.username)?,"zigbee":live_zigbee(app,&tx,&policy,&u.username)?}),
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
                json!({"version":env!("CARGO_PKG_VERSION"),"database":check,"devices":count,"tinytuya":"Rust preview","mode":"local","networks":[],"polling":app.poll_metrics.as_ref().and_then(|v|v.lock().ok().map(|v|v.clone())),"manual_read_enabled":app.diagnostics.is_some(),"settings_write_enabled":app.admin_write&&app.writes_allowed()})
            },
        };
        tx.commit().map_err(internal)?;Ok(Json(value))
    }).await
}
macro_rules! handler{($name:ident,$v:ident)=>{async fn $name(State(app):State<Shared>,h:HeaderMap)->ApiResult{read(app,h,Read::$v).await}}}
handler!(modules,Modules);handler!(cost,Cost);handler!(devices,Devices);handler!(zigbee,Zigbee);handler!(live,Live);handler!(favorites,Favorites);handler!(order,Order);handler!(preferences,Preferences);handler!(events,Events);handler!(users,Users);handler!(diagnostics,Diagnostics);handler!(energy,Energy);handler!(consumption,Consumption);handler!(climate,Climate);handler!(yandex,Yandex);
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
// A snapshot never gains freshness merely because its timestamp is recent.
// Only this process's polling observations can be advertised as current.
pub(in crate::http) fn fresh(app:&App,c:&Connection,d:&Value,child:bool)->std::result::Result<bool,ApiError>{
    let Some(start)=app.live_since else{return Ok(false)};
    let now=jiff::Timestamp::now().as_second();
    let source=d["source_key"].as_str().unwrap_or("");
    let ok=if child{
        let Some((g,n))=source.strip_prefix("zigbee:").and_then(|s|s.split_once('/'))else{return Ok(false)};
        c.query_row("SELECT EXISTS(SELECT 1 FROM zigbee_nodes n JOIN zigbee_gateways g ON g.gateway_id=n.gateway_id WHERE n.gateway_id=?1 AND n.cid=?2 AND n.online=1 AND n.read_result='ok' AND unixepoch(n.read_at) BETWEEN max(?3,?4-180) AND ?4 AND g.result='ok' AND unixepoch(g.checked_at) BETWEEN max(?3,?4-180) AND ?4)",rusqlite::params![g,n,start,now],|r|r.get(0)).map_err(internal)?
    }else{
        let Some(id)=source.strip_prefix("wifi:")else{return Ok(false)};
        c.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND connection='online' AND unixepoch(checked_at) BETWEEN max(?2,?3-90) AND ?3)",rusqlite::params![id,start,now],|r|r.get(0)).map_err(internal)?
    };
    Ok(ok)
}
pub(in crate::http) fn live_wifi(app:&App,c:&Connection,p:&Policy,user:&str)->std::result::Result<Value,ApiError>{
    let mut v=inventory::wifi(c,p)?;
    for d in v.as_array_mut().expect("array"){
        let fresh=fresh(app,c,d,false)?;
        d["profile"]["fresh"]=json!(fresh);
        if fresh{d["profile"]["note"]=json!("Подтверждённый локальный опрос Rust")}
        if fresh&&d["profile"]["kind"]=="smart_meter"{
            let now=jiff::Timestamp::now().as_second();
            if let (Some(start),Some(id))=(app.live_since,d["id"].as_str()){
                if let Some((ts,values))=crate::cache::phase_live(c,id,start,now).map_err(internal)?{
                    d["profile"]["phase_ts"]=json!(ts);
                    for ((dp,label,unit),value) in [("6.voltage","Напряжение","V"),("6.current","Ток","A"),("6.power","Мощность","W")].into_iter().zip(values){
                        let metric=json!({"dp":dp,"label":label,"unit":unit,"value":value,"source_ts":ts});
                        d["profile"]["metrics"].as_array_mut().expect("metrics").push(metric.clone());
                        d["profile"]["summary_metrics"].as_array_mut().expect("summary").push(metric);
                    }
                }
            }
        }
        if let (Some(pilot),Some(state),Some(source))=(&app.pilot,d["profile"]["relay"].as_bool(),d["source_key"].as_str()){
            d["pilot"]["permitted"]=json!(fresh&&pilot.can_switch(c,user,source,state).map_err(internal)?);
        }
    }Ok(v)
}
pub(in crate::http) fn live_zigbee(app:&App,c:&Connection,p:&Policy,user:&str)->std::result::Result<Value,ApiError>{
    let mut v=inventory::zigbee(c,p)?;
    for d in v["nodes"].as_array_mut().expect("array"){
        let fresh=fresh(app,c,d,true)?;
        d["profile"]["fresh"]=json!(fresh);
        if fresh{d["profile"]["note"]=json!("Подтверждённый локальный опрос Rust")}
        if let (Some(pilot),Some(state),Some(source))=(&app.pilot,d["dps"]["1"].as_bool(),d["source_key"].as_str()){
            d["relay_control"]["permitted"]=json!(fresh&&pilot.can_switch(c,user,source,state).map_err(internal)?);
        }
    }Ok(v)
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct WifiSwitch{dp:String,expected:bool,value:bool}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct ZigSwitch{cid:String,expected:bool,value:bool}
async fn web_command(app:Shared,h:HeaderMap,source:String,dp:String,expected:bool,value:bool)->ApiResult{
    if !mobile::source_valid(&source)||!matches!(dp.as_str(),"1"|"16")||expected==value{return Err(ApiError(StatusCode::BAD_REQUEST,"Некорректная команда"))}
    work(app,move|app,db|{
        let u=principal(app,db.connection(),&h)?.ok_or_else(unauth)?;
        let Some(pilot)=&app.pilot else{return Err(denied())};
        if app.live_since.is_none(){return Err(denied())}
        if !Policy::load(db.connection(),&u.username).map_err(internal)?.control_granted(&source){return Err(denied())}
        if !fresh(app,db.connection(),&json!({"source_key":source}),source.starts_with("zigbee:"))?{return Err(ApiError(StatusCode::CONFLICT,"Нет свежего состояния"))}
        let cmd=crate::control::Command{source,expected,value};
        let token=cookie(&h).ok_or_else(unauth)?;
        let valid=||Ok(app.sessions.principal_for(db.connection(),&token,Audience::Web)?.is_some_and(|p|p==u));
        use crate::control::Failure;
        match pilot.switch(db,&app.db,&u.username,&cmd,Some(&dp),valid).map_err(internal)?{
            Ok(v)=>Ok(Json(json!({"dps":{dp:v}}))),
            Err(Failure::Denied)=>Err(denied()),
            Err(Failure::Invalid)=>Err(ApiError(StatusCode::BAD_REQUEST,"Некорректная команда")),
            Err(Failure::Changed)=>Err(ApiError(StatusCode::CONFLICT,"Состояние реле изменилось. Обновите показания")),
            Err(Failure::Blocked)=>Err(ApiError(StatusCode::CONFLICT,"Включение заблокировано защитой устройства")),
            Err(Failure::Busy)=>Err(ApiError(StatusCode::CONFLICT,"Контроллер не освободился. Команда не отправлена")),
            Err(Failure::Unconfirmed)=>Err(ApiError(StatusCode::BAD_GATEWAY,"Команда не подтверждена. Проверьте фактическое состояние")),
        }
    }).await
}
async fn wifi_switch(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(id):axum::extract::Path<String>,Json(b):Json<WifiSwitch>)->ApiResult{web_command(app,h,format!("wifi:{id}"),b.dp,b.expected,b.value).await}
async fn zig_switch(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(id):axum::extract::Path<String>,Json(b):Json<ZigSwitch>)->ApiResult{web_command(app,h,format!("zigbee:{id}/{}",b.cid),"1".into(),b.expected,b.value).await}

/* Bulk relay operations are opt-in, separately from individual relay control.
 * Only exact Zigbee relay identifiers are supported; meter breakers and gates
 * cannot enter this path. Never retry or compensate an uncertain command. */
#[derive(Deserialize,Clone)]
#[serde(deny_unknown_fields)]
struct BulkItem{source:String,expected:bool}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BulkRequest{items:Vec<BulkItem>,value:bool}
fn bulk_sources(raw:&str)->std::collections::BTreeSet<String>{
    raw.split(',').map(str::trim).filter(|s|s.starts_with("zigbee:")&&mobile::source_valid(s)).map(str::to_owned).collect()
}
fn bulk_shape(b:&BulkRequest)->bool{
    (1..=4).contains(&b.items.len())&&b.items.iter().all(|i|i.expected!=b.value&&i.source.starts_with("zigbee:")&&mobile::source_valid(&i.source))&&
    b.items.iter().map(|i|&i.source).collect::<std::collections::BTreeSet<_>>().len()==b.items.len()
}
fn bulk_config(app:&App)->std::collections::BTreeSet<String>{
    if !app.production||app.live_since.is_none()||app.pilot.is_none(){return Default::default()}
    bulk_sources(&std::env::var("TUYA_BULK_RELAY_ALLOWLIST").unwrap_or_default())
}
fn bulk_candidates(app:&App,c:&Connection,user:&str)->std::result::Result<Vec<Value>,ApiError>{
    let allowed=bulk_config(app);
    if allowed.is_empty(){return Ok(vec![])}
    let p=Policy::load(c,user).map_err(internal)?;
    let z=live_zigbee(app,c,&p,user)?;
    Ok(z["nodes"].as_array().into_iter().flatten().filter_map(|n|{
        let source=n["source_key"].as_str()?;
        let state=n["dps"]["1"].as_bool()?;
        if !allowed.contains(source)||n["profile"]["kind"]!="relay"||n["profile"]["fresh"]!=true||n["relay_control"]["permitted"]!=true{return None}
        Some(json!({"source":source,"name":n["display_name"],"location":n["display_location"],"state":state}))
    }).collect())
}
async fn bulk_get(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=principal(app,&tx,&h)?.ok_or_else(unauth)?;
        let candidates=bulk_candidates(app,&tx,&u.username)?;
        tx.commit().map_err(internal)?;
        Ok(Json(json!({"enabled":!bulk_config(app).is_empty(),"max_items":4,"candidates":candidates})))
    }).await
}
fn bulk_run(items:&[BulkItem],mut send:impl FnMut(&BulkItem)->&'static str)->Vec<Value>{
    let mut stopped=false;let mut rows=vec![];
    for item in items{
        let status=if stopped{"not_sent"}else{send(item)};
        stopped|=status!="confirmed";
        rows.push(json!({"source":item.source,"status":status}));
    }
    rows
}
async fn bulk_switch(State(app):State<Shared>,h:HeaderMap,Json(b):Json<BulkRequest>)->ApiResult{
    if !bulk_shape(&b){return Err(ApiError(StatusCode::BAD_REQUEST,"Некорректный список реле"))}
    work(app,move|app,db|{
        let u=principal(app,db.connection(),&h)?.ok_or_else(unauth)?;
        let allowed=bulk_config(app);
        let Some(pilot)=&app.pilot else{return Err(denied())};
        if allowed.is_empty()||b.items.iter().any(|i|!allowed.contains(&i.source)){return Err(denied())}
        let token=cookie(&h).ok_or_else(unauth)?;
        // Preflight the entire batch before any packet; then recheck each relay
        // and the session immediately before its existing guarded operation.
        let candidates=bulk_candidates(app,db.connection(),&u.username)?;
        if b.items.iter().any(|i|!candidates.iter().any(|n|n["source"]==i.source&&n["state"]==i.expected)){
            return Err(ApiError(StatusCode::CONFLICT,"Состояние или разрешение реле изменилось"))
        }
        let rows=bulk_run(&b.items,|i|{
            let valid=||Ok(app.sessions.principal_for(db.connection(),&token,Audience::Web)?.is_some_and(|p|p==u));
            if !valid().unwrap_or(false){return "denied"}
            if !fresh(app,db.connection(),&json!({"source_key":i.source}),true).unwrap_or(false){return "stale"}
            let cmd=crate::control::Command{source:i.source.clone(),expected:i.expected,value:b.value};
            use crate::control::Failure;
            match pilot.switch(db,&app.db,&u.username,&cmd,Some("1"),valid){
                Ok(Ok(v)) if v==b.value=>"confirmed",
                Ok(Err(Failure::Denied|Failure::Invalid))=>"denied",
                Ok(Err(Failure::Changed))=>"changed",
                Ok(Err(Failure::Blocked))=>"blocked",
                Ok(Err(Failure::Busy))=>"busy",
                _=>"unconfirmed",
            }
        });
        Ok(Json(json!({"results":rows,"complete":rows.iter().all(|r|r["status"]=="confirmed")})))
    }).await
}
#[cfg(test)]mod bulk_tests{
    use super::*;
    #[test]fn bulk_is_opt_in_bounded_and_stops_after_uncertainty(){
        let a=BulkItem{source:"zigbee:hub/a".into(),expected:false};
        let b=BulkItem{source:"zigbee:hub/b".into(),expected:false};
        let c=BulkItem{source:"zigbee:hub/c".into(),expected:false};
        assert!(bulk_sources("").is_empty());
        assert_eq!(bulk_sources("wifi:breaker,zigbee:hub/a,*,zigbee:hub/a").len(),1);
        assert!(bulk_shape(&BulkRequest{items:vec![a.clone(),b.clone()],value:true}));
        assert!(!bulk_shape(&BulkRequest{items:vec![a.clone(),a.clone()],value:true}));
        assert!(!bulk_shape(&BulkRequest{items:vec![a.clone()],value:false}));
        assert!(!bulk_shape(&BulkRequest{items:vec![BulkItem{source:"wifi:breaker".into(),expected:false}],value:true}));
        let mut calls=0;
        let rows=bulk_run(&[a,b,c],|_|{calls+=1;if calls==1{"confirmed"}else{"unconfirmed"}});
        assert_eq!(calls,2);assert_eq!(rows[2]["status"],"not_sent");
    }
}

async fn unsupported(req:Request)->ApiError{if req.uri().path().starts_with("/api/v1/"){ApiError(StatusCode::NOT_FOUND,"Not found")}else{ApiError(StatusCode::NOT_IMPLEMENTED,"Маршрут пока не перенесён в Rust")}}
async fn frigate_status(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    work(app.clone(),move|app,db|{if principal(app,db.connection(),&h)?.ok_or_else(unauth)?.role!="admin"{return Err(denied())}Ok(Json(json!(true)))}).await?;
    let production=app.production;
    tokio::task::spawn_blocking(move||Json(crate::frigate::probe(production))).await.map_err(internal)
}
async fn frigate_frame(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(id):axum::extract::Path<String>)->std::result::Result<Response,ApiError>{
    work(app.clone(),move|app,db|{if principal(app,db.connection(),&h)?.ok_or_else(unauth)?.role!="admin"{return Err(denied())}Ok(Json(json!(true)))}).await?;
    let production=app.production;
    let bytes=tokio::task::spawn_blocking(move||crate::frigate::frame(production,&id)).await.map_err(internal)?.map_err(|e|match e{
        crate::frigate::FrameError::Invalid=>ApiError(StatusCode::BAD_REQUEST,"Некорректное имя камеры"),
        crate::frigate::FrameError::Disabled=>ApiError(StatusCode::SERVICE_UNAVAILABLE,"Камеры не подключены"),
        crate::frigate::FrameError::Busy=>ApiError(StatusCode::TOO_MANY_REQUESTS,"Подождите"),
        crate::frigate::FrameError::Unavailable=>ApiError(StatusCode::BAD_GATEWAY,"Кадр недоступен")
    })?;
    Ok(([(header::CONTENT_TYPE,"image/jpeg"),(header::CACHE_CONTROL,"no-store"),(header::X_CONTENT_TYPE_OPTIONS,"nosniff")],bytes).into_response())
}
pub(super) fn routes()->Router<Shared>{
    Router::new().route("/",get(home)).route("/manifest.webmanifest",get(manifest)).route("/app-icon-192.png",get(icon192)).route("/app-icon-512.png",get(icon512))
        .route("/api/health",get(health)).route("/api/updates/check",get(updates::check)).route("/api/updates/staged",get(updates::staged_status)).route("/api/updates/install-staged",post(updates::install_staged)).route("/api/session",get(session)).route("/api/login",post(login)).route("/api/logout",post(logout))
        .route("/api/modules",get(modules)).route("/api/frigate/status",get(frigate_status)).route("/api/frigate/cameras/{id}/frame",get(frigate_frame)).route("/api/energy/cost",get(cost)).route("/api/devices",get(devices)).route("/api/zigbee",get(zigbee)).route("/api/cards/live",get(live))
        .route("/api/favorites",get(favorites)).route("/api/device-order",get(order)).route("/api/card-preferences",get(preferences))
        .route("/api/events",get(events)).route("/api/users",get(users)).route("/api/diagnostics",get(diagnostics))
        .route("/api/yandex/account",get(yandex)).route("/api/energy",get(energy)).route("/api/energy/consumption",get(consumption)).route("/api/climate",get(climate)).route("/api/energy/history",get(energy_history)).route("/api/climate/history",get(climate_history))
        .route("/api/bulk-relays",get(bulk_get).post(bulk_switch)).route("/api/devices/{id}/switch",post(wifi_switch)).route("/api/zigbee/{id}/relay-switch",post(zig_switch))
        .merge(administration::routes())
        .merge(settings::routes()).merge(energy_admin::routes()).merge(registry::routes()).merge(esphome::routes()).merge(station::routes()).merge(diagnostics::routes()).merge(cloud_admin::routes()).merge(yandex_manage::web_routes())
        .fallback(unsupported)
}
#[path="web_inventory.rs"]pub(super) mod inventory;
