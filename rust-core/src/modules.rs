//! Versioned built-in module contract. Modules share the controller, SQLite,
//! account policy and vault. External executable plugins are not loaded.
use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json,Value};
use crate::esphome_store;

#[derive(Serialize)]
struct Module{
    id:&'static str, name:&'static str, mode:&'static str,
    capabilities:&'static [&'static str], admin_only:bool,
}
const MODULES:&[Module]=&[
    Module{id:"core",name:"Ядро",mode:"builtin",capabilities:&["auth","storage","updates"],admin_only:false},
    Module{id:"tuya_wifi",name:"Tuya Wi-Fi",mode:"builtin",capabilities:&["discovery","read","profile_guarded_control"],admin_only:false},
    Module{id:"zigbee",name:"Zigbee",mode:"builtin",capabilities:&["read","profile_guarded_control"],admin_only:false},
    Module{id:"esphome",name:"ESPHome",mode:"limited",capabilities:&["discovery","encrypted_native","read","history","alerts","map","explicit_switch_allowlist"],admin_only:true},
    Module{id:"cloud",name:"Яндекс и облако",mode:"limited",capabilities:&["import","cached_read","oauth_sync","station_diagnostics"],admin_only:false},
    Module{id:"automation",name:"Автоматизации",mode:"limited",capabilities:&["alerts","compound_rules","guarded_schedules","scenario_simulation"],admin_only:true},
    Module{id:"energy",name:"Энергомониторинг",mode:"builtin",capabilities:&["read","history","topology","cost_estimate"],admin_only:false},
    Module{id:"map",name:"Карта",mode:"builtin",capabilities:&["plans","device_links","camera_fov"],admin_only:true},
    Module{id:"frigate",name:"Камеры",mode:"external_read_only",capabilities:&["frigate_status","camera_inventory","camera_fps","camera_frame"],admin_only:true},
    Module{id:"mobile",name:"Мобильный интерфейс",mode:"builtin",capabilities:&["pwa","api_v1"],admin_only:false},
];
/// Read-only counts from the current controller epoch, no extra I/O.
pub(crate) fn status(c:&Connection,since:Option<i64>,now:i64)->Result<Value>{
    let (wifi,wifi_fresh):(i64,i64)=c.query_row("SELECT count(*),COALESCE(sum(CASE WHEN ?1 IS NULL THEN 0 WHEN d.category='wg2' THEN EXISTS(SELECT 1 FROM zigbee_gateways g WHERE g.gateway_id=d.id AND g.result='ok' AND unixepoch(g.checked_at) BETWEEN max(?1,?2-180) AND ?2) ELSE COALESCE(d.connection='online' AND unixepoch(d.checked_at) BETWEEN max(?1,?2-90) AND ?2,0) END),0) FROM devices d",rusqlite::params![since,now],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let (zigbee,zigbee_fresh):(i64,i64)=c.query_row("SELECT count(*),COALESCE(sum(CASE WHEN ?1 IS NULL THEN 0 ELSE COALESCE(n.online=1 AND g.result='ok' AND unixepoch(g.checked_at) BETWEEN max(?1,?2-180) AND ?2,0) END),0) FROM zigbee_nodes n LEFT JOIN zigbee_gateways g ON g.gateway_id=n.gateway_id JOIN devices d ON d.id=n.gateway_id AND d.category='wg2'",rusqlite::params![since,now],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let (esp,esp_fresh):(i64,i64)=if esphome_store::exists(c)?{c.query_row("SELECT count(*),COALESCE(sum(CASE WHEN ?1 IS NULL THEN 0 ELSE online=1 AND checked BETWEEN max(?1,?2-180) AND ?2 END),0) FROM esphome_nodes",rusqlite::params![since,now],|r|Ok((r.get(0)?,r.get(1)?)))?}else{(0,0)};
    Ok(json!({"live":since.is_some(),"wifi":{"registered":wifi,"confirmed_connection":wifi_fresh},"zigbee":{"registered":zigbee,"confirmed_gateway_status":zigbee_fresh,"alarm_semantics_verified":false},"esphome":{"registered":esp,"confirmed_connection":esp_fresh}}))
}
pub(crate) fn catalog(admin:bool)->Value{
    json!({"contract_version":1,"external_plugins":false,"driver_catalog":if admin{crate::device_drivers::catalog()}else{Value::Null},"modules":MODULES.iter().filter(|m|admin||!m.admin_only).collect::<Vec<_>>()})
}
/// Explicit projection, not the registry's raw IP/firmware/key fields.
pub(crate) fn esphome_nodes(c:&Connection,admin:bool,live_since:Option<i64>,now:i64)->Result<Vec<Value>>{
    if !admin{return Ok(vec![])}
    Ok(esphome_store::listing(c,now)?.into_iter().map(|n|{
        let fresh=live_since.is_some_and(|s|n["online"]==true&&n["checked"].as_i64().is_some_and(|t|t>=s));
        let entities=n["entities"].as_array().into_iter().flatten().map(|e|{
            let valid=fresh&&live_since.is_some_and(|s|e["ts"].as_i64().is_some_and(|t|t>=s));
            json!({"key":e["key"],"name":e["name"],"kind":e["kind"],"unit":e["unit"],"class":e["class"],"value":if valid{e["value"].clone()}else{Value::Null}})
        }).collect::<Vec<_>>();
        json!({"id":n["source_key"],"name":n["name"],"online":fresh,"fresh":fresh,"updated_at":if fresh{n["checked"].clone()}else{Value::Null},"entities":entities,"read_only":true})
    }).collect())
}
pub(crate) fn esphome_devices(c:&Connection,admin:bool,live_since:Option<i64>,now:i64)->Result<Vec<Value>>{
    Ok(esphome_nodes(c,admin,live_since,now)?.into_iter().map(|n|{
        let metrics=n["entities"].as_array().into_iter().flatten().filter(|e|e["value"].as_f64().is_some_and(f64::is_finite)).map(|e|json!({"id":e["key"],"label":e["name"],"unit":e["unit"],"kind":e["kind"],"class":e["class"],"value":e["value"]})).collect::<Vec<_>>();
        let climate=n["entities"].as_array().is_some_and(|a|a.iter().any(|e|e["kind"]=="sensor"&&matches!(e["class"].as_str(),Some("temperature"|"humidity"))));
        json!({"id":n["id"],"name":n["name"],"location":"","kind":if climate{"esphome_climate"}else{"esphome_node"},"transport":"esphome","online":n["online"],"fresh":n["fresh"],"updated_at":n["updated_at"],"metrics":metrics,"relay":null,"actions":{"switch":false}})
    }).collect())
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn status_distinguishes_gateway_connection_and_preview(){
        let c=Connection::open_in_memory().unwrap();c.execute_batch(include_str!("schema22.sql")).unwrap();
        c.execute("INSERT INTO devices(id,name,protocol,category,connection) VALUES('g','hub','3.5','wg2','offline')",[]).unwrap();
        c.execute("INSERT INTO zigbee_gateways VALUES('g',datetime(9990,'unixepoch'),'ok')",[]).unwrap();
        c.execute("INSERT INTO zigbee_nodes(gateway_id,cid,name,online) VALUES('g','n','child',1)",[]).unwrap();
        let v=status(&c,Some(9000),10000).unwrap();assert_eq!(v["wifi"]["confirmed_connection"],1);assert_eq!(v["zigbee"]["confirmed_gateway_status"],1);
        assert_eq!(v["zigbee"]["alarm_semantics_verified"],false);
        assert_eq!(status(&c,None,10000).unwrap()["wifi"]["confirmed_connection"],0);
        assert_eq!(status(&c,Some(9991),10000).unwrap()["zigbee"]["confirmed_gateway_status"],0);
    }
    #[test]fn module_ids_unique_and_role_filtered(){
        let admin=catalog(true);let viewer=catalog(false);
        let ids=admin["modules"].as_array().unwrap().iter().map(|v|v["id"].as_str().unwrap()).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(ids.len(),MODULES.len());assert!(ids.contains("esphome"));assert!(ids.contains("frigate"));assert!(!viewer["modules"].as_array().unwrap().iter().any(|v|v["id"]=="frigate"));
        assert!(!viewer["modules"].as_array().unwrap().iter().any(|v|v["id"]=="esphome"));
        assert_eq!(admin["external_plugins"],false);
    }
}
