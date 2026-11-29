use rusqlite::Connection;
use std::{path::PathBuf, time::{SystemTime, UNIX_EPOCH}};
use tuyaserver_core::{access::Policy, storage::Storage};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("tuyaserver-rust-{}-{nonce}.sqlite", std::process::id()));
        let db = Connection::open(&path).unwrap();
        db.execute_batch("
            PRAGMA user_version=22;
            CREATE TABLE admin(id INTEGER PRIMARY KEY,password TEXT);
            INSERT INTO admin VALUES(1,'test');
            CREATE TABLE users(username TEXT PRIMARY KEY,role TEXT,enabled INTEGER);
            INSERT INTO users VALUES('member','operator',1),('guest','viewer',1),('disabled','operator',0),('empty','operator',1);
            CREATE TABLE family_access(username TEXT,source TEXT,level TEXT);
            INSERT INTO family_access VALUES('member','wifi:light','control'),('member','zigbee:hub/node','view'),('member','yandex:hidden','view'),('guest','wifi:light','control');
            CREATE TABLE device_favorites(source TEXT PRIMARY KEY);
            INSERT INTO device_favorites VALUES('wifi:light'),('wifi:hidden');
            CREATE TABLE user_favorites(username TEXT,source TEXT,PRIMARY KEY(username,source));
            INSERT INTO users VALUES('otheradmin','admin',1);
            INSERT INTO user_favorites VALUES('member','wifi:light'),('member','wifi:hidden'),('member','zigbee:hub/node'),('member','yandex:hidden'),('member','yandex:selected'),('guest','wifi:light'),('otheradmin','wifi:hidden'),('disabled','wifi:light');
            CREATE TABLE yandex_visible(cloud_id TEXT);
            INSERT INTO yandex_visible VALUES('selected');
            INSERT INTO family_access VALUES('member','yandex:selected','view');
            CREATE TABLE system_timezone(id INTEGER PRIMARY KEY,name TEXT);
            INSERT INTO system_timezone VALUES(1,'Asia/Tokyo');
            CREATE TABLE devices(id TEXT PRIMARY KEY,name TEXT,category TEXT,connection TEXT,checked_at TEXT,local_key BLOB,dps TEXT,address TEXT);
            INSERT INTO devices VALUES('light','Light','dlq','online',NULL,X'01','secret-dp','192.0.2.4'),('hidden','Hidden','dlq',NULL,NULL,X'02','secret-dp','192.0.2.5'),('hub','Hub','wg2','online',NULL,NULL,NULL,NULL);
            CREATE TABLE device_labels(source TEXT PRIMARY KEY,alias TEXT,location TEXT);
            INSERT INTO device_labels VALUES('wifi:light','Renamed light','Living room');
            CREATE TABLE zigbee_nodes(gateway_id TEXT,cid TEXT,name TEXT,online INTEGER,read_at TEXT);
            INSERT INTO zigbee_nodes VALUES('hub','node','Sensor',1,NULL);
        ").unwrap();
        Self(path)
    }
}
impl Drop for Fixture { fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); } }

#[test]
fn schema_and_permissions() {
    let f = Fixture::new();
    let mut storage = Storage::open(&f.0).unwrap();
    let report = storage.check().unwrap();
    assert_eq!(report.schema_version, 22);
    assert_eq!(report.local_devices, 3);
    assert_eq!(report.zigbee_nodes, 1);
    assert_eq!(storage.timezone().unwrap(), "Asia/Tokyo");
    assert_eq!(storage.local_inventory("admin").unwrap().len(), 4);
    let member = storage.local_inventory("member").unwrap();
    assert_eq!(member.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["wifi:light", "zigbee:hub/node"]);
    assert_eq!(member[0].name, "Renamed light");
    assert_eq!(member[0].location, "Living room");
    assert_eq!(storage.local_inventory("guest").unwrap().len(), 1);
    assert!(storage.local_inventory("empty").unwrap().is_empty());
    assert!(storage.local_inventory("disabled").is_err());
    assert!(storage.local_inventory("unknown").is_err());
    let json = serde_json::to_string(&member).unwrap();
    for secret in ["secret-dp","192.0.2.","local_key","password","dps"] { assert!(!json.contains(secret)); }
    let db = Connection::open(&f.0).unwrap();
    let p = Policy::load(&db, "member").unwrap();
    assert!(p.control_granted("wifi:light"));
    assert!(!p.control_granted("zigbee:hub/node"));
    assert!(!p.can_view("yandex:hidden"));
    assert!(!Policy::load(&db, "guest").unwrap().control_granted("wifi:light"));
}

#[test]
fn wrong_schema_and_missing_file_fail() {
    let f = Fixture::new();
    Connection::open(&f.0).unwrap().pragma_update(None, "user_version", 23).unwrap();
    assert!(Storage::open(&f.0).is_err());
    let missing = f.0.with_extension("missing");
    assert!(Storage::open(&missing).is_err());
    assert!(!missing.exists());
}

#[test]
fn favorites_respect_account_and_current_acl() {
    let f = Fixture::new();
    let mut storage = Storage::open(&f.0).unwrap();
    assert_eq!(storage.favorites("admin").unwrap().sources, vec!["wifi:hidden", "wifi:light"]);
    assert_eq!(storage.favorites("otheradmin").unwrap().sources, vec!["wifi:hidden"]);
    let member = storage.favorites("member").unwrap();
    assert_eq!(member.sources, vec!["wifi:light", "yandex:selected", "zigbee:hub/node"]);
    assert_eq!(serde_json::to_value(&member).unwrap(), serde_json::json!({"sources":["wifi:light","yandex:selected","zigbee:hub/node"]}));
    assert_eq!(storage.favorites("guest").unwrap().sources, vec!["wifi:light"]);
    assert!(storage.favorites("empty").unwrap().sources.is_empty());
    assert!(storage.favorites("disabled").is_err());
    assert!(storage.favorites("unknown").is_err());
    Connection::open(&f.0).unwrap().execute("DELETE FROM family_access WHERE username=?1 AND source=?2", ["member", "wifi:light"]).unwrap();
    assert_eq!(storage.favorites("member").unwrap().sources, vec!["yandex:selected", "zigbee:hub/node"]);
}
