//! Read-only historical telemetry from the existing SQLite schema. No sampling or hardware I/O.
use crate::access::Policy;
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone,Copy)]
pub(crate) enum Domain { Energy, Climate }
pub(crate) enum Outcome { Found(Value), Denied, Invalid(&'static str) }
fn period(s: &str) -> Option<(i64,i64)> {
    match s { "day"=>Some((86400,300)), "week"=>Some((7*86400,3600)), "month"=>Some((30*86400,10800)), "year"=>Some((365*86400,86400)), _=>None }
}
fn id_part(s: &str) -> bool { !s.is_empty() && s.len()<=128 && s.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_'||c==b'-') }
fn climate_id(s:&str)->bool {
    if let Some(id)=s.strip_prefix("yandex:"){return id_part(id)}
    if let Some(pair)=s.strip_prefix("zigbee:"){return pair.split_once('/').is_some_and(|(g,n)|id_part(g)&&!n.is_empty()&&n.len()<=128&&n.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'|b':')))}
    false
}
pub(crate) fn energy_spec(kind:&str, metric:&str)->Option<(&'static str,&'static str)> {
    if metric=="usage" {return Some((if kind=="metering_breaker"{"Расход (оценка по мощности)"}else{"Расход (разница счётчика)"},"kWh"))}
    match (kind,metric) {
        ("metering_breaker","18")=>Some(("Ток","A")),("metering_breaker","19")=>Some(("Мощность","W")),("metering_breaker","20")=>Some(("Напряжение","V")),
        ("smart_meter"|"three_phase_meter","1")=>Some(("Всего энергии","kWh")),
        ("smart_meter","32")=>Some(("Частота","Hz")),("smart_meter","131")=>Some(("Температура корпуса","°C")),
        ("smart_meter","6.voltage")=>Some(("Напряжение","V")),("smart_meter","6.current")=>Some(("Ток","A")),("smart_meter","6.power")=>Some(("Мощность","W")),
        ("three_phase_meter","135")=>Some(("Общая мощность","W")),("three_phase_meter","107")=>Some(("Частота","Hz")),
        ("three_phase_meter","125")=>Some(("Напряжение A","V")),("three_phase_meter","126")=>Some(("Ток A","A")),("three_phase_meter","127")=>Some(("Мощность A","W")),
        ("three_phase_meter","128")=>Some(("Напряжение B","V")),("three_phase_meter","129")=>Some(("Ток B","A")),("three_phase_meter","130")=>Some(("Мощность B","W")),
        ("three_phase_meter","131")=>Some(("Напряжение C","V")),("three_phase_meter","132")=>Some(("Ток C","A")),("three_phase_meter","133")=>Some(("Мощность C","W")),
        ("three_phase_meter","102")=>Some(("Энергия A","kWh")),("three_phase_meter","104")=>Some(("Энергия B","kWh")),("three_phase_meter","105")=>Some(("Энергия C","kWh")),
        _=>None
    }
}
pub(crate) fn history_in(c:&rusqlite::Connection,user:&str,domain:Domain,id:&str,metric:&str,p:&str)->Result<Outcome>{
    let end=i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    history_at(c,user,domain,id,metric,p,end,None)
}
pub(crate) fn cloud_history(c:&rusqlite::Connection,user:&str,id:&str,metric:&str,p:&str,name:&str)->Result<Outcome>{
    let end=i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    history_at(c,user,Domain::Climate,id,metric,p,end,Some(name))
}
fn history_at(tx:&rusqlite::Connection,user:&str,domain:Domain,id:&str,metric:&str,p:&str,end:i64,cloud_name:Option<&str>)->Result<Outcome>{
    let Some((duration,bucket))=period(p)else{return Ok(Outcome::Invalid("Неизвестный период"))};
    if !match domain{Domain::Energy=>id_part(id),Domain::Climate=>climate_id(id)} || metric.len()>80 {return Ok(Outcome::Invalid("Некорректный идентификатор"))}
    let source=match domain{Domain::Energy=>format!("wifi:{id}"),Domain::Climate=>id.to_owned()};
    if !Policy::load(&tx,user)?.can_view(&source){return Ok(Outcome::Denied)}
    let (device,spec,table,where_sql,covered)=match domain {
        Domain::Energy=>{
            let row:Option<(String,String,String)>=tx.query_row("SELECT COALESCE(NULLIF(l.alias,''),d.name),COALESCE(d.model,''),COALESCE(d.product,'') FROM devices d LEFT JOIN device_labels l ON l.source='wifi:'||d.id WHERE d.id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
            let Some((name,model,product))=row else{return Ok(Outcome::Invalid("Счётчик не найден"))};
            let kind=match (model.as_str(),product.as_str()){
                ("TO-Q-SY1-JWT","jdj6ccklup7btq3a")=>"metering_breaker",
                ("KWS-306WF","rw34oa0bvgg3arsh")=>"three_phase_meter",
                ("TO-Q-SYS-JWT","npz3qtdolailwnw3")=>"smart_meter",
                _=>return Ok(Outcome::Invalid("Счётчик не найден")),
            };
            let Some((label,unit))=energy_spec(kind,metric)else{return Ok(Outcome::Invalid("Неизвестный показатель"))};
            let method=if kind=="metering_breaker"{"power_estimate"}else{"counter_delta"};
            (json!({"id":id,"name":name,"method":method}),json!({"id":metric,"label":label,"unit":unit}),"energy_samples","device_id=?1 AND metric=?2 AND ts>=?3 AND ts<=?4 AND (?2!='usage' OR ts-span_s>=?3)","COALESCE(SUM(span_s),0)")
        },
        Domain::Climate=>{
            let (label,unit)=match metric{"temperature"=>("Температура","°C"),"humidity"=>("Влажность","%"),_=>return Ok(Outcome::Invalid("Неизвестный показатель"))};
            let name=if let Some(cloud_id)=id.strip_prefix("yandex:"){
                let selected:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM yandex_visible WHERE cloud_id=?1)",[cloud_id],|r|r.get(0))?;
                if !selected{return Ok(Outcome::Denied)}
                cloud_name.map(str::to_owned)
            }else{
                let Some(pair)=id.strip_prefix("zigbee:")else{return Ok(Outcome::Invalid("Датчик не найден"))};
                let (g,n)=pair.split_once('/').expect("validated");
                tx.query_row("SELECT COALESCE(NULLIF(l.alias,''),NULLIF(z.name,''),z.cid) FROM zigbee_nodes z JOIN devices d ON d.id=z.gateway_id LEFT JOIN device_labels l ON l.source='zigbee:'||z.gateway_id||'/'||z.cid WHERE z.gateway_id=?1 AND z.cid=?2 AND d.category='wg2' AND z.category='wsdcg' AND z.product='vtA4pDd6PLUZzXgZ'",params![g,n],|r|r.get(0)).optional()?
            };
            let Some(name)=name else{return Ok(Outcome::Invalid("Датчик не найден"))};
            (json!({"id":id,"name":name}),json!({"id":metric,"label":label,"unit":unit}),"climate_samples","source_id=?1 AND metric=?2 AND ts>=?3 AND ts<=?4","0")
        },
    };
    let start=end-duration;
    let args=params![id,metric,start,end];
    let summary_sql=format!("SELECT COUNT(*),MIN(value),MAX(value),AVG(value),SUM(value),{covered},MIN(ts),MAX(ts) FROM {table} WHERE {where_sql}");
    let (count,min,max,average,total,seconds,first,last_ts):(i64,Option<f64>,Option<f64>,Option<f64>,Option<f64>,i64,Option<i64>,Option<i64>)=tx.query_row(&summary_sql,args,|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?)))?;
    let last:Option<f64>=tx.query_row(&format!("SELECT value FROM {table} WHERE {where_sql} ORDER BY ts DESC LIMIT 1"),params![id,metric,start,end],|r|r.get(0)).optional()?;
    let mut summary=json!({"count":count,"min":min,"max":max,"average":average,"first_ts":first,"last_ts":last_ts,"last":last});
    if matches!(domain,Domain::Energy){summary["total"]=if metric=="usage"{json!(total)}else{Value::Null};summary["covered_seconds"]=json!(seconds)}
    let agg=if metric=="usage"{"SUM"}else{"AVG"};
    let points={
        let mut stmt=tx.prepare(&format!("SELECT (ts / ?5) * ?5 AS bucket,{agg}(value),COUNT(*) FROM {table} WHERE {where_sql} GROUP BY bucket ORDER BY bucket"))?;
        let rows=stmt.query_map(params![id,metric,start,end,bucket],|r|Ok(json!({"bucket":r.get::<_,i64>(0)?,"value":r.get::<_,f64>(1)?,"count":r.get::<_,i64>(2)?})))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    Ok(Outcome::Found(json!({"device":device,"metric":spec,"period":p,"start":start,"end":end,"bucket":bucket,"summary":summary,"points":points})))
}
