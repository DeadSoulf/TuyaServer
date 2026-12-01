//! Shared web/mobile cloud authorization and narrowly scoped, confirmed commands.
use super::*;
use crate::{auth::PublicAccount,access::Policy,yandex};
use rusqlite::Connection;
use std::path::Path;
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Device{id:String}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Permit{id:String,enabled:bool}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Action{id:String,instance:String,expected:Value,value:Value}
fn bad()->ApiError{ApiError(StatusCode::BAD_REQUEST,"Некорректный запрос")}
fn denied()->ApiError{ApiError(StatusCode::FORBIDDEN,"Требуется владелец и явное разрешение управления")}
fn failed()->ApiError{ApiError(StatusCode::BAD_GATEWAY,"Запрос Яндекса не подтверждён. Проверьте связь, авторизацию и текущее состояние; команда не повторяется автоматически.")}
fn config(app:&App)->std::result::Result<(&Path,&Path),ApiError>{
    if !app.production||app.cloud_sync.is_none(){return Err(ApiError(StatusCode::SERVICE_UNAVAILABLE,"Облачная синхронизация отключена"))}
    let (key,cache)=app.cloud.as_ref().ok_or_else(denied)?;
    Ok((key,cache.parent().ok_or_else(denied)?))
}
fn selected(c:&Connection,id:&str)->Result<bool>{
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM yandex_visible WHERE cloud_id=?1) AND NOT EXISTS(SELECT 1 FROM device_links WHERE cloud_id=?1 OR (target_kind='yandex' AND target_id=?1))",[id],|r|r.get(0))?)
}
fn permitted(c:&Connection,id:&str)->Result<bool>{
    let exists:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='yandex_control_allowed')",[],|r|r.get(0))?;
    Ok(exists&&c.query_row("SELECT EXISTS(SELECT 1 FROM yandex_control_allowed WHERE cloud_id=?1)",[id],|r|r.get::<_,bool>(0))?)
}
fn id_valid(id:&str)->bool{!id.is_empty()&&id.len()<=128&&id.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))}
fn account(app:&App,c:&Connection,h:&HeaderMap,mobile:bool)->std::result::Result<PublicAccount,ApiError>{
    let u=if mobile{let t=token(h)?;app.sessions.principal(c,&t).map_err(internal)?.ok_or_else(unauthorized)?}else{super::principal(app,c,h)?.ok_or_else(super::unauth)?};
    if !u.owner{return Err(denied())}Ok(u)
}
async fn call(app:Shared,h:HeaderMap,mobile:bool,f:impl FnOnce(&App,&Connection,&PublicAccount)->ApiResult+Send+'static)->ApiResult{
    if mobile{post_header(&h)?;}
    work(app,move|app,db|{let u=account(app,db.connection(),&h,mobile)?;f(app,db.connection(),&u)}).await
}
fn start(app:&App,_:&Connection,_:&PublicAccount)->ApiResult{
    if !app.admin_write||!app.writes_allowed(){return Err(denied())}
    let (key,dir)=config(app)?;Ok(Json(yandex::authorize_start(key,dir).map_err(|_|failed())?))
}
fn finish(app:&App,c:&Connection,_:&PublicAccount)->ApiResult{
    if !app.admin_write||!app.writes_allowed(){return Err(denied())}
    let (key,dir)=config(app)?;Ok(Json(yandex::authorize_finish(key,dir,c).map_err(|_|failed())?))
}
fn inspect(app:&App,c:&Connection,u:&PublicAccount,b:Device)->ApiResult{
    let (key,dir)=config(app)?;if !id_valid(&b.id){return Err(bad())}
    if !selected(c,&b.id).map_err(internal)?||!Policy::load(c,&u.username).map_err(internal)?.can_view(&format!("yandex:{}",b.id)){return Err(denied())}
    let mut result=yandex::inspect(key,dir,&b.id).map_err(|_|failed())?;
    result["allowed"]=json!(permitted(c,&b.id).map_err(internal)?);Ok(Json(result))
}
fn permit(app:&App,c:&Connection,_:&PublicAccount,b:Permit)->ApiResult{
    let (key,dir)=config(app)?;if !id_valid(&b.id){return Err(bad())}
    if !app.admin_write||!app.writes_allowed(){return Err(denied())}
    if b.enabled&&(!selected(c,&b.id).map_err(internal)?||!yandex::control_scope(key,dir)){return Err(denied())}
    if b.enabled&&yandex::inspect(key,dir,&b.id).map_err(|_|failed())?["controls"].as_array().is_none_or(|v|v.is_empty()){return Err(bad())}
    let _guard=app.write_guard()?;
    let mut cache=crate::cache::Cache::open(&app.db).map_err(internal)?;
    let tx=cache.writer().transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(internal)?;
    if b.enabled&&!selected(&tx,&b.id).map_err(internal)?{return Err(denied())}
    tx.execute_batch("CREATE TABLE IF NOT EXISTS yandex_control_allowed(cloud_id TEXT PRIMARY KEY)").map_err(internal)?;
    if b.enabled{tx.execute("INSERT OR IGNORE INTO yandex_control_allowed VALUES(?1)",[&b.id])}else{tx.execute("DELETE FROM yandex_control_allowed WHERE cloud_id=?1",[&b.id])}.map_err(internal)?;
    tx.commit().map_err(internal)?;Ok(Json(json!({"allowed":b.enabled})))
}
fn action(app:&App,c:&Connection,u:&PublicAccount,b:Action)->ApiResult{
    let (key,dir)=config(app)?;
    if !id_valid(&b.id)||!matches!(b.instance.as_str(),"on"|"brightness"|"volume"|"pause"|"mute"){return Err(bad())}
    if !app.admin_write||!app.writes_allowed()||!selected(c,&b.id).map_err(internal)?||!permitted(c,&b.id).map_err(internal)?||!Policy::load(c,&u.username).map_err(internal)?.control_granted(&format!("yandex:{}",b.id)){return Err(denied())}
    let result=yandex::action(key,dir,&b.id,&b.instance,&b.expected,&b.value,||{
        if !selected(c,&b.id)?||!permitted(c,&b.id)?{anyhow::bail!("permission changed")}Ok(())
    }).map_err(|_|failed())?;
    // No raw OAuth data or provider error bodies in application logs.
    println!("{}",json!({"cloud":"yandex","event":"manual_action","instance":b.instance,"accepted":result["accepted"],"confirmed":result["confirmed"]}));
    Ok(Json(result))
}
macro_rules! handler{($w:ident,$m:ident,$f:ident,$ty:ty)=>{
 async fn $w(State(a):State<Shared>,h:HeaderMap,Json(b):Json<$ty>)->ApiResult{call(a,h,false,move|a,c,u|$f(a,c,u,b)).await}
 async fn $m(State(a):State<Shared>,h:HeaderMap,Json(b):Json<$ty>)->ApiResult{call(a,h,true,move|a,c,u|$f(a,c,u,b)).await}
}}
fn begin(a:&App,c:&Connection,u:&PublicAccount,_:super::Empty)->ApiResult{start(a,c,u)}
fn complete(a:&App,c:&Connection,u:&PublicAccount,_:super::Empty)->ApiResult{finish(a,c,u)}
handler!(w_start,m_start,begin,super::Empty);handler!(w_finish,m_finish,complete,super::Empty);
handler!(w_inspect,m_inspect,inspect,Device);handler!(w_permit,m_permit,permit,Permit);handler!(w_action,m_action,action,Action);
pub(in crate::http) fn web_routes()->Router<Shared>{
 Router::new().route("/api/yandex/authorize/start",post(w_start)).route("/api/yandex/authorize/finish",post(w_finish)).route("/api/yandex/device",post(w_inspect)).route("/api/yandex/permit",post(w_permit)).route("/api/yandex/action",post(w_action))
}
pub(in crate::http) fn mobile_routes()->Router<Shared>{
 Router::new().route("/api/v1/yandex/authorize/start",post(m_start)).route("/api/v1/yandex/authorize/finish",post(m_finish)).route("/api/v1/yandex/device",post(m_inspect)).route("/api/v1/yandex/permit",post(m_permit)).route("/api/v1/yandex/action",post(m_action))
}
