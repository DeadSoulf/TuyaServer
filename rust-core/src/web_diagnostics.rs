//! Explicit manual reads in the combined pilot; all hardware I/O serialized.
use super::*;
use crate::{cache::{Cache,Identity,Observation},control::Network,vault::Vault,tuya_tcp::{read_sample,read_gateway}};
use rusqlite::params;
use std::{net::Ipv4Addr,path::PathBuf,sync::Arc};
pub(in crate::http) struct Diagnostics{pub key:PathBuf,pub networks:Vec<Network>,pub serial:Arc<crate::controller_lock::Controller>}
#[derive(Clone,Copy)]enum Mode{Status,Preflight,Factory,Child}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Child{cid:String}
fn bad()->ApiError{ApiError(StatusCode::BAD_REQUEST,"Некорректное устройство")}
fn unavailable()->ApiError{ApiError(StatusCode::BAD_GATEWAY,"Нет подтверждённого ответа устройства")}
fn busy()->ApiError{ApiError(StatusCode::CONFLICT,"Контроллер занят; повторите чтение")}
use crate::scene_values::bounded;
fn diagnostic_kind(cat:&str,product:&str)->Option<&'static str>{
    match (cat,product){
        ("wxkg","tzvbimpq")=>Some("scene2"),("wxkg","sj7jbgks")=>Some("scene3"),
        ("sj","rzeSU2h9uoklxEwq")=>Some("water"),("ywbj","up3pngle")=>Some("smoke"),_=>None
    }
}
const DIAGNOSTIC_PROFILES:&str="((n.category='wxkg' AND n.product IN ('tzvbimpq','sj7jbgks')) OR (n.category='sj' AND n.product='rzeSU2h9uoklxEwq') OR (n.category='ywbj' AND n.product='up3pngle'))";
#[derive(Clone,Deserialize,serde::Serialize,PartialEq,Debug)]
#[serde(deny_unknown_fields)]
struct CaptureTest{event:String,button:Option<u8>}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct CaptureRequest{cid:Option<String>,test:Option<CaptureTest>}
fn test_valid(kind:&str,test:&CaptureTest)->bool{
    match kind{
        "smoke"=>test.button.is_none()&&matches!(test.event.as_str(),"self_test"|"idle"),
        "water"=>test.button.is_none()&&matches!(test.event.as_str(),"wet"|"dry"),
        "scene2"|"scene3"=>test.button.is_some_and(|b|b>=1&&b<=if kind=="scene2"{2}else{3})&&matches!(test.event.as_str(),"click"|"double_click"|"long_press"),
        _=>false
    }
}
fn capture_metadata(kind:&str,test:Option<&CaptureTest>,capture_id:i64,report_count:usize)->Value{
    json!({"diagnostic_kind":kind,"operator_expected":test,"capture_id":capture_id,"report_count":report_count,"decoded":false})
}
fn expected_from_metadata(kind:&str,v:&Value)->Option<CaptureTest>{
    let t:CaptureTest=serde_json::from_value(v["operator_expected"].clone()).ok()?;
    (v["diagnostic_kind"]==kind&&test_valid(kind,&t)).then_some(t)
}
fn record_scene(c:&Connection,gw:&str,cid:&str,dp:&Value)->Result<()>{
    let old:Option<String>=c.query_row("SELECT values_json FROM zigbee_observations WHERE gateway_id=?1 AND cid=?2 AND kind IN ('baseline','changed','unchanged') ORDER BY id DESC LIMIT 1",params![gw,cid],|r|r.get(0)).optional()?;
    let prior=old.as_ref().map(|s|serde_json::from_str::<Value>(s)).transpose()?.unwrap_or(json!({}));
    let mut changes=serde_json::Map::new();
    for (k,v) in dp.as_object().into_iter().flatten(){if prior.get(k)!=Some(v){changes.insert(k.clone(),json!({"previous":prior.get(k),"current":v,"previous_known":prior.get(k).is_some()}));}}
    let kind=if old.is_none(){"baseline"}else if changes.is_empty(){"unchanged"}else{"changed"};
    c.execute("INSERT INTO zigbee_observations(gateway_id,cid,ts,values_json,changes_json,kind) VALUES(?1,?2,unixepoch(),?3,?4,?5)",params![gw,cid,dp.to_string(),Value::Object(changes).to_string(),kind])?;
    c.execute("DELETE FROM zigbee_observations WHERE kind<>'auto_report' AND id<(SELECT id FROM zigbee_observations WHERE kind<>'auto_report' ORDER BY id DESC LIMIT 1 OFFSET 999)",[])?;Ok(())
}
fn scene_update(cache:&mut Cache,id:&Identity,cid:&str,category:&str,product:&str,dp:Option<&Value>)->Result<bool>{
    let tx=cache.writer().transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let matched:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND address=?2 AND version=?3 AND local_key=?4 AND category='wg2' AND COALESCE(model,'')=?5 AND COALESCE(product,'')=?6)",params![id.did,id.address,id.version,id.encrypted,id.model,id.product],|r|r.get(0))?;
    if !matched||diagnostic_kind(category,product).is_none(){return Ok(false)}
    let n=if let Some(dp)=dp{
        let n=tx.execute("UPDATE zigbee_nodes SET dps=?5,read_at=CURRENT_TIMESTAMP,read_result='ok' WHERE gateway_id=?1 AND cid=?2 AND category=?3 AND product=?4",params![id.did,cid,category,product,dp.to_string()])?;
        if n==1{record_scene(&tx,id.did,cid,dp)?}n
    }else{tx.execute("UPDATE zigbee_nodes SET read_result='no_reply' WHERE gateway_id=?1 AND cid=?2 AND category=?3 AND product=?4",params![id.did,cid,category,product])?};
    tx.commit()?;Ok(n==1)
}
fn number(dp:&Value,key:&str,label:&str,group:&str,lo:i64,hi:i64,unit:&str,scale:i64,safety:bool)->Option<Value>{
    let v=dp[key].as_i64().filter(|x|(lo..=hi).contains(x))?;
    Some(json!({"dp":key,"group":group,"label":label,"kind":"number","minimum":lo,"maximum":hi,"unit":unit,"scale":scale,"safety":safety,"value":v,"read_only":true}))
}
fn option(dp:&Value,key:&str,label:&str,group:&str,options:Value,safety:bool)->Option<Value>{
    let v=dp.get(key)?;
    if !options.as_array()?.iter().any(|o|o.get(0)==Some(v)){return None}
    Some(json!({"dp":key,"group":group,"label":label,"kind":"enum","options":options,"safety":safety,"value":v,"read_only":true}))
}
fn factory(dp:&Value)->Value{
    let mut f=vec![];
    for (k,l,g,lo,hi,u,s,safe) in [
        ("114","Порог тока","Защита",1,50,"А",1,true),("115","Верхний порог напряжения","Защита",100,280,"В",1,true),
        ("116","Нижний порог напряжения","Защита",100,280,"В",1,true),("118","Порог температуры","Защита",-250,800,"°C",10,true),
        ("119","Порог мощности","Защита",5,12500,"Вт",1,true),("140","Яркость","Экран",1,5,"",1,false),
        ("137","Интервал","Передача данных",60,600,"с",1,false),("120","Порог малого остатка","Учёт энергии",10,500,"кВт·ч",1,false)
    ]{if let Some(v)=number(dp,k,l,g,lo,hi,u,s,safe){f.push(v)}}
    let modes=json!([["Closed","Отключено"],["Alarm","Уведомление"],["Trip","Отключение нагрузки"]]);
    for(k,l)in [("102","Перенапряжение"),("103","Пониженное напряжение"),("104","Сверхток"),("105","Превышение мощности"),("107","Перегрев")]{
        if let Some(v)=option(dp,k,l,"Защита",modes.clone(),true){f.push(v)}
    }
    for(k,l,g,safe)in [("141","Гашение экрана","Экран",false),("111","Активная передача","Передача данных",false),("144","Автовключение после сверхтока","Восстановление питания",true),("145","Автовключение после превышения мощности","Восстановление питания",true),("146","Автовключение после нарушения напряжения","Восстановление питания",true)]{
        if let Some(v)=option(dp,k,l,g,json!([[false,"Выключено"],[true,"Включено"]]),safe){f.push(v)}
    }
    for(k,l,g,o,safe)in [
        ("143","Ориентация","Экран",json!([["Forward","Обычная"],["Reverse","Перевёрнутая"]]),false),
        ("101","Уведомление о малом остатке","Учёт энергии",json!([["Closed","Отключено"],["Alarm","Уведомление"]]),false),
        ("142","Состояние после подачи питания","Восстановление питания",json!([["off","Выключено"],["on","Включено"],["memory","Последнее состояние"]]),true)
    ]{if let Some(v)=option(dp,k,l,g,o,safe){f.push(v)}}
    json!({"fields":f,"relay":dp["16"].as_bool(),"read_only":true})
}
async fn read(app:Shared,h:HeaderMap,did:String,cid:Option<String>,mode:Mode)->ApiResult{
    let source=if let Some(n)=&cid{format!("zigbee:{did}/{n}")}else{format!("wifi:{did}")};
    if !mobile::source_valid(&source){return Err(bad())}
    work(app,move|app,db|{
        let c=db.connection();let u=principal(app,c,&h)?.ok_or_else(unauth)?;
        let policy=Policy::load(c,&u.username).map_err(internal)?;
        if !policy.can_view(&source)||!matches!(mode,Mode::Status|Mode::Child)&&u.role!="admin"{return Err(denied())}
        let Some(diag)=&app.diagnostics else{return Err(denied())};
        let _guard=diag.serial.try_lock().map_err(|_|busy())?;
        if principal(app,c,&h)?.as_ref()!=Some(&u){return Err(denied())}
        let row:Option<(String,String,Vec<u8>,String,String,String)>=c.query_row("SELECT address,version,local_key,COALESCE(category,''),COALESCE(model,''),COALESCE(product,'') FROM devices WHERE id=?1 AND address IS NOT NULL AND local_key IS NOT NULL AND version IN ('3.4','3.5')",[&did],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).optional().map_err(internal)?;
        let Some((address,version,encrypted,category,model,product))=row else{return Err(bad())};
        let addr:Ipv4Addr=address.parse().map_err(|_|bad())?;
        if !crate::edge_transport::allowed_device_address(&diag.networks,&did,addr){return Err(denied())}
        if (matches!(mode,Mode::Child))!=(category=="wg2"){return Err(bad())}
        let relay_dp=match(model.as_str(),product.as_str(),category.as_str()){
            ("TO-Q-SY1-JWT","jdj6ccklup7btq3a",_)=>Some("1"),
            ("TO-Q-SYS-JWT","npz3qtdolailwnw3","dlq")=>Some("16"),_=>None
        };
        if matches!(mode,Mode::Preflight)&&relay_dp.is_none()||matches!(mode,Mode::Factory)&&relay_dp!=Some("16"){return Err(denied())}
        let id=Identity{did:&did,address:&address,version:&version,encrypted:&encrypted,category:&category,model:&model,product:&product};
        let child=if let Some(n)=&cid{
            let v:Option<(String,String)>=c.query_row("SELECT COALESCE(category,''),COALESCE(product,'') FROM zigbee_nodes WHERE gateway_id=?1 AND cid=?2",params![did,n],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(internal)?;
            let Some((cat,prod))=v else{return Err(bad())};
            if !matches!((cat.as_str(),prod.as_str()),("kg","LnAjU2Xj3hTvIHQ1")|("wsdcg","vtA4pDd6PLUZzXgZ"))&&diagnostic_kind(&cat,&prod).is_none(){return Err(denied())}
            if diagnostic_kind(&cat,&prod).is_some()&&u.role!="admin"{return Err(denied())}
            Some((n.as_str(),cat,prod))
        }else{None};
        let vault=Vault::open(&diag.key).map_err(internal)?;let key=vault.local_key(&encrypted).map_err(|_|unavailable())?;
        let mut cache=Cache::open(&app.db).map_err(internal)?;
        let result=read_sample(addr,&version,key,cid.as_deref());
        if let Some((n,cat,prod))=child{
            let is_diagnostic=diagnostic_kind(&cat,&prod).is_some();
            if is_diagnostic&&principal(app,c,&h)?.as_ref()!=Some(&u){return Err(denied())}
            let dp=result.ok().map(|v|if is_diagnostic{bounded(&v)}else{v}).filter(|v|if is_diagnostic{v.as_object().is_some_and(|x|!x.is_empty())}else if cat=="kg"{v["1"].is_boolean()}else{v["103"].as_i64().is_some_and(|x|(-20..=60).contains(&x))||v["101"].as_i64().is_some_and(|x|(0..=100).contains(&x))});
            let applied=if is_diagnostic{scene_update(&mut cache,&id,n,&cat,&prod,dp.as_ref()).map_err(internal)?}else{
                cache.apply(&id,match (cat.as_str(),dp.as_ref()){
                    ("kg",Some(d))=>Observation::Relay(n,d),("kg",None)=>Observation::RelayFailed(n),
                    (_,Some(d))=>Observation::Climate(n,d),(_,None)=>Observation::ClimateFailed(n)
                }).map_err(internal)?
            };
            if !applied{return Err(busy())}
            let Some(dp)=dp else{return Err(unavailable())};
            let public=if u.role!="admin"{json!({})}else if is_diagnostic{dp}else{inventory::zig_profile(&cat,&prod,&dp).1};
            return Ok(Json(json!({"dps":public})))
        }
        let dp=match result{
            Ok(v)=>{if !cache.apply(&id,Observation::Local(&v)).map_err(internal)?{return Err(busy())}v},
            Err(_)=>{cache.apply(&id,Observation::LocalFailed).map_err(internal)?;return Err(unavailable())}
        };
        match mode{
            Mode::Factory=>Ok(Json(factory(&dp))),
            Mode::Preflight=>{
                let k=relay_dp.ok_or_else(bad)?;let value=dp[k].as_bool().ok_or_else(busy)?;
                let permitted=app.pilot.as_ref().is_some_and(|p|p.can_switch(c,&u.username,&source,value).unwrap_or(false));
                Ok(Json(json!({"ready":true,"relay":value,"dp":k,"permitted":permitted,"mode":"read_only"})))
            }
            _=>{let public=if u.role=="admin"{inventory::wifi_profile(&category,&model,&product,&dp).1}else{json!({})};Ok(Json(json!({"dps":public,"connection":"online"})))}
        }
    }).await
}
async fn status(State(a):State<Shared>,h:HeaderMap,axum::extract::Path(d):axum::extract::Path<String>,Json(_):Json<Empty>)->ApiResult{read(a,h,d,None,Mode::Status).await}
async fn preflight(State(a):State<Shared>,h:HeaderMap,axum::extract::Path(d):axum::extract::Path<String>,Json(_):Json<Empty>)->ApiResult{read(a,h,d,None,Mode::Preflight).await}
async fn factory_read(State(a):State<Shared>,h:HeaderMap,axum::extract::Path(d):axum::extract::Path<String>,Json(_):Json<Empty>)->ApiResult{read(a,h,d,None,Mode::Factory).await}
/// Enumerate children already joined to an authenticated gateway. No permit-join
/// or control command, no inferred profile, and no new control grants.
pub(in crate::http) fn refresh_gateway(app:&App,c:&Connection,did:&str,authorized:impl Fn()->std::result::Result<bool,ApiError>)->ApiResult{
    if !mobile::source_valid(&format!("wifi:{did}")){return Err(bad())}
    let Some(diag)=&app.diagnostics else{return Err(denied())};
    let _guard=diag.serial.try_lock().map_err(|_|busy())?;
    if !authorized()?{return Err(denied())}
    let row:Option<(String,String,Vec<u8>,String,String)>=c.query_row("SELECT address,version,local_key,COALESCE(model,''),COALESCE(product,'') FROM devices WHERE id=?1 AND category='wg2' AND address IS NOT NULL AND local_key IS NOT NULL AND version IN ('3.4','3.5')",[did],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional().map_err(internal)?;
    let Some((address,version,encrypted,model,product))=row else{return Err(bad())};
    let addr:Ipv4Addr=address.parse().map_err(|_|bad())?;
    if !crate::edge_transport::allowed_device_address(&diag.networks,&did,addr){return Err(denied())}
    let identity=Identity{did,address:&address,version:&version,encrypted:&encrypted,category:"wg2",model:&model,product:&product};
    let key=Vault::open(&diag.key).map_err(internal)?.local_key(&encrypted).map_err(|_|unavailable())?;
    let result=read_gateway(addr,&version,key);
    if !authorized()?{return Err(denied())}
    let mut cache=Cache::open(&app.db).map_err(internal)?;
    match result{
        Ok(nodes)=>{
            if !cache.apply(&identity,Observation::Gateway(&nodes)).map_err(internal)?{return Err(busy())}
            Ok(Json(json!({"found":nodes.len(),"online":nodes.values().filter(|v|**v).count(),"pairing_enabled":false,"profile_inferred":false})))
        },
        Err(_)=>{cache.apply(&identity,Observation::GatewayFailed).map_err(internal)?;Err(unavailable())}
    }
}
async fn gateway(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(did):axum::extract::Path<String>,Json(_):Json<Empty>)->ApiResult{
    work(app,move|app,db|{
        let c=db.connection();let u=principal(app,c,&h)?.ok_or_else(unauth)?;
        if u.role!="admin"{return Err(denied())}
        refresh_gateway(app,c,&did,||Ok(principal(app,c,&h)?.as_ref()==Some(&u)))
    }).await
}
async fn child(State(a):State<Shared>,h:HeaderMap,axum::extract::Path(d):axum::extract::Path<String>,Json(b):Json<Child>)->ApiResult{read(a,h,d,Some(b.cid),Mode::Child).await}
async fn observations(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=principal(app,&tx,&h)?.ok_or_else(unauth)?;if u.role!="admin"{return Err(denied())}
        let mut q=tx.prepare(&format!("SELECT n.gateway_id,n.cid,COALESCE(NULLIF(l.alias,''),NULLIF(n.name,''),n.cid),n.model,n.read_at,n.read_result,n.dps,n.category,n.product FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id LEFT JOIN device_labels l ON l.source='zigbee:'||n.gateway_id||'/'||n.cid WHERE d.category='wg2' AND {DIAGNOSTIC_PROFILES} ORDER BY n.category,n.name,n.cid")).map_err(internal)?;
        let nodes=q.query_map([],|r|Ok(json!({"gateway_id":r.get::<_,String>(0)?,"cid":r.get::<_,String>(1)?,"name":r.get::<_,String>(2)?,"model":r.get::<_,Option<String>>(3)?,"read_at":r.get::<_,Option<String>>(4)?,"read_result":r.get::<_,Option<String>>(5)?,"dps":bounded(&serde_json::from_str(&r.get::<_,Option<String>>(6)?.unwrap_or_default()).unwrap_or(Value::Null)),"diagnostic_kind":diagnostic_kind(&r.get::<_,String>(7)?,&r.get::<_,String>(8)?),"product":r.get::<_,String>(8)?}))).map_err(internal)?.collect::<rusqlite::Result<Vec<_>>>().map_err(internal)?;drop(q);
        let mut q=tx.prepare("SELECT * FROM (SELECT id,ts,gateway_id,cid,kind,values_json,changes_json FROM zigbee_observations WHERE kind<>'auto_report' ORDER BY id DESC LIMIT 75) UNION ALL SELECT * FROM (SELECT id,ts,gateway_id,cid,kind,values_json,changes_json FROM zigbee_observations WHERE kind='auto_report' ORDER BY id DESC LIMIT 25) ORDER BY id DESC").map_err(internal)?;
        let rows=q.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,String>(5)?,r.get::<_,String>(6)?))).map_err(internal)?.collect::<rusqlite::Result<Vec<_>>>().map_err(internal)?;drop(q);
        let mut out=vec![];
        let mut samples=std::collections::BTreeMap::<(String,String),Vec<(i64,String,Value)>>::new();
        for(id,ts,g,cid,kind,v,ch)in rows{
            let Some(n)=nodes.iter().find(|n|n["gateway_id"]==g&&n["cid"]==cid)else{continue};
            let values=bounded(&serde_json::from_str(&v).unwrap_or(Value::Null));
            let changes:Value=serde_json::from_str(&ch).unwrap_or(Value::Null);
            let mut safe=serde_json::Map::new();
            for(k,v)in changes.as_object().into_iter().flatten(){
                if values.get(k).is_some(){let prior=bounded(&json!({(k):v["previous"]}));let current=values[k].clone();safe.insert(k.clone(),json!({"previous":prior.get(k),"current":current,"previous_known":v["previous_known"].as_bool().unwrap_or(false)}));}
            }
            let expected=if matches!(kind.as_str(),"push_report"|"capture_empty"){expected_from_metadata(n["diagnostic_kind"].as_str().unwrap_or(""),&changes)}else{None};
            let capture_id=changes["capture_id"].as_i64().filter(|x|*x>0);
            if kind=="push_report"&&changes["report_count"]==1{
                if let (Some(capture),Some(test))=(capture_id,&expected){
                    let label=if let Some(button)=test.button{format!("{button}:{}",test.event)}else{test.event.clone()};
                    samples.entry((g,cid)).or_default().push((capture,label,values.clone()));
                }
            }
            out.push(json!({"id":id,"ts":ts,"name":n["name"],"kind":kind,"diagnostic_kind":n["diagnostic_kind"],"values":values,"changes":safe,"operator_expected":expected,"capture_id":capture_id,"decoded":false}));
        }
        let candidates=nodes.iter().filter_map(|n|{
            let key=(n["gateway_id"].as_str()?.to_owned(),n["cid"].as_str()?.to_owned());
            let values=crate::scene_values::candidates(samples.get(&key)?);
            (!values.is_empty()).then(||json!({"name":n["name"],"diagnostic_kind":n["diagnostic_kind"],"codes":values}))
        }).collect::<Vec<_>>();
        tx.commit().map_err(internal)?;
        Ok(Json(json!({"nodes":nodes,"candidates":candidates,"observations":out,"mode":"read_and_diagnostic_reports","push_events_verified":false,"capture_enabled":app.diagnostics.is_some()&&std::env::var("TUYA_RUST_SCENE_CAPTURE").as_deref()==Ok("1"),"auto_reports_enabled":app.live_since.is_some()&&std::env::var("TUYA_RUST_ZIGBEE_REPORTS").as_deref()==Ok("1")})))
    }).await
}
async fn capture(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(did):axum::extract::Path<String>,Json(b):Json<CaptureRequest>)->ApiResult{
    if !mobile::source_valid(&format!("wifi:{did}")){return Err(bad())}
    work(app,move|app,db|{
        let c=db.connection();let u=principal(app,c,&h)?.ok_or_else(unauth)?;
        if u.role!="admin"||std::env::var("TUYA_RUST_SCENE_CAPTURE").as_deref()!=Ok("1"){return Err(denied())}
        let Some(diag)=&app.diagnostics else{return Err(denied())};
        let _guard=diag.serial.try_lock().map_err(|_|busy())?;
        let row:Option<(String,String,Vec<u8>)>=c.query_row("SELECT address,version,local_key FROM devices WHERE id=?1 AND category='wg2' AND address IS NOT NULL AND version IN ('3.4','3.5') AND local_key IS NOT NULL",[&did],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(internal)?;
        let Some((address,version,encrypted))=row else{return Err(bad())};
        let addr:Ipv4Addr=address.parse().map_err(|_|bad())?;
        if !crate::edge_transport::allowed_device_address(&diag.networks,&did,addr){return Err(denied())}
        let mut q=c.prepare(&format!("SELECT n.cid,n.category,n.product FROM zigbee_nodes n WHERE n.gateway_id=?1 AND {DIAGNOSTIC_PROFILES}")).map_err(internal)?;
        let inventory=q.query_map([&did],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).map_err(internal)?.collect::<rusqlite::Result<Vec<_>>>().map_err(internal)?;
        let selected:std::collections::BTreeMap<_,_>=inventory.into_iter().filter(|(cid,cat,_)|b.cid.as_ref().map_or(cat=="wxkg",|chosen|cid==chosen)).map(|(cid,cat,prod)|(cid,(cat,prod))).collect();
        if selected.is_empty()||selected.len()>1000||b.test.is_some()&&b.cid.is_none(){return Err(bad())}
        if let Some(test)=&b.test{
            let Some((cat,prod))=b.cid.as_ref().and_then(|cid|selected.get(cid))else{return Err(bad())};
            if !diagnostic_kind(cat,prod).is_some_and(|kind|test_valid(kind,test)){return Err(bad())}
        }
        let known=selected.keys().cloned().collect::<std::collections::BTreeSet<_>>();
        let key=Vault::open(&diag.key).map_err(internal)?.local_key(&encrypted).map_err(|_|unavailable())?;
        let reports=crate::tuya_tcp::capture_scene(addr,&version,key,&did,&known).map_err(|_|unavailable())?;
        let mut cache=Cache::open(&app.db).map_err(internal)?;
        let tx=cache.writer().transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(internal)?;
        if principal(app,&tx,&h)?.as_ref()!=Some(&u){return Err(denied())}
        let current:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND address=?2 AND version=?3 AND local_key=?4 AND category='wg2')",params![did,address,version,encrypted],|r|r.get(0)).map_err(internal)?;
        if !current{return Err(busy())}
        let capture_id:i64=tx.query_row("SELECT COALESCE(MAX(id),0)+1 FROM zigbee_observations",[],|r|r.get(0)).map_err(internal)?;
        let insert=|cid:&str,ts:i64,values:&Value,record_kind:&str|->std::result::Result<(),ApiError>{
            let Some((cat,prod))=selected.get(cid)else{return Err(busy())};
            let kind=diagnostic_kind(cat,prod).ok_or_else(busy)?;
            let count=tx.execute("INSERT INTO zigbee_observations(gateway_id,cid,ts,values_json,changes_json,kind) SELECT ?1,?2,?3,?4,?5,?6 WHERE EXISTS(SELECT 1 FROM zigbee_nodes WHERE gateway_id=?1 AND cid=?2 AND category=?7 AND product=?8)",params![did,cid,ts,values.to_string(),capture_metadata(kind,b.test.as_ref(),capture_id,reports.len()).to_string(),record_kind,cat,prod]).map_err(internal)?;
            if count!=1{return Err(busy())}Ok(())
        };
        for r in &reports{insert(r["cid"].as_str().ok_or_else(busy)?,r["ts"].as_i64().ok_or_else(busy)?,&r["values"],"push_report")?;}
        if reports.is_empty(){if let Some(cid)=&b.cid{insert(cid,jiff::Timestamp::now().as_second(),&json!({}),"capture_empty")?;}}
        tx.execute("DELETE FROM zigbee_observations WHERE kind<>'auto_report' AND id<(SELECT id FROM zigbee_observations WHERE kind<>'auto_report' ORDER BY id DESC LIMIT 1 OFFSET 999)",[]).map_err(internal)?;
        tx.commit().map_err(internal)?;
        Ok(Json(json!({"reports":reports,"push_events_verified":false,"commands_sent":0})))
    }).await
}
pub(super) fn routes()->Router<Shared>{
    Router::new().route("/api/devices/{did}/status",post(status)).route("/api/devices/{did}/preflight",post(preflight)).route("/api/devices/{did}/factory-settings/read",post(factory_read)).route("/api/zigbee/{did}/scan",post(gateway)).route("/api/zigbee/{did}/read",post(child)).route("/api/zigbee-observations",get(observations)).route("/api/zigbee/{did}/capture-scenes",post(capture))
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn diagnostic_profiles_and_operator_expectation_are_strict(){
        for (cat,prod,kind) in [("wxkg","tzvbimpq","scene2"),("wxkg","sj7jbgks","scene3"),("sj","rzeSU2h9uoklxEwq","water"),("ywbj","up3pngle","smoke")]{assert_eq!(diagnostic_kind(cat,prod),Some(kind));}
        assert_eq!(diagnostic_kind("sj","unknown"),None);
        assert_eq!(diagnostic_kind("wxkg","up3pngle"),None);
        let t=CaptureTest{event:"click".into(),button:Some(3)};
        assert!(!test_valid("scene2",&t));assert!(test_valid("scene3",&t));assert!(!test_valid("smoke",&t));
        let metadata=capture_metadata("scene3",Some(&t),1,1);assert_eq!(metadata["decoded"],false);
        assert_eq!(expected_from_metadata("scene3",&metadata),Some(t));assert!(expected_from_metadata("scene2",&metadata).is_none());
        assert!(test_valid("water",&CaptureTest{event:"wet".into(),button:None}));
        assert!(test_valid("smoke",&CaptureTest{event:"self_test".into(),button:None}));
        assert!(!test_valid("smoke",&CaptureTest{event:"alarm".into(),button:None}));
        assert!(!test_valid("water",&CaptureTest{event:"dry".into(),button:Some(1)}));
        assert!(serde_json::from_value::<CaptureRequest>(json!({"cid":"n","test":{"event":"click","button":1,"decoded":true}})).is_err());
    }
    #[test]fn factory_filters_secrets_and_wrong_types(){
        let v=factory(&json!({"106":"secret","114":25,"115":true,"140":6,"141":false,"16":false}));
        assert_eq!(v["fields"].as_array().unwrap().len(),2);assert!(!v.to_string().contains("secret"));assert_eq!(v["relay"],false);
    }
    #[test]fn scene_observations_keep_types_without_inference(){
        let c=Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE zigbee_observations(id INTEGER PRIMARY KEY,gateway_id TEXT,cid TEXT,ts INTEGER,values_json TEXT,changes_json TEXT,kind TEXT)").unwrap();
        for v in [json!({"1":true}),json!({"1":true}),json!({"1":1})]{record_scene(&c,"g","n",&v).unwrap()}
        let kinds:Vec<String>=c.prepare("SELECT kind FROM zigbee_observations ORDER BY id").unwrap().query_map([],|r|r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(kinds,["baseline","unchanged","changed"]);
        assert_eq!(bounded(&json!({"x":"secret","1":{"x":1},"2":false})),json!({"2":false}));
    }
}
