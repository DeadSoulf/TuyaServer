//! Mobile v1 fixed projections and calendar consumption on the isolated preview.
use super::*;
#[path="mobile_manage.rs"]mod manage;
use crate::{access::Policy,auth::PublicAccount};
use rusqlite::{Connection,OptionalExtension,params,TransactionBehavior};
use std::path::Path;
fn principal(app:&App,c:&Connection,t:&str)->std::result::Result<PublicAccount,ApiError>{
    app.sessions.principal(c,t).map_err(internal)?.ok_or_else(unauthorized)
}
pub(in crate::http) fn cloud(app:&App,c:&Connection,user:&str)->Option<Value>{
    let (key,path)=app.cloud.as_ref()?;
    let vault=crate::vault::Vault::open(key).ok()?;
    crate::cloud_cache::inventory_in(c,&vault,path,user).ok()
}
fn descriptor(d:&Value,zig:bool,can:bool)->Value{
    let metrics:Vec<_>=d["profile"]["metrics"].as_array().into_iter().flatten().filter(|m|m["value"].as_f64().is_some_and(f64::is_finite)).map(|m|json!({"id":m["dp"],"label":m["label"],"unit":m["unit"],"value":m["value"]})).collect();
    let relay=if zig&&d["profile"]["kind"]=="relay"{d["dps"]["1"].as_bool()}else{d["profile"]["relay"].as_bool()};
    let gateway=!zig&&d["profile"]["kind"]=="gateway";
    let online=if gateway{Some(d["profile"]["fresh"]==true)}else if zig{d["online"].as_i64().map(|v|v==1)}else{Some(d["connection"]=="online")};
    let reason=if can&&relay.is_some(){"available"}else{
        match d[if zig{"relay_control"}else{"pilot"}]["reason"].as_str(){
            Some("available")=>"disabled",
            Some(v)=>v,
            None=>"unsupported_profile",
        }
    };
    json!({"driver":d["profile"]["driver"],"id":d["source_key"],"name":d["display_name"],"location":d["display_location"],"model":d["model"],"category":d["category"],"kind":d["profile"]["kind"],"transport":if zig{"zigbee"}else{"wifi"},"online":online,"fresh":d["profile"]["fresh"],"updated_at":if gateway{&d["gateway_status"]["checked_at"]}else if zig{&d["read_at"]}else{&d["checked_at"]},"metrics":metrics,"relay":relay,"alarm_state":if zig&&matches!(d["profile"]["kind"].as_str(),Some("smoke"|"water")){Some("unverified")}else{None},"actions":{"switch":can&&relay.is_some(),"switch_reason":reason}})
}
fn tz_name(c:&Connection)->Result<String>{Ok(c.query_row("SELECT name FROM system_timezone WHERE id=1",[],|r|r.get(0)).optional()?.unwrap_or_else(||"UTC".into()))}
pub(in crate::http) fn boundaries(zone:&str,end:i64)->Result<[i64;3]>{
    let tz=jiff::tz::TimeZone::get(zone)?;
    let now=jiff::Timestamp::from_second(end)?.to_zoned_datetime(tz.clone());
    let date=now.date();
    let mut result=[0;3];
    for (i,d) in [date,jiff::civil::Date::new(date.year(),date.month(),1)?,jiff::civil::Date::new(date.year(),1,1)?].into_iter().enumerate(){
        result[i]=tz.to_zoned_datetime(d.at(0,0,0,0))?.timestamp().as_second();
        if result[i]>end{anyhow::bail!("calendar boundary after current time")}
    }
    Ok(result)
}
pub(super) fn consumption_in(c:&Connection,p:&Policy,end:i64)->std::result::Result<Value,ApiError>{
    let zone=tz_name(c).map_err(internal)?;
    let starts=boundaries(&zone,end).map_err(internal)?;
    let catalog=web::inventory::energy(c,p)?;
    let devices=catalog["devices"].as_array().expect("catalog");
    let ids=json!(devices.iter().filter_map(|d|d["id"].as_str()).collect::<Vec<_>>()).to_string();
    // Only ACL-approved meter IDs reach the SQL query. Fixed number of queries
    // independent of the number of meters, preserving exact interval semantics.
    let mut totals=std::collections::BTreeMap::new();
    let mut q=c.prepare("SELECT e.device_id,SUM(e.value),COALESCE(SUM(e.span_s),0),COUNT(*) FROM json_each(?1) a JOIN energy_samples e ON e.device_id=a.value WHERE e.metric='usage' AND e.ts>=?2 AND e.ts<=?3 AND e.span_s>=0 AND e.ts-e.span_s>=?2 GROUP BY e.device_id").map_err(internal)?;
    for (i,start) in starts.iter().enumerate(){
        let rows=q.query_map(params![ids,start,end],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<f64>>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?))).map_err(internal)?;
        for row in rows{let(id,sum,seconds,count)=row.map_err(internal)?;totals.insert((id,i),(sum,seconds,count));}
    }
    let mut out=vec![];
    for d in devices{
        let id=d["id"].as_str().unwrap_or("");
        let mut periods=json!({});
        for (i,(k,start)) in ["today","month","year"].into_iter().zip(starts).enumerate(){
            let (sum,seconds,count)=totals.get(&(id.to_owned(),i)).copied().unwrap_or((None,0,0));
            periods[k]=json!({"kwh":sum,"covered_seconds":seconds,"count":count,"elapsed_seconds":end-start});
        }
        out.push(json!({"id":id,"name":d["name"],"kind":d["kind"],"method":d["method"],"periods":periods}));
    }
    Ok(json!({"timezone":zone,"devices":out}))
}
// A single current tariff applied to confirmed consumption, not a bill or
// historical tariff reconstruction. Never sum parent and child meters.
pub(super) fn cost_in(c:&Connection,p:&Policy,user:&str,end:i64)->std::result::Result<Value,ApiError>{
    let config=web::settings::saved_tariff(c,user).map_err(internal)?;
    let tariff=config.value;let currency=&config.currency;
    let mut data=consumption_in(c,p,end)?;
    let root:Option<String>=c.query_row("SELECT root_id FROM energy_topology WHERE id=1",[],|r|r.get(0)).optional().map_err(internal)?.flatten();
    let root=root.filter(|id|p.can_view(&format!("wifi:{id}"))&&data["devices"].as_array().is_some_and(|a|a.iter().any(|d|d["id"]==*id)));
    let zone=data["timezone"].as_str().unwrap_or("UTC");
    let starts=boundaries(zone,end).map_err(internal)?;
    let schedule=config.dual.as_ref().map(|d|crate::tariff::Schedule::new(zone,d,starts[2],end)).transpose().map_err(internal)?;
    let mut splits=std::collections::BTreeMap::<String,([f64;3],[f64;3],[bool;3])>::new();
    if let Some(schedule)=&schedule{
        let ids=json!(data["devices"].as_array().expect("catalog").iter().filter_map(|d|d["id"].as_str()).collect::<Vec<_>>()).to_string();
        let mut q=c.prepare("SELECT e.device_id,e.ts,e.value,e.span_s FROM json_each(?1) a JOIN energy_samples e ON e.device_id=a.value WHERE e.metric='usage' AND e.ts>=?2 AND e.ts<=?3 AND e.span_s>=0 AND e.ts-e.span_s>=?2 ORDER BY e.device_id,e.ts").map_err(internal)?;
        let mut rows=q.query(params![ids,starts[2],end]).map_err(internal)?;
        while let Some(r)=rows.next().map_err(internal)?{
            let id:String=r.get(0).map_err(internal)?;let ts:i64=r.get(1).map_err(internal)?;let value:f64=r.get(2).map_err(internal)?;let span:i64=r.get(3).map_err(internal)?;
            let (day,night,valid)=splits.entry(id).or_insert(([0.;3],[0.;3],[true;3]));
            let from=ts.saturating_sub(span);
            let split=if (1..=900).contains(&span)&&value.is_finite()&&value>=0.{schedule.day_seconds(from,ts).map(|n|value*n as f64/span as f64)}else{None};
            for i in 0..3{if from>=starts[i]{
                if let Some(v)=split{day[i]+=v;night[i]+=value-v;}else{valid[i]=false;}
            }}
        }
    }
    for d in data["devices"].as_array_mut().expect("catalog"){
        let (day,night,valid)=splits.remove(d["id"].as_str().unwrap_or("")).unwrap_or(([0.;3],[0.;3],[true;3]));
        for (i,k) in ["today","month","year"].into_iter().enumerate(){
            let period=&mut d["periods"][k];
            let kwh=period["kwh"].as_f64().filter(|x|x.is_finite()&&*x>=0.&&period["count"].as_i64().unwrap_or(0)>0);
            let cost=if let Some(dual)=&config.dual{
                let ok=valid[i]&&kwh.is_some_and(|k|(day[i]+night[i]-k).abs()<=1e-8*(1.+k.abs()));
                period["day_kwh"]=json!(ok.then_some(day[i]));period["night_kwh"]=json!(ok.then_some(night[i]));
                period["day_cost"]=json!(ok.then_some(day[i]*dual.day_rate));period["night_cost"]=json!(ok.then_some(night[i]*dual.night_rate));
                ok.then_some(day[i]*dual.day_rate+night[i]*dual.night_rate)
            }else{kwh.zip(tariff).map(|(a,b)|a*b)}.filter(|x|x.is_finite());
            let elapsed=period["elapsed_seconds"].as_i64().unwrap_or(0);
            let covered=period["covered_seconds"].as_i64().unwrap_or(0);
            period["estimated_cost"]=json!(cost);
            period["coverage_percent"]=if elapsed>0&&(0..=elapsed).contains(&covered){json!(100.*covered as f64/elapsed as f64)}else{Value::Null};
        }
    }
    data["tariff"]=json!(tariff);data["currency"]=json!(currency);data["tariff_config"]=json!(config);data["tariff_allocation"]=json!("proportional_interval");data["root_id"]=json!(root);data["estimate_only"]=json!(true);
    Ok(data)
}
fn now()->Result<i64>{Ok(i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs())?)}
pub(super) fn climate_in(app:&App,c:&Connection,p:&Policy,user:&str)->std::result::Result<Value,ApiError>{
    let mut local=web::inventory::climate(c,p)?;
    if let Some((key,path))=&app.cloud{
        if let Ok(vault)=crate::vault::Vault::open(key){
            if let Ok(cloud)=crate::cloud_cache::climate_catalog(c,&vault,path,user){
                local["devices"].as_array_mut().expect("catalog").extend(cloud);
            }
        }
    }
    Ok(local)
}
pub(super) fn history_in(app:&App,c:&Connection,user:&str,domain:Domain,id:&str,metric:&str,period:&str)->Result<Outcome>{
    if matches!(domain,Domain::Climate)&&id.starts_with("yandex:"){
        if !Policy::load(c,user)?.can_view(id){return Ok(Outcome::Denied)}
        if let Some((key,path))=&app.cloud{
            let vault=crate::vault::Vault::open(key)?;
            let devices=crate::cloud_cache::climate_catalog(c,&vault,path,user)?;
            if let Some(d)=devices.iter().find(|d|d["id"]==id){
                return crate::history::cloud_history(c,user,id,metric,period,d["name"].as_str().unwrap_or("Датчик"))
            }
        }
        return Ok(Outcome::Invalid("Облачный датчик недоступен"))
    }
    crate::history::history_in(c,user,domain,id,metric,period)
}
// Keep the sensor identities, measurements and freshness identical in both clients.
pub(super) fn plan_devices(app:&App,tx:&Connection,policy:&Policy,u:&PublicAccount,actions:bool)
    ->std::result::Result<(Vec<Value>,bool),ApiError>{
    let wifi=web::live_wifi(app,tx,policy,&u.username)?;
    let zig=web::live_zigbee(app,tx,policy,&u.username)?;
    let mut devices=vec![];
    for (rows,child) in [(wifi.as_array().expect("wifi"),false),(zig["nodes"].as_array().expect("zigbee"),true)]{
        for d in rows{
            let source=d["source_key"].as_str().unwrap_or("");
            let relay=if child{d["dps"]["1"].as_bool()}else{d["profile"]["relay"].as_bool()};
            let permitted=if let (Some(pilot),Some(expected))=(&app.pilot,relay){
                actions&&pilot.mobile_enabled()&&(app.live_since.is_none()||d["profile"]["fresh"]==true)&&pilot.can_switch(tx,&u.username,source,expected).map_err(internal)?
            }else{false};
            devices.push(descriptor(d,child,permitted));
        }
    }
    let cloud=cloud(app,tx,&u.username);let available=cloud.is_some();
    if let Some(v)=cloud{if let Some(items)=v["devices"].as_array(){devices.extend(items.iter().cloned())}}
    devices.extend(crate::modules::esphome_devices(tx,u.role=="admin",app.live_since,now().map_err(internal)?).map_err(internal)?);
    devices.sort_by(|a,b| (a["name"].as_str().unwrap_or("").to_lowercase(),a["id"].as_str()).cmp(&(b["name"].as_str().unwrap_or("").to_lowercase(),b["id"].as_str())));
    Ok((devices,available))
}
#[derive(Clone,Copy)]enum Read{Devices,Energy,Consumption,Climate,Modules,EspHome,Cost,Plans,Automation,Events,Diagnostics}
async fn read(app:Shared,h:HeaderMap,which:Read)->ApiResult{
    let token=token(&h)?;
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=principal(app,&tx,&token)?;
        let policy=Policy::load(&tx,&u.username).map_err(internal)?;
        let v=match which{
            Read::Plans=>{let mut v=web::settings::mobile_plans(&tx,&u)?.0;v["writable"]=json!(app.admin_write&&app.writes_allowed());v},
            Read::Automation=>{
                if u.role!="admin"{return Err(ApiError(StatusCode::FORBIDDEN,"Недостаточно прав"))}
                json!({"alerts":crate::automation::alert_listing(&tx).map_err(internal)?,"compound":crate::automation::compound_listing(&tx).map_err(internal)?,"scenarios":crate::automation::scenario_listing(&tx).map_err(internal)?,"schedules":if u.owner{crate::scheduled::listing(&tx).map_err(internal)?}else{json!({"rules":[],"runs":[]})},"writable":app.admin_write&&app.writes_allowed(),"schedule_writable":u.owner&&app.admin_write&&app.writes_allowed()})
            },
            Read::Events=>{
                if u.role!="admin"{return Err(ApiError(StatusCode::FORBIDDEN,"Недостаточно прав"))}
                let mut q=tx.prepare("SELECT ts,message FROM events ORDER BY id DESC LIMIT 100").map_err(internal)?;
                let rows=q.query_map([],|r|Ok(json!({"ts":r.get::<_,String>(0)?,"message":r.get::<_,String>(1)?}))).map_err(internal)?.collect::<rusqlite::Result<Vec<_>>>().map_err(internal)?;
                json!({"events":rows})
            },
            Read::Diagnostics=>{
                if u.role!="admin"{return Err(ApiError(StatusCode::FORBIDDEN,"Недостаточно прав"))}
                let check:String=tx.query_row("PRAGMA quick_check(1)",[],|r|r.get(0)).map_err(internal)?;
                json!({"version":env!("CARGO_PKG_VERSION"),"database":check,"production":app.production,"polling":app.poll_metrics.as_ref().and_then(|v|v.lock().ok().map(|v|v.clone())),"subsystems":crate::modules::status(&tx,app.live_since,jiff::Timestamp::now().as_second()).map_err(internal)?,"host":crate::host_metrics::snapshot(&app.db),"host_history":crate::host_metrics::history(&tx,jiff::Timestamp::now().as_second()).map_err(internal)?})
            },
            Read::Modules=>crate::modules::catalog(u.role=="admin"),
            Read::EspHome=>{
                if u.role!="admin"{return Err(ApiError(StatusCode::FORBIDDEN,"Недостаточно прав"))}
                json!({"nodes":crate::modules::esphome_nodes(&tx,true,app.live_since,now().map_err(internal)?).map_err(internal)?})
            },
            Read::Cost=>cost_in(&tx,&policy,&u.username,now().map_err(internal)?)?,
            Read::Devices=>{
                let (devices,available)=plan_devices(app,&tx,&policy,&u,true)?;
                json!({"devices":devices,"cloud_available":available,"timezone":tz_name(&tx).map_err(internal)?,"migration_preview":!app.production})
            }
            Read::Energy=>web::inventory::energy(&tx,&policy)?,
            Read::Consumption=>consumption_in(&tx,&policy,now().map_err(internal)?)?,
            Read::Climate=>climate_in(app,&tx,&policy,&u.username)?,
        };
        tx.commit().map_err(internal)?;Ok(Json(v))
    }).await
}
macro_rules! handler{($n:ident,$v:ident)=>{async fn $n(State(a):State<Shared>,h:HeaderMap)->ApiResult{read(a,h,Read::$v).await}}}
handler!(plans,Plans);handler!(automation,Automation);handler!(events,Events);handler!(diagnostics,Diagnostics);handler!(modules,Modules);handler!(esphome_nodes,EspHome);handler!(cost,Cost);handler!(devices,Devices);handler!(energy,Energy);handler!(consumption,Consumption);handler!(climate,Climate);
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct Favorite{source:String,enabled:bool}
pub(in crate::http) fn source_valid(s:&str)->bool{
    let id=|v:&str|!v.is_empty()&&v.len()<=128&&v.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'));
    if let Some(v)=s.strip_prefix("wifi:").or_else(||s.strip_prefix("yandex:")){return id(v)}
    s.strip_prefix("zigbee:").and_then(|v|v.split_once('/')).is_some_and(|(a,b)|id(a)&&!b.is_empty()&&b.len()<=128&&b.bytes().all(|c|c.is_ascii_alphanumeric()||matches!(c,b'_'|b'-'|b':')))
}
pub(super) fn favorites_list(c:&Connection,u:&PublicAccount,p:&Policy)->Result<Value>{
    let mut q=c.prepare(if u.owner{"SELECT source FROM device_favorites WHERE ?1='admin' ORDER BY source"}else{"SELECT source FROM user_favorites WHERE username=?1 ORDER BY source"})?;
    let mut out=vec![];
    for r in q.query_map([&u.username],|r|r.get::<_,String>(0))?{let s=r?;if p.can_view(&s){out.push(s)}}
    Ok(json!({"sources":out}))
}
pub(in crate::http) fn known_local(c:&Connection,s:&str)->Result<bool>{
    if let Some(id)=s.strip_prefix("wifi:"){return Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1)",[id],|r|r.get(0))?)}
    if let Some((g,n))=s.strip_prefix("zigbee:").and_then(|v|v.split_once('/')){return Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id WHERE n.gateway_id=?1 AND n.cid=?2 AND d.category='wg2')",params![g,n],|r|r.get(0))?)}
    Ok(false)
}
async fn favorite_save(State(app):State<Shared>,h:HeaderMap,Json(body):Json<Favorite>)->ApiResult{
    post_header(&h)?;let t=token(&h)?;
    if !source_valid(&body.source){return Err(ApiError(StatusCode::BAD_REQUEST,"Некорректный идентификатор"))}
    work(app,move|app,db|{
        principal(app,db.connection(),&t)?;
        if !app.writes_allowed()||std::env::var("TUYA_PREVIEW_FAVORITES_WRITE").as_deref()!=Ok("1"){return Err(ApiError(StatusCode::FORBIDDEN,"Изменения в режиме просмотра запрещены"))}
        let _serial=app.write_guard()?;
        let mut cache=crate::cache::Cache::open(&app.db).map_err(internal)?;
        let tx=cache.writer().transaction_with_behavior(TransactionBehavior::Immediate).map_err(internal)?;
        let u=principal(app,&tx,&t)?;
        let result=favorite_in(app,&tx,&u,body)?;
        tx.commit().map_err(internal)?;Ok(result)
    }).await
}
pub(in crate::http) fn favorite_in(app:&App,c:&Connection,u:&PublicAccount,body:Favorite)->ApiResult{
    if !source_valid(&body.source){return Err(ApiError(StatusCode::BAD_REQUEST,"Некорректный идентификатор"))}
        let p=Policy::load(c,&u.username).map_err(internal)?;
        if !p.can_view(&body.source){return Err(ApiError(StatusCode::FORBIDDEN,"Нет доступа к устройству"))}
        if body.enabled{
            let exists=if body.source.starts_with("yandex:"){cloud(app,c,&u.username).and_then(|v|v["devices"].as_array().cloned()).is_some_and(|a|a.iter().any(|v|v["id"]==body.source))}
            else{known_local(c,&body.source).map_err(internal)?};
            if !exists{return Err(ApiError(StatusCode::NOT_FOUND,"Устройство не найдено"))}
        }
        if u.owner{
            if body.enabled{c.execute("INSERT OR IGNORE INTO device_favorites(source) VALUES(?1)",[&body.source])}
            else{c.execute("DELETE FROM device_favorites WHERE source=?1",[&body.source])}
        }else if body.enabled{
            // Explicit duplicate check also preserves compatibility with old fixture schemas.
            c.execute("INSERT INTO user_favorites(username,source) SELECT ?1,?2 WHERE NOT EXISTS(SELECT 1 FROM user_favorites WHERE username=?1 AND source=?2)",params![u.username,body.source])
        }else{c.execute("DELETE FROM user_favorites WHERE username=?1 AND source=?2",params![u.username,body.source])}.map_err(internal)?;
        let result=favorites_list(c,u,&p).map_err(internal)?;
        Ok(Json(result))
}
pub(super) fn preference_lock(db:&Path,pilot:bool)->Result<Option<std::fs::File>>{
    if std::env::var("TUYA_PREVIEW_FAVORITES_WRITE").as_deref()!=Ok("1")&&std::env::var("TUYA_PREVIEW_ADMIN_WRITE").as_deref()!=Ok("1"){return Ok(None)}
    if pilot||db.file_name().and_then(|v|v.to_str())!=Some("rust-pilot.sqlite"){anyhow::bail!("preferences require an isolated non-control pilot database")}
    let lock=crate::permanent::lock_private(db.parent().ok_or_else(||anyhow::anyhow!("missing pilot directory"))?)?;
    let _=crate::cache::Cache::open(db)?;
    Ok(Some(lock))
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct EspHistory{id:String,key:String,hours:i64}
async fn esphome_history(State(app):State<Shared>,h:HeaderMap,Query(q):Query<EspHistory>)->ApiResult{
    let token=token(&h)?;
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=principal(app,&tx,&token)?;
        if u.role!="admin"{return Err(ApiError(StatusCode::FORBIDDEN,"Недостаточно прав"))}
        let id=q.id.strip_prefix("esphome:").filter(|_|crate::esphome_store::source_valid(&q.id)).ok_or(ApiError(StatusCode::BAD_REQUEST,"Некорректный узел"))?;
        let data=crate::esphome_store::history(&tx,id,&q.key,q.hours,now().map_err(internal)?).map_err(|_|ApiError(StatusCode::BAD_REQUEST,"История ESPHome недоступна"))?;
        tx.commit().map_err(internal)?;Ok(Json(data))
    }).await
}
async fn plan(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(id):axum::extract::Path<i64>)->ApiResult{
    let token=token(&h)?;
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=principal(app,&tx,&token)?;
        let result=web::settings::mobile_plan(app,&tx,&u,id)?;
        tx.commit().map_err(internal)?;Ok(result)
    }).await
}
async fn yandex_status(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    let t=token(&h)?;
    work(app,move|app,db|{
        let c=db.connection();let u=principal(app,c,&t)?;let p=Policy::load(c,&u.username).map_err(internal)?;
        let account=web::cloud_admin::account(app,c,&u,&p).ok();
        let sync=app.cloud_sync.as_ref().and_then(|(_,s)|s.lock().ok().map(|v|v.clone())).unwrap_or(json!({"result":"disabled","interval":120}));
        Ok(Json(json!({"account":account,"sync":sync,"station":if u.role=="admin"{web::station::description(web::station::config(app))}else{Value::Null},"admin":u.role=="admin","owner":u.owner,"control":account.as_ref().is_some_and(|v|v["scope"]=="iot:view iot:control")})))
    }).await
}
async fn yandex_sync(State(app):State<Shared>,h:HeaderMap,Json(_):Json<Value>)->ApiResult{
    post_header(&h)?;let t=token(&h)?;
    work(app,move|app,db|{if principal(app,db.connection(),&t)?.role!="admin"{return Err(ApiError(StatusCode::FORBIDDEN,"Недостаточно прав"))}web::cloud_admin::sync_now(app)}).await
}
async fn station_check(State(app):State<Shared>,h:HeaderMap,Json(_):Json<Value>)->ApiResult{
    post_header(&h)?;let t=token(&h)?;
    work(app,move|app,db|{if principal(app,db.connection(),&t)?.role!="admin"{return Err(ApiError(StatusCode::FORBIDDEN,"Недостаточно прав"))}web::station::probe(app)}).await
}
async fn onvif_discover(State(app):State<Shared>,h:HeaderMap,Json(_):Json<Value>)->ApiResult{
    post_header(&h)?;let t=token(&h)?; let before=t.clone();
    let _=work(app.clone(),move|app,db|{if principal(app,db.connection(),&before)?.role!="admin"||!app.production{return Err(ApiError(StatusCode::FORBIDDEN,"Недостаточно прав"))}Ok(Json(json!(true)))}).await?;
    let production=app.production;
    let result=tokio::task::spawn_blocking(move||crate::onvif::scan(production)).await.map_err(internal)?;
    work(app,move|app,db|{
        if principal(app,db.connection(),&t)?.role!="admin"||!app.production{return Err(ApiError(StatusCode::FORBIDDEN,"Недостаточно прав"))}
        result.map(Json).map_err(|e|match e{
            crate::onvif::ScanError::Disabled=>ApiError(StatusCode::FORBIDDEN,"Поиск отключён"),
            crate::onvif::ScanError::Config=>ApiError(StatusCode::BAD_REQUEST,"Настройте разрешённую локальную сеть"),
            crate::onvif::ScanError::Busy=>ApiError(StatusCode::TOO_MANY_REQUESTS,"Повторите поиск позднее"),
            crate::onvif::ScanError::Unavailable=>ApiError(StatusCode::BAD_GATEWAY,"ONVIF-поиск недоступен")
        })
    }).await
}
async fn cameras_discover(State(app):State<Shared>,h:HeaderMap,Json(_):Json<Value>)->ApiResult{
    post_header(&h)?;let t=token(&h)?; let before=t.clone();
    let _=work(app.clone(),move|app,db|{if principal(app,db.connection(),&before)?.role!="admin"||!app.production{return Err(ApiError(StatusCode::FORBIDDEN,"Недостаточно прав"))}Ok(Json(json!(true)))}).await?;
    let production=app.production;
    let result=tokio::task::spawn_blocking(move||crate::onvif::scan_cameras(production)).await.map_err(internal)?;
    work(app,move|app,db|{
        if principal(app,db.connection(),&t)?.role!="admin"||!app.production{return Err(ApiError(StatusCode::FORBIDDEN,"Недостаточно прав"))}
        let found=result.map_err(|e|match e{
            crate::onvif::ScanError::Disabled=>ApiError(StatusCode::FORBIDDEN,"Поиск отключён"),
            crate::onvif::ScanError::Config=>ApiError(StatusCode::BAD_REQUEST,"Настройте разрешённую локальную сеть"),
            crate::onvif::ScanError::Busy=>ApiError(StatusCode::TOO_MANY_REQUESTS,"Повторите поиск позднее"),
            crate::onvif::ScanError::Unavailable=>ApiError(StatusCode::BAD_GATEWAY,"Поиск камер недоступен")
        })?;
        web::cameras::annotate_discovery(db.connection(),found)
    }).await
}
async fn frigate_status(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    let t=token(&h)?;let before=t.clone();
    let _=work(app.clone(),move|app,db|{let _=principal(app,db.connection(),&before)?;Ok(Json(json!(true)))}).await?;
    let production=app.production;
    let result=tokio::task::spawn_blocking(move||crate::frigate::probe(production)).await.map_err(internal)?;
    work(app,move|app,db|{let u=principal(app,db.connection(),&t)?;web::cameras::status_for(db.connection(),&u,result)}).await
}
async fn frigate_frame(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(id):axum::extract::Path<String>)->std::result::Result<Response,ApiError>{
    let check=|app:Shared,h:HeaderMap,id:String|async move{
    let t=token(&h)?;
    let _=work(app.clone(),move|app,db|{let u=principal(app,db.connection(),&t)?;if !web::cameras::view_allowed(db.connection(),&u,&id).map_err(internal)?{return Err(ApiError(StatusCode::FORBIDDEN,"Недостаточно прав"))}if !crate::frigate::live_registered(db.connection(),&id).map_err(internal)?{return Err(ApiError(StatusCode::NOT_FOUND,"Камера недоступна"))}Ok(Json(json!(true)))}).await?;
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
    Router::new().merge(web::settings::mobile_account_routes()).merge(web::yandex_manage::mobile_routes()).route("/api/v1/yandex/status",get(yandex_status)).route("/api/v1/yandex/sync",post(yandex_sync)).route("/api/v1/yandex/station-check",post(station_check)).merge(manage::routes()).route("/api/v1/site-plans",get(plans)).route("/api/v1/site-plans/{id}",get(plan)).route("/api/v1/automation",get(automation)).route("/api/v1/events",get(events)).route("/api/v1/diagnostics",get(diagnostics)).route("/api/v1/modules",get(modules)).route("/api/v1/frigate/status",get(frigate_status)).route("/api/v1/onvif/discover",post(onvif_discover)).route("/api/v1/cameras/discover",post(cameras_discover)).route("/api/v1/frigate/cameras/{id}/frame",get(frigate_frame)).route("/api/v1/esphome/nodes",get(esphome_nodes)).route("/api/v1/esphome/history",get(esphome_history)).route("/api/v1/energy/cost",get(cost)).route("/api/v1/devices",get(devices)).route("/api/v1/energy",get(energy))
        .route("/api/v1/energy/consumption",get(consumption)).route("/api/v1/climate",get(climate))
        .route("/api/v1/favorites",post(favorite_save))
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn gateway_mobile_projection_and_unverified_alarm(){
        let g=json!({"source_key":"wifi:g","connection":"offline","profile":{"kind":"gateway","fresh":true},"gateway_status":{"checked_at":"2026-12-10 12:00:00","result":"ok"}});
        let d=descriptor(&g,false,true);assert_eq!(d["online"],true);assert_eq!(d["updated_at"],"2026-12-10 12:00:00");assert_eq!(d["actions"]["switch"],false);
        for kind in ["smoke","water"]{let d=descriptor(&json!({"online":1,"profile":{"kind":kind,"fresh":true}}),true,true);assert_eq!(d["alarm_state"],"unverified");assert_eq!(d["actions"]["switch"],false);}
    }
    #[test]fn two_rate_cost_uses_real_usage_intervals_and_ignores_outside_period(){
        let c=Connection::open_in_memory().unwrap();c.execute_batch(include_str!("schema22.sql")).unwrap();
        c.execute("INSERT INTO admin VALUES(1,'fixture')",[]).unwrap();
        c.execute("INSERT INTO devices(id,name,protocol,model,product) VALUES('meter','fixture','3.5','TO-Q-SYS-JWT','npz3qtdolailwnw3')",[]).unwrap();
        let t=|s:&str|s.parse::<jiff::Timestamp>().unwrap().as_second();
        let end=t("2026-12-10T23:15:00Z");
        for (stamp,value,span) in [("2026-12-10T00:03:00Z",9.,600),("2026-12-10T06:50:00Z",1.,300),("2026-12-10T07:05:00Z",2.,600),("2026-12-10T12:00:00Z",3.,300),("2026-12-10T23:05:00Z",4.,600),("2026-12-11T00:00:00Z",20.,300)]{
            c.execute("INSERT INTO energy_samples VALUES('meter','usage',?1,?2,?3)",params![t(stamp),value,span]).unwrap();
        }
        let cfg=json!({"value":null,"currency":"RUB","mode":"dual","dual":{"day_rate":4.,"night_rate":2.,"day_start":"07:00","night_start":"23:00"}});
        c.execute_batch("CREATE TABLE obsidian_personal_preferences(username TEXT PRIMARY KEY,prefs_json TEXT,revision INTEGER)").unwrap();
        c.execute("INSERT INTO obsidian_personal_preferences VALUES('admin',?1,1)",[json!({"groups":[],"tariff":cfg,"limits":{},"widgets":[]}).to_string()]).unwrap();
        let policy=Policy::load(&c,"admin").unwrap();
        let v=cost_in(&c,&policy,"admin",end).ok().unwrap();
        let p=&v["devices"][0]["periods"]["today"];
        assert_eq!(p["kwh"],10.);assert_eq!(p["day_kwh"],6.);assert_eq!(p["night_kwh"],4.);
        assert_eq!(p["day_cost"],24.);assert_eq!(p["night_cost"],8.);assert_eq!(p["estimated_cost"],32.);
        assert_eq!(v["tariff_config"],cfg);
        assert_eq!(v["devices"][0]["periods"]["year"]["estimated_cost"],50.);
        c.execute("INSERT INTO energy_samples VALUES('meter','usage',?1,1,0)",[t("2026-12-10T23:10:00Z")]).unwrap();
        let v=cost_in(&c,&policy,"admin",end).ok().unwrap();
        assert!(v["devices"][0]["periods"]["today"]["estimated_cost"].is_null());
    }
    #[test]fn grouped_consumption_preserves_acl_and_empty_periods(){
        let c=Connection::open_in_memory().unwrap();c.execute_batch(include_str!("schema22.sql")).unwrap();
        c.execute("INSERT INTO users VALUES('viewer','viewer',1,'fixture',1)",[]).unwrap();
        for id in ["allowed","hidden","empty"]{
            c.execute("INSERT INTO devices(id,name,protocol,model,product) VALUES(?1,?1,'3.5','TO-Q-SYS-JWT','npz3qtdolailwnw3')",[id]).unwrap();
        }
        for id in ["allowed","empty"]{
            c.execute("INSERT INTO family_access VALUES('viewer',?1,'view')",[format!("wifi:{id}")]).unwrap();
        }
        let end="2026-12-10T12:00:00Z".parse::<jiff::Timestamp>().unwrap().as_second();
        c.execute("INSERT INTO energy_samples VALUES('allowed','usage',?1,2,60),('hidden','usage',?1,999,60)",[end-60]).unwrap();
        let policy=Policy::load(&c,"viewer").unwrap();
        let result=consumption_in(&c,&policy,end).ok().unwrap();
        let rows=result["devices"].as_array().unwrap();assert_eq!(rows.len(),2);
        assert!(rows.iter().all(|d|d["id"]!="hidden"));
        let allowed=rows.iter().find(|d|d["id"]=="allowed").unwrap();
        let empty=rows.iter().find(|d|d["id"]=="empty").unwrap();
        assert_eq!(allowed["periods"]["today"]["kwh"],2.);
        assert!(empty["periods"]["today"]["kwh"].is_null());
        assert_eq!(empty["periods"]["today"]["count"],0);
    }
    #[test]fn calendar_day_dst(){
        let end:jiff::Timestamp="2026-03-29T22:00:00Z".parse().unwrap();
        let starts=boundaries("Europe/Kyiv",end.as_second()).unwrap();
        let expected:jiff::Timestamp="2026-03-29T21:00:00Z".parse().unwrap();
        assert_eq!(starts[0],expected.as_second());
        let end:jiff::Timestamp="2026-03-29T20:59:59Z".parse().unwrap();
        let starts=boundaries("Europe/Kyiv",end.as_second()).unwrap();
        assert_eq!(end.as_second()-starts[0],23*3600-1);
        assert!(boundaries("invalid/timezone",end.as_second()).is_err());
    }
}
