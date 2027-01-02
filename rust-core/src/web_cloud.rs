//! Yandex cached inventory selection and confirmed local links. No implicit merges.
use super::settings::{bad, conflict, mutate, mutate_label};
use super::*;
use rusqlite::params;
use std::collections::BTreeSet;
fn id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn text(v: &Value, max: usize) -> String {
    v.as_str()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect()
}
fn is_station(d:&Value)->bool {
    let t=d["type"].as_str().unwrap_or("");
    t=="devices.types.smart_speaker.yandex.station"||t.starts_with("devices.types.smart_speaker.yandex.station.")
}
fn station_functions(d:&Value,fresh:bool)->Vec<Value>{
    if !is_station(d){return vec![]}
    let mut out=Vec::new();let mut seen=BTreeSet::new();
    for f in d["functions"].as_array().into_iter().flatten().take(256){
        let typ=f["type"].as_str().unwrap_or("");
        let kind=f["kind"].as_str().unwrap_or("");
        let requested=f["parameters"]["instance"].as_str().or_else(||f["state"]["instance"].as_str()).unwrap_or("");
        let instance=match (kind,typ,requested){
            ("capabilities","devices.capabilities.assistant_response_style",_)=>"assistant_response_style",
            ("capabilities","devices.capabilities.color_setting",_)=>"color_setting",
            ("capabilities","devices.capabilities.custom_spotter",_)=>"custom_spotter",
            ("capabilities","devices.capabilities.kids_pro",_)=>"kids_pro",
            ("capabilities","devices.capabilities.screen_brightness",_)=>"screen_brightness",
            ("capabilities","devices.capabilities.zigbee_coordinator",_)=>"zigbee_coordinator",
            ("capabilities","devices.capabilities.range","volume")=>"volume",
            ("capabilities","devices.capabilities.toggle","mute")=>"mute",
            ("capabilities","devices.capabilities.toggle","pause")=>"pause",
            ("properties","devices.properties.event","voice_activity")=>"voice_activity",
            ("properties","devices.properties.event","noise")=>"noise",
            ("properties","devices.properties.event","motion")=>"motion",
            _=>continue
        };
        if !seen.insert((kind.to_owned(),typ.to_owned(),instance)){continue}
        let mut state=json!({"instance":instance});
        // Only advertised, typed values; never copy an opaque object, voice activity or raw parameters.
        if fresh&&f["retrievable"]==true&&kind=="capabilities"{
            let v=&f["state"]["value"];
            if matches!(instance,"mute"|"pause"|"zigbee_coordinator")&&v.is_boolean(){state["value"]=v.clone()}
            if instance=="volume"&&v.as_f64().is_some_and(|x|x.is_finite()&&(0.0..=100.0).contains(&x)){state["value"]=v.clone()}
            if instance=="screen_brightness"{
                if f["state"]["brightness_level"].as_f64().is_some_and(|x|x.is_finite()&&(0.0..=100.0).contains(&x)){state["brightness_level"]=f["state"]["brightness_level"].clone()}
                if f["state"]["brightness_auto_mode_enabled"].is_boolean(){state["brightness_auto_mode_enabled"]=f["state"]["brightness_auto_mode_enabled"].clone()}
            }
            if instance=="kids_pro"{for key in ["kids_search_enabled","kids_content_enabled"]{if f["state"][key].is_boolean(){state[key]=f["state"][key].clone()}}}
            if instance=="assistant_response_style"&&matches!(f["state"]["response_style"].as_str(),Some("default"|"short"|"brief"|"detailed")){state["response_style"]=f["state"]["response_style"].clone()}
        }
        let updated=f["last_updated"].as_f64().filter(|x|x.is_finite()&&*x>0.&&*x<=jiff::Timestamp::now().as_second() as f64);
        out.push(json!({"kind":kind,"type":typ,"parameters":{"instance":instance},"state":state,"retrievable":f["retrievable"].as_bool(),"reportable":f["reportable"].as_bool(),"last_updated":updated}));
    }
    out
}
fn read_cache(app: &App) -> std::result::Result<Value, ApiError> {
    let Some((key, path)) = &app.cloud else {
        return Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "Кэш Яндекса не настроен",
        ));
    };
    let vault = crate::vault::Vault::open(key).map_err(internal)?;
    vault.read_json(path).map_err(internal)
}
pub(in crate::http) fn account(
    app: &App,
    c: &Connection,
    u: &crate::auth::PublicAccount,
    p: &Policy,
) -> std::result::Result<Value, ApiError> {
    let data = read_cache(app)?;
    let rows = data["devices"]
        .as_array()
        .filter(|v| v.len() <= 10000)
        .ok_or_else(bad)?;
    let mut out = vec![];
    let mut seen = BTreeSet::new();
    let fresh = crate::cloud_cache::cache_fresh(&data, jiff::Timestamp::now().as_second());
    for d in rows {
        let Some(key) = d["id"].as_str().filter(|s| id(s)) else {
            continue;
        };
        if !seen.insert(key) {
            continue;
        }
        let source = format!("yandex:{key}");
        let visible: bool = c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM yandex_visible WHERE cloud_id=?1)",
                [key],
                |r| r.get(0),
            )
            .map_err(internal)?;
        if u.role != "admin" && (!visible || !p.can_view(&source)) {
            continue;
        }
        let name = text(&d["name"], 128);
        let room = text(&d["room"], 128);
        let (alias,location):(String,String)=c.query_row("SELECT COALESCE(alias,''),COALESCE(location,'') FROM device_labels WHERE source=?1",[&source],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(internal)?.unwrap_or_default();
        // Only known numeric metrics, never opaque provider function payloads.
        let mut values = vec![];
        for v in d["values"].as_array().into_iter().flatten().take(256) {
            let Some(k) = v["instance"].as_str() else {
                continue;
            };
            if !matches!(
                k,
                "temperature"
                    | "humidity"
                    | "battery_level"
                    | "power"
                    | "voltage"
                    | "amperage"
                    | "brightness"
            ) {
                continue;
            }
            let Some(value) = v["value"].as_f64().filter(|x| x.is_finite()) else {
                continue;
            };
            let t = v["last_updated"].as_f64().filter(|x| {
                x.is_finite() && *x > 0. && *x <= jiff::Timestamp::now().as_second() as f64
            });
            values.push(json!({"instance":k,"value":value,"unit":text(&v["unit"],80),"type":text(&v["type"],128),"last_updated":t}));
        }
        out.push(json!({"id":key,"name":name,"display_name":if alias.is_empty(){&name}else{&alias},"room":room,"display_location":if location.is_empty(){&room}else{&location},"local_alias":alias,"local_location":location,"type":text(&d["type"],128),"state":match crate::cloud_cache::state(d,fresh).as_bool(){Some(true)=>"online",Some(false)=>"offline",None=>"unknown"},"visible":visible,"values":values,"station":is_station(d),"functions":station_functions(d,fresh),"device_info":if is_station(d){json!({"model":text(&d["device_info"]["model"],128),"manufacturer":text(&d["device_info"]["manufacturer"],128)})}else{json!({})},"source_key":source}));
    }
    Ok(
        json!({"authorized":true,"checked_at":data["checked_at"],"devices":out,"scope":if app.cloud.as_ref().is_some_and(|(k,p)|p.parent().is_some_and(|dir|crate::yandex::control_scope(k,dir))){"iot:view iot:control"}else{"iot:view"},"sync":app.cloud_sync.as_ref().and_then(|(_,s)|s.lock().ok().map(|s|s.clone())).unwrap_or(json!({"result":"disabled","interval":120,"error":null})),"migration_preview":true,"cache_only":app.cloud_sync.is_none(),"cache_fresh":fresh}),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Visible {
    cloud_id: String,
    visible: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    cloud_id: String,
    kind: String,
    target_id: String,
    #[serde(default)]
    gateway_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Unlink {
    cloud_id: String,
}
fn revoke(c: &Connection, id: &str) -> Result<()> {
    if c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='yandex_control_allowed')",[],|r|r.get::<_,bool>(0))?{c.execute("DELETE FROM yandex_control_allowed WHERE cloud_id=?1",[id])?;}
    Ok(())
}
fn cloud_exists(app: &App, id_: &str) -> std::result::Result<bool, ApiError> {
    if !id(id_) {
        return Ok(false);
    }
    Ok(read_cache(app)?["devices"]
        .as_array()
        .is_some_and(|rows| rows.iter().any(|d| d["id"] == id_)))
}
async fn visibility(State(app): State<Shared>, h: HeaderMap, Json(b): Json<Visible>) -> ApiResult {
    mutate_label(app, h, move |app, c, _| {
        if !cloud_exists(app, &b.cloud_id)? {
            return Err(bad());
        }
        if b.visible {
            c.execute(
                "INSERT OR IGNORE INTO yandex_visible(cloud_id) VALUES(?1)",
                [&b.cloud_id],
            )
        } else {
            c.execute(
                "DELETE FROM yandex_visible WHERE cloud_id=?1",
                [&b.cloud_id],
            )
        }
        .map_err(internal)?;
        if !b.visible {
            revoke(c, &b.cloud_id).map_err(internal)?;
        }
        Ok(Json(
            json!({"ok":true,"cloud_id":b.cloud_id,"visible":b.visible}),
        ))
    })
    .await
}
async fn link(State(app): State<Shared>, h: HeaderMap, Json(b): Json<Link>) -> ApiResult {
    mutate(app,h,true,move|app,c,_|{
        if !cloud_exists(app,&b.cloud_id)?{return Err(bad())}
        let target=match b.kind.as_str(){
            "local" if b.gateway_id.is_empty()=>format!("wifi:{}",b.target_id),
            "zigbee"=>format!("zigbee:{}/{}",b.gateway_id,b.target_id),
            "yandex" if b.gateway_id.is_empty()=>format!("yandex:{}",b.target_id),
            _=>return Err(bad())
        };
        if !mobile::source_valid(&target){return Err(bad())}
        let exists=if b.kind=="yandex"{cloud_exists(app,&b.target_id)?&&b.cloud_id!=b.target_id}else{mobile::known_local(c,&target).map_err(internal)?};
        if !exists{return Err(bad())}
        let conflict_exists:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM device_links WHERE cloud_id=?1 OR (target_kind='yandex' AND target_id=?1) OR (?2='yandex' AND cloud_id=?3))",params![b.cloud_id,b.kind,b.target_id],|r|r.get(0)).map_err(internal)?;
        if conflict_exists{return Err(conflict())}
        c.execute("INSERT INTO device_links(cloud_id,target_kind,target_id,gateway_id) VALUES(?1,?2,?3,?4)",params![b.cloud_id,b.kind,b.target_id,b.gateway_id]).map_err(internal)?;
        revoke(c,&b.cloud_id).map_err(internal)?;if b.kind=="yandex"{revoke(c,&b.target_id).map_err(internal)?;}
        Ok(Json(json!({"ok":true})))
    }).await
}
async fn unlink(State(app): State<Shared>, h: HeaderMap, Json(b): Json<Unlink>) -> ApiResult {
    mutate(app, h, true, move |_, c, _| {
        if !id(&b.cloud_id) {
            return Err(bad());
        }
        if c.execute("DELETE FROM device_links WHERE cloud_id=?1", [&b.cloud_id])
            .map_err(internal)?
            != 1
        {
            return Err(bad());
        }
        Ok(Json(json!({"ok":true})))
    })
    .await
}
async fn links(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=principal(app,&tx,&h)?.ok_or_else(unauth)?;
        if u.role!="admin"{return Err(denied())}
        let p=Policy::load(&tx,&u.username).map_err(internal)?;
        let cloud=account(app,&tx,&u,&p)?;
        let wifi=inventory::wifi(&tx,&p)?;let zig=inventory::zigbee(&tx,&p)?;
        let mut targets=vec![];
        for d in inventory::rows(&wifi)?{targets.push(json!({"kind":"local","id":d["id"],"gateway_id":"","name":d["display_name"],"model":d["model"]}))}
        for d in inventory::rows(&zig["nodes"])?{targets.push(json!({"kind":"zigbee","id":d["cid"],"gateway_id":d["gateway_id"],"name":d["display_name"],"model":d["model"]}))}
        let cloud_devices = inventory::rows(&cloud["devices"])?;
        for d in cloud_devices{targets.push(json!({"kind":"yandex","id":d["id"],"gateway_id":"","name":d["name"],"model":d["type"],"room":d["room"]}))}
        let mut q=tx.prepare("SELECT cloud_id,target_kind,target_id,gateway_id,confirmed_at FROM device_links ORDER BY confirmed_at").map_err(internal)?;
        let rows=q.query_map([],|r|Ok(json!({"cloud_id":r.get::<_,String>(0)?,"target_kind":r.get::<_,String>(1)?,"target_id":r.get::<_,String>(2)?,"gateway_id":r.get::<_,String>(3)?,"confirmed_at":r.get::<_,String>(4)?}))).map_err(internal)?.collect::<rusqlite::Result<Vec<_>>>().map_err(internal)?;drop(q);
        let mut active=vec![];let mut inactive=0;
        for l in rows{
            if cloud_devices.iter().any(|v|v["id"]==l["cloud_id"])&&targets.iter().any(|t|t["kind"]==l["target_kind"]&&t["id"]==l["target_id"]&&t["gateway_id"]==l["gateway_id"]){active.push(l)}else{inactive+=1}
        }
        // No fuzzy auto-link suggestions, and no ACL inheritance across linked records.
        tx.commit().map_err(internal)?;
        Ok(Json(json!({"cloud":cloud,"targets":targets,"links":active,"inactive_links":inactive,"candidates":[]})))
    }).await
}
pub(in crate::http) fn sync_now(app: &App) -> ApiResult {
    let Some((sender, _)) = &app.cloud_sync else {
        return Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "Синхронизация Яндекса отключена в этом режиме",
        ));
    };
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    sender.try_send(tx).map_err(|_| conflict())?;
    match rx.recv_timeout(std::time::Duration::from_secs(30)) {
        Ok(Ok((n, s))) => Ok(Json(
            json!({"count":n,"new_climate_samples":s,"refresh":false}),
        )),
        Ok(Err("rate_limited")) => Err(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "Слишком частый запрос синхронизации",
        )),
        _ => Err(ApiError(
            StatusCode::BAD_GATEWAY,
            "Облачная синхронизация не подтверждена",
        )),
    }
}
async fn sync(State(app): State<Shared>, h: HeaderMap, Json(_): Json<super::Empty>) -> ApiResult {
    work(app, move |app, db| {
        let u = super::principal(app, db.connection(), &h)?.ok_or_else(super::unauth)?;
        if u.role != "admin" {
            return Err(super::denied());
        }
        sync_now(app)
    })
    .await
}
pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/inventory/links", get(links))
        .route("/api/inventory/link", post(link))
        .route("/api/inventory/unlink", post(unlink))
        .route("/api/yandex/visibility", post(visibility))
        .route("/api/yandex/sync", post(sync))
}

