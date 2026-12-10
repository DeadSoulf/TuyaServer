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
pub(crate) fn catalog(admin:bool)->Value{
    json!({"contract_version":1,"external_plugins":false,"modules":MODULES.iter().filter(|m|admin||!m.admin_only).collect::<Vec<_>>()})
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
    #[test]fn module_ids_unique_and_role_filtered(){
        let admin=catalog(true);let viewer=catalog(false);
        let ids=admin["modules"].as_array().unwrap().iter().map(|v|v["id"].as_str().unwrap()).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(ids.len(),MODULES.len());assert!(ids.contains("esphome"));assert!(ids.contains("frigate"));assert!(!viewer["modules"].as_array().unwrap().iter().any(|v|v["id"]=="frigate"));
        assert!(!viewer["modules"].as_array().unwrap().iter().any(|v|v["id"]=="esphome"));
        assert_eq!(admin["external_plugins"],false);
    }
}
