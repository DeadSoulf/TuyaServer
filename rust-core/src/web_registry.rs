//! Registration on an explicitly enabled isolated admin DB. Never contacts hardware.
use super::*;
use super::settings::{mutate,bad,conflict};
use rusqlite::params;
use crate::{control::Network,vault::Vault};
use std::net::Ipv4Addr;
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Device{id:String,name:String,address:String,version:String,#[serde(default)]local_key:String}
fn id(s:&str)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))}
fn networks()->Result<Vec<Network>>{
    let raw=std::env::var("TUYA_NETWORKS")?;
    let n=raw.split(',').filter(|s|!s.trim().is_empty()).map(|s|Network::parse(s.trim()).ok_or_else(||anyhow::anyhow!("invalid network"))).collect::<Result<Vec<_>>>()?;
    if n.is_empty(){anyhow::bail!("empty network")}Ok(n)
}
async fn save(State(app):State<Shared>,h:HeaderMap,Json(mut b):Json<Device>)->ApiResult{
    mutate(app,h,true,move|app,c,_|{
        let key=zeroize::Zeroizing::new(std::mem::take(&mut b.local_key));
        let name=b.name.trim();
        if !id(&b.id)||name.is_empty()||name.chars().count()>100||name.chars().any(char::is_control)||!matches!(b.version.as_str(),"3.4"|"3.5")||!key.is_empty()&&key.len()!=16{return Err(bad())}
        let address:Ipv4Addr=b.address.parse().map_err(|_|bad())?;
        if !networks().map_err(|_|bad())?.iter().any(|n|n.contains(address)){return Err(bad())}
        let addr=address.to_string();
        if c.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id!=?1 AND address=?2)",params![b.id,addr],|r|r.get::<_,bool>(0)).map_err(internal)?{return Err(conflict())}
        let encrypted=if key.is_empty(){None}else{
            let parent=app.db.parent().ok_or_else(bad)?;
            let v=Vault::open(&parent.join("master.key")).map_err(internal)?;
            Some(v.encrypt_local(key.as_bytes()).map_err(internal)?)
        };
        // Only Wi-Fi registry identity is changed; no profile or control grant is assigned.
        if c.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND protocol!='wifi')",[&b.id],|r|r.get::<_,bool>(0)).map_err(internal)?{return Err(bad())}
        c.execute("INSERT INTO devices(id,name,protocol,address,version,local_key) VALUES(?1,?2,'wifi',?3,?4,?5) ON CONFLICT(id) DO UPDATE SET name=excluded.name,address=excluded.address,version=excluded.version,local_key=COALESCE(excluded.local_key,devices.local_key),dps=NULL,connection=NULL,checked_at=NULL,switches=NULL,last_seen=NULL",params![b.id,name,addr,b.version,encrypted]).map_err(internal)?;
        // A gateway registry edit invalidates the old child observations.
        c.execute("UPDATE zigbee_nodes SET online=NULL,read_result=NULL,read_at=NULL WHERE gateway_id=?1",[&b.id]).map_err(internal)?;
        c.execute("DELETE FROM zigbee_gateways WHERE gateway_id=?1",[&b.id]).map_err(internal)?;
        c.execute("INSERT INTO events(message) VALUES(?1)",[format!("Rust pilot: сохранено устройство {}",b.id)]).map_err(internal)?;
        c.execute("DELETE FROM events WHERE id<(SELECT MAX(id)-1000 FROM events)",[]).map_err(internal)?;
        Ok(Json(json!({"ok":true})))
    }).await
}
async fn remove(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(did):axum::extract::Path<String>,Json(_):Json<Empty>)->ApiResult{
    mutate(app,h,true,move|_,c,_|{
        if !id(&did){return Err(bad())}
        let source=format!("wifi:{did}");
        // Refuse deletion of dependencies rather than silently deleting history, grants or child devices.
        let used:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM zigbee_nodes WHERE gateway_id=?1) OR EXISTS(SELECT 1 FROM device_links WHERE target_id=?1 OR gateway_id=?1) OR EXISTS(SELECT 1 FROM energy_topology WHERE root_id=?1 OR EXISTS(SELECT 1 FROM json_each(parents) WHERE key=?1 OR value=?1)) OR EXISTS(SELECT 1 FROM alert_rules WHERE source=?2) OR EXISTS(SELECT 1 FROM family_access WHERE source=?2) OR EXISTS(SELECT 1 FROM outdoor_readings WHERE root_id=?1) OR EXISTS(SELECT 1 FROM device_favorites WHERE source=?2) OR EXISTS(SELECT 1 FROM user_favorites WHERE source=?2) OR EXISTS(SELECT 1 FROM device_labels WHERE source=?2) OR EXISTS(SELECT 1 FROM card_preferences WHERE source=?2) OR EXISTS(SELECT 1 FROM device_order WHERE EXISTS(SELECT 1 FROM json_each(keys_json) WHERE value=?2))",params![did,source],|r|r.get(0)).map_err(internal)?;
        if used{return Err(conflict())}
        if c.execute("DELETE FROM devices WHERE id=?1",[&did]).map_err(internal)?!=1{return Err(ApiError(StatusCode::NOT_FOUND,"Устройство не найдено"))}
        c.execute("INSERT INTO events(message) VALUES(?1)",[format!("Rust pilot: удалено устройство {did}")]).map_err(internal)?;
        c.execute("DELETE FROM events WHERE id<(SELECT MAX(id)-1000 FROM events)",[]).map_err(internal)?;
        Ok(Json(json!({"ok":true})))
    }).await
}
pub(super) fn routes()->Router<Shared>{Router::new().route("/api/devices",post(save)).route("/api/devices/{did}/delete",post(remove))}
