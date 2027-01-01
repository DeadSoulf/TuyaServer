//! Registration on an explicitly enabled isolated admin DB. Never contacts hardware.
use super::*;
use super::settings::{mutate,bad,conflict};
use rusqlite::params;
use crate::{control::Network,vault::Vault};
use std::net::Ipv4Addr;
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
pub(in crate::http) struct Device{id:String,name:String,address:String,version:String,#[serde(default)]local_key:String,#[serde(default)]new_only:bool}
fn id(s:&str)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))}
pub(super) fn networks()->Result<Vec<Network>>{
    let raw=std::env::var("TUYA_NETWORKS")?;
    let n=raw.split(',').filter(|s|!s.trim().is_empty()).map(|s|Network::parse(s.trim()).ok_or_else(||anyhow::anyhow!("invalid network"))).collect::<Result<Vec<_>>>()?;
    if n.is_empty(){anyhow::bail!("empty network")}Ok(n)
}
async fn save(State(app):State<Shared>,h:HeaderMap,Json(b):Json<Device>)->ApiResult{
    mutate(app,h,true,move|app,c,_|save_device(app,c,b,false)).await
}
pub(in crate::http) fn save_device(app:&App,c:&Connection,mut b:Device,new_only:bool)->ApiResult{
        let key=zeroize::Zeroizing::new(std::mem::take(&mut b.local_key));
        let name=b.name.trim();
        if !id(&b.id)||name.is_empty()||name.chars().count()>100||name.chars().any(char::is_control)||!matches!(b.version.as_str(),"3.4"|"3.5")||!key.is_empty()&&key.len()!=16{return Err(bad())}
        let address:Ipv4Addr=b.address.parse().map_err(|_|bad())?;
        if !crate::edge_transport::allowed_device_address(&networks().map_err(|_|bad())?,&b.id,address){return Err(bad())}
        let addr=address.to_string();
        if (new_only||b.new_only)&&c.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1)",[&b.id],|r|r.get::<_,bool>(0)).map_err(internal)?{return Err(conflict())}

        if c.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id!=?1 AND address=?2)",params![b.id,addr],|r|r.get::<_,bool>(0)).map_err(internal)?{return Err(conflict())}
        let encrypted=if key.is_empty(){None}else{
            let parent=app.db.parent().ok_or_else(bad)?;
            let v=Vault::open(&parent.join("master.key")).map_err(internal)?;
            Some(v.encrypt_local(key.as_bytes()).map_err(internal)?)
        };
        // Only Wi-Fi registry identity is changed; no profile or control grant is assigned.
        if c.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND protocol!='wifi')",[&b.id],|r|r.get::<_,bool>(0)).map_err(internal)?{return Err(bad())}
        c.execute("INSERT INTO devices(id,name,protocol,address,version,local_key) VALUES(?1,?2,'wifi',?3,?4,?5) ON CONFLICT(id) DO UPDATE SET name=excluded.name,address=excluded.address,version=excluded.version,local_key=COALESCE(excluded.local_key,devices.local_key),dps=NULL,connection=NULL,checked_at=NULL,switches=NULL,last_seen=NULL",params![b.id,name,addr,b.version,encrypted]).map_err(internal)?;
        // A server-observed, exact and short-lived discovery candidate is kept
        // separately from native identity; it can never authorize a write.
        if let Some(h)=app.discovery_hints.lock().map_err(|_|internal("discovery hints lock"))?.find(&b.id,&addr,&b.version){
            crate::driver_hints::remember(c,&h).map_err(internal)?;
        }
        // A gateway registry edit invalidates the old child observations.
        c.execute("UPDATE zigbee_nodes SET online=NULL,read_result=NULL,read_at=NULL WHERE gateway_id=?1",[&b.id]).map_err(internal)?;
        c.execute("DELETE FROM zigbee_gateways WHERE gateway_id=?1",[&b.id]).map_err(internal)?;
        c.execute("INSERT INTO events(message) VALUES(?1)",[format!("Rust pilot: сохранено устройство {}",b.id)]).map_err(internal)?;
        c.execute("DELETE FROM events WHERE id<(SELECT MAX(id)-1000 FROM events)",[]).map_err(internal)?;
        Ok(Json(json!({"ok":true})))
}
async fn remove(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(did):axum::extract::Path<String>,Json(_):Json<Empty>)->ApiResult{
    mutate(app,h,true,move|_,c,_|{
        if !id(&did){return Err(bad())}
        let source=format!("wifi:{did}");
        // Refuse deletion of dependencies rather than silently deleting history, grants or child devices.
        let used:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM zigbee_nodes WHERE gateway_id=?1) OR EXISTS(SELECT 1 FROM device_links WHERE target_id=?1 OR gateway_id=?1) OR EXISTS(SELECT 1 FROM energy_topology WHERE root_id=?1 OR EXISTS(SELECT 1 FROM json_each(parents) WHERE key=?1 OR value=?1)) OR EXISTS(SELECT 1 FROM alert_rules WHERE source=?2) OR EXISTS(SELECT 1 FROM family_access WHERE source=?2) OR EXISTS(SELECT 1 FROM outdoor_readings WHERE root_id=?1) OR EXISTS(SELECT 1 FROM device_favorites WHERE source=?2) OR EXISTS(SELECT 1 FROM user_favorites WHERE source=?2) OR EXISTS(SELECT 1 FROM device_labels WHERE source=?2) OR EXISTS(SELECT 1 FROM card_preferences WHERE source=?2) OR EXISTS(SELECT 1 FROM device_order WHERE EXISTS(SELECT 1 FROM json_each(keys_json) WHERE value=?2))",params![did,source],|r|r.get(0)).map_err(internal)?;
        if used{return Err(conflict())}
        if c.execute("DELETE FROM devices WHERE id=?1",[&did]).map_err(internal)?!=1{return Err(ApiError(StatusCode::NOT_FOUND,"Устройство не найдено"))}
        crate::driver_hints::forget(c,&did).map_err(internal)?;
        c.execute("INSERT INTO events(message) VALUES(?1)",[format!("Rust pilot: удалено устройство {did}")]).map_err(internal)?;
        c.execute("DELETE FROM events WHERE id<(SELECT MAX(id)-1000 FROM events)",[]).map_err(internal)?;
        Ok(Json(json!({"ok":true})))
    }).await
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Import{devices:Vec<Value>}
async fn import(State(app):State<Shared>,h:HeaderMap,Json(mut b):Json<Import>)->ApiResult{
    mutate(app,h,true,move|app,c,_|{
        if b.devices.len()>32{return Err(bad())}
        let vault=Vault::open(&app.db.parent().ok_or_else(bad)?.join("master.key")).map_err(internal)?;
        let mut imported=0;let mut skipped=0;let mut seen=std::collections::BTreeSet::new();
        for v in &mut b.devices{
            let key=zeroize::Zeroizing::new(v["key"].as_str().map(str::to_owned).or_else(||v["local_key"].as_str().map(str::to_owned)).unwrap_or_default());
            for k in ["key","local_key"]{if let Some(Value::String(mut x))=v.get_mut(k).map(std::mem::take){use zeroize::Zeroize;x.zeroize()}}
            let Some(did)=v["id"].as_str().filter(|s|id(s))else{skipped+=1;continue};
            if key.len()!=16||!seen.insert(did.to_owned()){skipped+=1;continue}
            if c.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND protocol!='wifi')",[did],|r|r.get::<_,bool>(0)).map_err(internal)?{skipped+=1;continue}
            let name=v["name"].as_str().filter(|s|!s.trim().is_empty()&&s.chars().count()<=100&&!s.chars().any(char::is_control)).unwrap_or(did);
            let encrypted=vault.encrypt_local(key.as_bytes()).map_err(internal)?;
            // Import credentials, not externally claimed profiles or network addresses.
            c.execute("INSERT INTO devices(id,name,protocol,local_key) VALUES(?1,?2,'wifi',?3) ON CONFLICT(id) DO UPDATE SET local_key=excluded.local_key,dps=NULL,connection=NULL,checked_at=NULL,last_seen=NULL,switches=NULL",params![did,name,encrypted]).map_err(internal)?;
            c.execute("UPDATE zigbee_nodes SET online=NULL,read_at=NULL,read_result=NULL WHERE gateway_id=?1",[did]).map_err(internal)?;
            c.execute("DELETE FROM zigbee_gateways WHERE gateway_id=?1",[did]).map_err(internal)?;
            imported+=1;
        }
        c.execute("INSERT INTO events(message) VALUES(?1)",[format!("Rust pilot: импорт ключей {imported}, пропущено {skipped}")]).map_err(internal)?;
        Ok(Json(json!({"imported":imported,"skipped":skipped})))
    }).await
}
pub(in crate::http) fn scan_allowed(production:bool,admin_write:bool,role:&str,isolated:bool,preview_enabled:bool)->bool{
    role=="admin"&&admin_write&&(production||isolated&&preview_enabled)
}
fn scan_access(app:&App,c:&Connection,h:&HeaderMap)->std::result::Result<crate::auth::PublicAccount,ApiError>{
    let u=principal(app,c,h)?.ok_or_else(unauth)?;
    if !scan_allowed(app.production,app.admin_write,&u.role,app.preference_lock.is_some()&&app.live_since.is_none(),
        std::env::var("TUYA_PREVIEW_PASSIVE_SCAN").as_deref()==Ok("1")){return Err(denied())}
    Ok(u)
}
pub(in crate::http) fn scan_networks()->std::result::Result<Vec<Network>,ApiError>{
    networks().map_err(|_|ApiError(StatusCode::BAD_REQUEST,"Настройте разрешённую локальную сеть (TUYA_NETWORKS)"))
}
async fn scan(State(app):State<Shared>,h:HeaderMap,Json(_):Json<Empty>)->ApiResult{
    work(app,move|app,db|{
        let u=scan_access(&app,db.connection(),&h)?;
        let data=crate::discovery::scan(&scan_networks()?).map_err(|_|ApiError(StatusCode::CONFLICT,"UDP-поиск занят или недоступен"))?;
        if principal(&app,db.connection(),&h)?.as_ref()!=Some(&u){return Err(denied())}
        let rows=annotate_local(db.connection(),data,false).map_err(internal)?;
        remember_scan(&app,&rows)?;
        Ok(Json(json!(rows)))
    }).await
}
pub(in crate::http) fn remember_scan(app:&App,rows:&[Value])->std::result::Result<(),ApiError>{
    app.discovery_hints.lock().map_err(|_|internal("discovery hints lock"))?.replace(rows);Ok(())
}
/// Discovery hints are not proof of ownership. Never update native identity from an advertisement.
pub(in crate::http) fn annotate_local(c:&Connection,mut rows:Vec<Value>,esp:bool)->Result<Vec<Value>>{
    use rusqlite::OptionalExtension;
    let available=!esp||crate::esphome_store::exists(c)?;
    let lookup=if esp{"SELECT address FROM esphome_nodes WHERE id=?1"}else{"SELECT address FROM devices WHERE id=?1 AND protocol='wifi'"};
    let collision=if esp{"SELECT EXISTS(SELECT 1 FROM esphome_nodes WHERE address=?2 AND id!=?1)"}else{
        "SELECT EXISTS(SELECT 1 FROM devices WHERE (address=?2 AND id!=?1) OR (id=?1 AND protocol!='wifi'))"
    };
    let key=if esp{"mac"}else{"id"};
    let mut addresses=std::collections::BTreeMap::new();
    for row in &rows{
        if let (Some(ip),Some(did))=(row["address"].as_str(),row[key].as_str()){
            addresses.entry(ip.to_owned()).or_insert_with(std::collections::BTreeSet::new).insert(did.to_owned());
        }
    }
    for row in &mut rows{
        let did=row[key].as_str().filter(|s|id(s)).unwrap_or("");
        let ip=row["address"].as_str().unwrap_or("");
        let stored:Option<Option<String>>=if available&&!did.is_empty(){
            c.query_row(lookup,[did],|r|r.get(0)).optional()?
        }else{None};
        let occupied=addresses.get(ip).is_some_and(|s|s.len()>1)
            ||available&&c.query_row(collision,params![did,ip],|r|r.get::<_,bool>(0))?;
        let state=if occupied{"address_conflict"}else if did.is_empty(){"unknown"}
            else if stored.is_none(){"new"}
            else if stored.as_ref().and_then(|s|s.as_deref())==Some(ip){"added"}
            else{"address_changed"};
        let reg=json!({"state":state,"id":stored.as_ref().map(|_|did),"stored_address":stored.flatten()});
        row["registry"]=reg;
        if !esp{
            // The advertisement is NOT trusted identity. Show a possible driver
            // in the selection list. Only explicit registry addition may persist it separately.
            let product=row["product"].as_str().filter(|v|id(v)).unwrap_or("");
            let candidate=crate::device_drivers::wifi_candidate("", "",product);
            row["driver_hint"]=crate::device_drivers::descriptor(candidate,true);
        }
    }
    Ok(rows)
}
/// Accept only fresh passive advertisements observed by this server.
async fn merge(State(app):State<Shared>,h:HeaderMap,Json(_):Json<Empty>)->ApiResult{
    work(app,move|app,db|{
        let u=scan_access(&app,db.connection(),&h)?;
        if !app.writes_allowed(){return Err(denied())}
        let nets=scan_networks()?;
        let rows=crate::discovery::scan(&nets).map_err(|_|ApiError(StatusCode::CONFLICT,"UDP-поиск занят или недоступен"))?;
        // No controller lock during passive listening; serialize only the registry transaction.
        let _guard=app.write_guard()?;
        let mut cache=crate::cache::Cache::open(&app.db).map_err(internal)?;
        let tx=cache.writer().transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(internal)?;
        if principal(&app,&tx,&h)?.as_ref()!=Some(&u){return Err(denied())}
        let added=merge_new(&tx,&rows,&nets).map_err(internal)?;
        tx.commit().map_err(internal)?;
        Ok(Json(json!({"found":rows.len(),"added":added,"recovered":0,"verified":false,"recovery":"authenticated background worker only"})))
    }).await
}
fn merge_new(c:&Connection,rows:&[Value],nets:&[Network])->Result<usize>{
    let mut added=0;
    let tagged=annotate_local(c,rows.iter().take(256).cloned().collect(),false)?;
    for row in tagged.iter().filter(|r|r["registry"]["state"]=="new"){
        let Some(did)=row["id"].as_str().filter(|s|id(s))else{continue};
        let Some(address)=row["address"].as_str().and_then(|s|s.parse::<Ipv4Addr>().ok()).filter(|a|nets.iter().any(|n|n.contains(*a)))else{continue};
        let Some(version)=row["version"].as_str().filter(|v|matches!(*v,"3.4"|"3.5"))else{continue};
        // Do not adopt untrusted profile metadata or modify any existing identity.
        let inserted=c.execute("INSERT INTO devices(id,name,protocol,address,version) SELECT ?1,?1,'wifi',?2,?3 WHERE NOT EXISTS(SELECT 1 FROM devices WHERE id=?1 OR address=?2)",params![did,address.to_string(),version])?;
        added+=inserted;
        if inserted==1{if let Some(h)=crate::driver_hints::Hint::from_row(row){crate::driver_hints::remember(c,&h)?;}}
    }Ok(added)
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn production_discovery_admin_only(){
        assert!(scan_allowed(true,true,"admin",false,false));
        assert!(!scan_allowed(true,true,"viewer",false,true));
        assert!(!scan_allowed(true,false,"admin",false,true));
        assert!(!scan_allowed(false,true,"admin",true,false));
        assert!(!scan_allowed(false,true,"admin",false,true));
        assert!(scan_allowed(false,true,"admin",true,true));
    }
    #[test]fn local_identity_and_conflicts(){
        let c=Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE devices(id TEXT PRIMARY KEY,protocol TEXT,address TEXT); INSERT INTO devices VALUES('known','wifi','192.0.2.1');CREATE TABLE esphome_nodes(id TEXT PRIMARY KEY,address TEXT);INSERT INTO esphome_nodes VALUES('aabbccddeeff','192.0.2.8');").unwrap();
        let rows=annotate_local(&c,vec![
            json!({"id":"known","address":"192.0.2.1"}),json!({"id":"known","address":"192.0.2.2"}),
            json!({"id":"a","address":"192.0.2.3"}),json!({"id":"b","address":"192.0.2.3"}),
            json!({"id":"c","address":"192.0.2.4"})],false).unwrap();
        assert_eq!(rows[0]["registry"]["state"],"added");
        assert_eq!(rows[1]["registry"]["state"],"address_changed");
        assert_eq!(rows[1]["registry"]["stored_address"],"192.0.2.1");
        assert_eq!(rows[2]["registry"]["state"],"address_conflict");
        assert_eq!(rows[3]["registry"]["state"],"address_conflict");
        assert_eq!(rows[4]["registry"]["state"],"new");
        let nodes=annotate_local(&c,vec![json!({"mac":"aabbccddeeff","address":"192.0.2.9"}),json!({"address":"192.0.2.8"}),json!({"address":"192.0.2.7"})],true).unwrap();
        assert_eq!(nodes[0]["registry"]["state"],"address_changed");
        assert_eq!(nodes[1]["registry"]["state"],"address_conflict");
        assert_eq!(nodes[2]["registry"]["state"],"unknown");
    }
    #[test]fn discovery_driver_hint_persists_separately_from_native_identity(){
        let c=Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE devices(id TEXT PRIMARY KEY,name TEXT,protocol TEXT,address TEXT,version TEXT,local_key BLOB,product TEXT);").unwrap();
        let rows=vec![json!({"id":"x","address":"192.0.2.4","version":"3.5","product":"jdj6ccklup7btq3a"})];
        let tagged=annotate_local(&c,rows.clone(),false).unwrap();
        assert_eq!(tagged[0]["driver_hint"]["id"],"tuya.sy1");
        assert_eq!(tagged[0]["driver_hint"]["control_eligible"],false);
        assert_eq!(merge_new(&c,&rows,&[Network::parse("192.0.2.0/24").unwrap()]).unwrap(),1);
        assert_eq!(c.query_row("SELECT product FROM devices WHERE id='x'",[],|r|r.get::<_,Option<String>>(0)).unwrap(),None);
        assert_eq!(c.query_row("SELECT product FROM device_driver_hints WHERE device_id='x'",[],|r|r.get::<_,String>(0)).unwrap(),"jdj6ccklup7btq3a");
    }
    #[test]fn merge_never_overwrites_or_assigns_keys(){
        let c=Connection::open_in_memory().unwrap();c.execute_batch("CREATE TABLE devices(id TEXT PRIMARY KEY,name TEXT,protocol TEXT,address TEXT,version TEXT,local_key BLOB,product TEXT); INSERT INTO devices VALUES('known','known','wifi','192.0.2.2','3.4',X'01','existing');").unwrap();
        let net=[Network::parse("192.0.2.0/24").unwrap()];
        let rows=[json!({"id":"known","address":"192.0.2.3","version":"3.5"}),json!({"id":"duplicate","address":"192.0.2.2","version":"3.5"}),json!({"id":"bad","address":"127.0.0.1","version":"3.5"}),json!({"id":"new","address":"192.0.2.4","version":"3.5","product":"untrusted","key":"secret"})];
        assert_eq!(merge_new(&c,&rows,&net).unwrap(),1);
        let (key,product):(Option<Vec<u8>>,Option<String>)=c.query_row("SELECT local_key,product FROM devices WHERE id='new'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert!(key.is_none()&&product.is_none());assert_eq!(merge_new(&c,&rows,&net).unwrap(),0);
    }
}
pub(super) fn routes()->Router<Shared>{Router::new().route("/api/devices",post(save)).route("/api/devices/{did}/delete",post(remove)).route("/api/import",post(import)).route("/api/scan",post(scan)).route("/api/discovery/merge",post(merge))}
