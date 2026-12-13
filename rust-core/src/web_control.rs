//! Authorized single and bounded bulk relay operations.
use super::*;
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
pub(super) struct WifiSwitch{dp:String,expected:bool,value:bool}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
pub(super) struct ZigSwitch{cid:String,expected:bool,value:bool}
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
        let valid=||Ok(app.sessions.principal_from(db.connection(),&token,Audience::Web,home_peer(&h))?.is_some_and(|p|p==u));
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
pub(super) async fn wifi_switch(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(id):axum::extract::Path<String>,Json(b):Json<WifiSwitch>)->ApiResult{web_command(app,h,format!("wifi:{id}"),b.dp,b.expected,b.value).await}
pub(super) async fn zig_switch(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(id):axum::extract::Path<String>,Json(b):Json<ZigSwitch>)->ApiResult{web_command(app,h,format!("zigbee:{id}/{}",b.cid),"1".into(),b.expected,b.value).await}

/* Bulk relay operations are opt-in, separately from individual relay control.
 * Only exact Zigbee relay identifiers are supported; meter breakers and gates
 * cannot enter this path. Never retry or compensate an uncertain command. */
#[derive(Deserialize,Clone)]
#[serde(deny_unknown_fields)]
struct BulkItem{source:String,expected:bool}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BulkRequest{items:Vec<BulkItem>,value:bool}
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
pub(super) async fn bulk_get(State(app):State<Shared>,h:HeaderMap)->ApiResult{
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
pub(super) async fn bulk_switch(State(app):State<Shared>,h:HeaderMap,Json(b):Json<BulkRequest>)->ApiResult{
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
            let valid=||Ok(app.sessions.principal_from(db.connection(),&token,Audience::Web,home_peer(&h))?.is_some_and(|p|p==u));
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