#[cfg(test)]mod station_tests{
 use super::*;
 #[test]fn station_projection_is_bounded(){
  let d=json!({"type":"devices.types.smart_speaker.yandex.station.pickle","functions":[
    {"kind":"capabilities","type":"devices.capabilities.screen_brightness","retrievable":false,"parameters":{"token":"SECRET"},"state":{"brightness_level":42,"password":"SECRET"}},
    {"kind":"capabilities","type":"devices.capabilities.range","retrievable":true,"parameters":{"instance":"volume","secret":"SECRET"},"state":{"value":23}},
    {"kind":"properties","type":"devices.properties.event","parameters":{"instance":"voice_activity"},"state":{"value":"private transcript"}},
    {"kind":"capabilities","type":"evil","state":{"value":"SECRET"}},
    {"kind":"capabilities","type":"devices.capabilities.range","parameters":{"instance":"temperature"},"state":{"value":55}}]});
  let out=station_functions(&d,true);assert_eq!(out.len(),3);assert_eq!(out[1]["state"]["value"],23);assert!(out[0]["state"]["brightness_level"].is_null());assert!(out[2]["state"]["value"].is_null());let json=serde_json::to_string(&out).unwrap();assert!(!json.contains("SECRET")&&!json.contains("private transcript"));
  assert!(station_functions(&d,false)[1]["state"]["value"].is_null());
  assert!(station_functions(&json!({"type":"devices.types.light","functions":d["functions"]}),true).is_empty());
 }
}
