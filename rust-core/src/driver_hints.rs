//! Untrusted passive advertisement hints, separate from authenticated native identity.
//! No key, control grant, trusted product or model is written here.
use rusqlite::{Connection,params};
use serde_json::Value;
use std::{collections::BTreeMap,net::Ipv4Addr,time::{Duration,Instant}};

#[derive(Clone,Debug)]
pub(crate) struct Hint{pub id:String,pub address:String,pub version:String,pub product:String}
fn identifier(s:&str)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))}
impl Hint{
    pub(crate) fn from_row(row:&Value)->Option<Self>{
        if row["registry"]["state"]!="new"&&row["registry"]["state"]!="added"{return None}
        let id=row["id"].as_str().filter(|v|identifier(v))?;
        let address=row["address"].as_str()?.parse::<Ipv4Addr>().ok()?.to_string();
        let version=row["version"].as_str().filter(|v|matches!(*v,"3.4"|"3.5"))?;
        let product=row["product"].as_str().filter(|v|identifier(v))?;
        crate::device_drivers::wifi_candidate("","",product)?;
        Some(Self{id:id.into(),address,version:version.into(),product:product.into()})
    }
}
#[derive(Default)]
pub(crate) struct Pending{rows:BTreeMap<String,Hint>,scanned:Option<Instant>}
impl Pending{
    pub(crate) fn replace(&mut self,rows:&[Value]){
        self.rows.clear();self.scanned=Some(Instant::now());
        for h in rows.iter().take(256).filter_map(Hint::from_row){self.rows.insert(h.id.clone(),h);}
    }
    pub(crate) fn find(&self,id:&str,address:&str,version:&str)->Option<Hint>{
        self.find_at(id,address,version,Instant::now())
    }
    fn find_at(&self,id:&str,address:&str,version:&str,now:Instant)->Option<Hint>{
        if self.scanned.is_none_or(|t|now.saturating_duration_since(t)>Duration::from_secs(600)){return None}
        self.rows.get(id).filter(|h|h.address==address&&h.version==version).cloned()
    }
}
pub(crate) fn exists(c:&Connection)->rusqlite::Result<bool>{
    c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='device_driver_hints')",[],|r|r.get(0))
}
pub(crate) fn remember(c:&Connection,h:&Hint)->rusqlite::Result<()>{
    // Created only when an existing, explicitly registered device is matched.
    // Older readers ignore this optional table; the SQLite backup retains it.
    c.execute_batch("CREATE TABLE IF NOT EXISTS device_driver_hints(device_id TEXT PRIMARY KEY REFERENCES devices(id) ON DELETE CASCADE,address TEXT NOT NULL,version TEXT NOT NULL,product TEXT NOT NULL)")?;
    c.execute("INSERT INTO device_driver_hints(device_id,address,version,product) SELECT ?1,?2,?3,?4 WHERE EXISTS(SELECT 1 FROM devices WHERE id=?1 AND address=?2 AND version=?3 AND COALESCE(product,'')='') ON CONFLICT(device_id) DO UPDATE SET address=excluded.address,version=excluded.version,product=excluded.product",params![h.id,h.address,h.version,h.product])?;
    Ok(())
}
pub(crate) fn forget(c:&Connection,id:&str)->rusqlite::Result<()>{
    if exists(c)?{c.execute("DELETE FROM device_driver_hints WHERE device_id=?1",[id])?;}Ok(())
}
#[cfg(test)]mod tests{
    use super::*;use serde_json::json;
    fn sample()->Value{json!({"id":"fixture","address":"192.0.2.4","version":"3.5","product":"jdj6ccklup7btq3a","registry":{"state":"new"}})}
    #[test]fn only_fresh_exact_observation_matches(){
        let mut p=Pending::default();assert!(p.find("fixture","192.0.2.4","3.5").is_none());
        p.replace(&[sample()]);assert!(p.find("fixture","192.0.2.4","3.5").is_some());assert!(p.find("fixture","192.0.2.5","3.5").is_none());assert!(p.find("fixture","192.0.2.4","3.4").is_none());
        assert!(p.find_at("fixture","192.0.2.4","3.5",Instant::now()+Duration::from_secs(601)).is_none());
        let mut conflict=sample();conflict["registry"]["state"]=json!("address_conflict");p.replace(&[conflict]);assert!(p.find("fixture","192.0.2.4","3.5").is_none());
    }
    #[test]fn never_changes_native_identity_and_only_stores_registered_hint(){
        let c=Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE devices(id TEXT PRIMARY KEY,address TEXT,version TEXT,product TEXT,model TEXT,local_key BLOB)").unwrap();
        let h=Hint::from_row(&sample()).unwrap();remember(&c,&h).unwrap();
        assert_eq!(c.query_row("SELECT count(*) FROM device_driver_hints",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        c.execute("INSERT INTO devices VALUES('fixture','192.0.2.4','3.5',NULL,NULL,NULL)",[]).unwrap();remember(&c,&h).unwrap();
        assert_eq!(c.query_row("SELECT product FROM device_driver_hints",[],|r|r.get::<_,String>(0)).unwrap(),h.product);
        assert!(c.query_row("SELECT product IS NULL AND model IS NULL AND local_key IS NULL FROM devices",[],|r|r.get::<_,bool>(0)).unwrap());
        c.execute("UPDATE devices SET product='official'",[]).unwrap();let mut h2=h.clone();h2.product="npz3qtdolailwnw3".into();remember(&c,&h2).unwrap();
        assert_eq!(c.query_row("SELECT product FROM device_driver_hints",[],|r|r.get::<_,String>(0)).unwrap(),h.product);
        forget(&c,"fixture").unwrap();assert_eq!(c.query_row("SELECT count(*) FROM device_driver_hints",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    }
}
