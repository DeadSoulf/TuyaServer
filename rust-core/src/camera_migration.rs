//! Offline, owner-operated camera registry migration. Never prints secret values.
use anyhow::{bail,Result};
use rusqlite::{Connection,OpenFlags,TransactionBehavior,params};
use std::{path::Path,os::unix::fs::MetadataExt};
use crate::vault::Vault;
pub(crate) const TABLE:&str="CREATE TABLE IF NOT EXISTS camera_registry (id TEXT PRIMARY KEY,revision INTEGER NOT NULL,name TEXT NOT NULL,address TEXT NOT NULL,port INTEGER NOT NULL,main_path TEXT NOT NULL,sub_path TEXT NOT NULL,secret BLOB NOT NULL,enabled INTEGER NOT NULL,mode TEXT NOT NULL,days INTEGER NOT NULL,archived INTEGER NOT NULL DEFAULT 0,saved_revision INTEGER NOT NULL DEFAULT 0)";
pub(crate) const DETECTION_TABLE:&str="CREATE TABLE IF NOT EXISTS camera_detection(id TEXT PRIMARY KEY REFERENCES camera_registry(id),settings TEXT NOT NULL)";
#[derive(Clone,Debug,serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DetectionSettings{
 pub threshold:u8,pub contour_area:u16,pub object_score:f64,pub zone_enabled:bool,pub left:f64,pub top:f64,pub right:f64,pub bottom:f64
}
impl Default for DetectionSettings{fn default()->Self{Self{threshold:30,contour_area:10,object_score:0.7,zone_enabled:false,left:0.0,top:0.0,right:1.0,bottom:1.0}}}
impl DetectionSettings{
 pub(crate) fn valid(&self)->bool{
  self.threshold>0&&(1..=1000).contains(&self.contour_area)&&self.object_score.is_finite()&&(0.5..=0.99).contains(&self.object_score)&&
  [self.left,self.top,self.right,self.bottom].iter().all(|v|v.is_finite()&&(0.0..=1.0).contains(v))&&self.right-self.left>=0.01&&self.bottom-self.top>=0.01
 }
 pub(crate) fn project(&self,camera:&mut serde_json::Value,id:&str){
  use serde_json::json;
  camera["motion"]["threshold"]=json!(self.threshold);camera["motion"]["contour_area"]=json!(self.contour_area);
  for label in ["person","car"]{camera["objects"]["filters"][label]["threshold"]=json!(self.object_score);}
  camera["zones"][format!("tuya_{id}")]=json!({"enabled":self.zone_enabled,"coordinates":format!("{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5}",self.left,self.top,self.right,self.top,self.right,self.bottom,self.left,self.bottom),"objects":["person","car"]});
 }
}
fn private(p:&Path)->Result<()>{
 let m=std::fs::symlink_metadata(p)?;
 if !m.is_file()||m.nlink()!=1||m.uid()!=rustix::process::getuid().as_raw()||m.mode()&0o077!=0{bail!("database must be a private regular file")}
 Ok(())
}
fn valid_path(p:&str)->bool{p.starts_with('/')&&!p.starts_with("//")&&p.len()<=512&&p.bytes().all(|b|b.is_ascii_alphanumeric()||b"/-_.~?&=+%:,$;".contains(&b))}
fn path(src:&Vault,dst:&Vault,p:&str,address:&str,port:u16)->Result<String>{
 if p.is_empty(){return Ok(String::new())}
 if let Some((prefix,kind,t))=p.strip_prefix("onvif:").map(|t|("onvif:","onvif-path-v1",t)).or_else(||p.strip_prefix("path:").map(|t|("path:","camera-path-v1",t))){
  let clear=src.camera_secret(t.as_bytes())?;
  let value:serde_json::Value=serde_json::from_slice(&clear).map_err(|_|anyhow::anyhow!("invalid sealed path"))?;
  if value["kind"]!=kind||value["address"]!=address||value["port"]!=port||!value["path"].as_str().is_some_and(valid_path){bail!("sealed path identity mismatch")}
  return Ok(format!("{}{}",prefix,String::from_utf8(dst.encrypt_camera(&clear)?)?))
 }
 if !valid_path(p){bail!("invalid camera path")}
 let value=serde_json::json!({"kind":"camera-path-v1","address":address,"port":port,"path":p});
 let clear=zeroize::Zeroizing::new(serde_json::to_vec(&value)?);
 Ok(format!("path:{}",String::from_utf8(dst.encrypt_camera(&clear)?)?))
}
pub fn migrate(source:&Path,target:&Path)->Result<usize>{
 private(source)?;private(target)?;
 let sm=std::fs::metadata(source)?;let tm=std::fs::metadata(target)?;
 if sm.dev()==tm.dev()&&sm.ino()==tm.ino(){bail!("source and target must differ")}
 let src=Vault::open(&source.parent().ok_or_else(||anyhow::anyhow!("missing source directory"))?.join("master.key"))?;
 let dst=Vault::open(&target.parent().ok_or_else(||anyhow::anyhow!("missing target directory"))?.join("master.key"))?;
 let from=Connection::open_with_flags(source,OpenFlags::SQLITE_OPEN_READ_ONLY|OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
 let mut to=crate::cache::Cache::open(target)?;
 if from.pragma_query_value(None,"user_version",|r|r.get::<_,i64>(0))?!=crate::storage::SCHEMA_VERSION{bail!("unsupported source schema")}
 let tx=to.writer().transaction_with_behavior(TransactionBehavior::Immediate)?;
 tx.execute_batch(TABLE)?;
 let mut q=from.prepare("SELECT id,revision,name,address,port,main_path,sub_path,secret,enabled,mode,days,archived,saved_revision FROM camera_registry ORDER BY id LIMIT 129")?;
 let mut rows=q.query([])?;let mut count=0;
 while let Some(r)=rows.next()?{
  count+=1;if count>128{bail!("camera count limit")}
  let id:String=r.get(0)?;
  if id.len()!=36||!id.starts_with("cam_")||!id[4..].bytes().all(|x|x.is_ascii_hexdigit()&&!x.is_ascii_uppercase()){bail!("invalid camera id")}
  let revision:i64=r.get(1)?;let name:String=r.get(2)?;let address:String=r.get(3)?;let port:u16=r.get(4)?;
  if !address.parse::<std::net::Ipv4Addr>().is_ok_and(|x|x.is_private())||port==0||revision<1{bail!("invalid camera address or revision")}
  let main=path(&src,&dst,&r.get::<_,String>(5)?,&address,port)?;let sub=path(&src,&dst,&r.get::<_,String>(6)?,&address,port)?;
  let clear=src.camera_secret(&r.get::<_,Vec<u8>>(7)?)?;
  #[derive(serde::Deserialize,zeroize::ZeroizeOnDrop)]#[serde(deny_unknown_fields)]struct Credentials{username:String,password:String}
  let credentials:Credentials=serde_json::from_slice(&clear).map_err(|_|anyhow::anyhow!("invalid camera credentials"))?;
  if credentials.username.len()>128||credentials.password.len()>256||credentials.username.chars().any(char::is_control)||credentials.password.chars().any(char::is_control)||credentials.username.is_empty()&&!credentials.password.is_empty(){bail!("invalid camera credentials")}
  let encrypted=dst.encrypt_camera(&clear)?;
  let enabled:bool=r.get(8)?;let mode:String=r.get(9)?;let days:u16=r.get(10)?;let archived:bool=r.get(11)?;let saved:i64=r.get(12)?;
  if main.is_empty()||!matches!(mode.as_str(),"off"|"motion"|"continuous")||!(1..=365).contains(&days)||saved<0||saved>revision{bail!("invalid camera settings")}
  // Abort on any collision; never overwrite an existing registered camera.
  tx.execute("INSERT INTO camera_registry(id,revision,name,address,port,main_path,sub_path,secret,enabled,mode,days,archived,saved_revision) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",params![id,revision,name,address,port,main,sub,encrypted,enabled,mode,days,archived,saved])?;
 }
 let has_options:bool=from.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='camera_options')",[],|r|r.get(0))?;
 if has_options{
  tx.execute_batch("CREATE TABLE IF NOT EXISTS camera_options(id TEXT PRIMARY KEY REFERENCES camera_registry(id),transport TEXT NOT NULL DEFAULT 'rtsp_tcp',detect_objects INTEGER NOT NULL DEFAULT 0)")?;
  let mut q=from.prepare("SELECT id,transport,detect_objects FROM camera_options LIMIT 129")?;let mut rows=q.query([])?;let mut n=0;
  while let Some(r)=rows.next()?{n+=1;if n>128{bail!("options limit")}
   let id:String=r.get(0)?;let t:String=r.get(1)?;let d:bool=r.get(2)?;
   if !matches!(t.as_str(),"rtsp_tcp"|"rtsp_udp"|"http_mjpeg"|"http_flv"|"rtmp"){bail!("invalid camera transport")}
   let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM camera_registry WHERE id=?1)",[&id],|r|r.get(0))?;
   if !exists{bail!("unknown camera options")}
   tx.execute("INSERT INTO camera_options VALUES(?1,?2,?3)",params![id,t,d])?;
  }
 }
 let has_identity:bool=from.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='camera_identity')",[],|r|r.get(0))?;
 if has_identity{
  tx.execute_batch("CREATE TABLE IF NOT EXISTS camera_identity(id TEXT PRIMARY KEY REFERENCES camera_registry(id),mac TEXT NOT NULL)")?;
  let mut q=from.prepare("SELECT id,mac FROM camera_identity LIMIT 129")?;let mut rows=q.query([])?;let mut n=0;
  while let Some(r)=rows.next()?{n+=1;if n>128{bail!("identity limit")}let id:String=r.get(0)?;let mac:String=r.get(1)?;
   let parts=mac.split(':').collect::<Vec<_>>();if parts.len()!=6||parts.iter().any(|p|p.len()!=2||!p.bytes().all(|b|b.is_ascii_hexdigit()&&!b.is_ascii_uppercase())){bail!("invalid MAC")}
   let bytes=parts.iter().map(|p|u8::from_str_radix(p,16)).collect::<std::result::Result<Vec<_>,_>>()?;
   if bytes[0]&1!=0||bytes.iter().all(|b|*b==0)||!tx.query_row("SELECT EXISTS(SELECT 1 FROM camera_registry WHERE id=?1)",[&id],|r|r.get::<_,bool>(0))?{bail!("invalid camera identity")}
   tx.execute("INSERT INTO camera_identity VALUES(?1,?2)",params![id,mac])?;
  }
 }
 let has_detection:bool=from.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='camera_detection')",[],|r|r.get(0))?;
 if has_detection{
  tx.execute_batch(DETECTION_TABLE)?;
  let mut q=from.prepare("SELECT id,settings FROM camera_detection LIMIT 129")?;let mut rows=q.query([])?;let mut n=0;
  while let Some(r)=rows.next()?{n+=1;if n>128{bail!("detection limit")}let id:String=r.get(0)?;let raw:String=r.get(1)?;
   if raw.len()>2048{bail!("invalid detection settings")}
   let settings:DetectionSettings=serde_json::from_str(&raw)?;
   if !settings.valid()||!tx.query_row("SELECT EXISTS(SELECT 1 FROM camera_registry WHERE id=?1)",[&id],|r|r.get::<_,bool>(0))?{bail!("invalid detection settings")}
   tx.execute("INSERT INTO camera_detection VALUES(?1,?2)",params![id,serde_json::to_string(&settings)?])?;
  }
 }
 tx.commit()?;Ok(count)
}

#[cfg(test)]
mod tests{
 use super::*;
 use std::{fs,os::unix::fs::{DirBuilderExt,OpenOptionsExt},io::Write};
 struct Cleanup(std::path::PathBuf);
 impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
 fn fixture(dir:&Path)->std::path::PathBuf{
  fs::DirBuilder::new().mode(0o700).create(dir).unwrap();
  fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(dir.join("master.key")).unwrap().write_all(fernet::Fernet::generate_key().as_bytes()).unwrap();
  let db=dir.join("tuyaserver.sqlite3");
  fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&db).unwrap();
  let c=Connection::open(&db).unwrap();c.pragma_update(None,"user_version",crate::storage::SCHEMA_VERSION).unwrap();c.execute_batch(TABLE).unwrap();db
 }
 #[test]fn detection_settings_projection(){
  let mut d=DetectionSettings::default();assert!(d.valid());d.zone_enabled=true;d.right=0.5;d.bottom=0.5;
  let mut out=serde_json::json!({"objects":{"track":["person","car"]}});
  d.project(&mut out,"cam_fixture");assert_eq!(out["zones"]["tuya_cam_fixture"]["enabled"],true);assert_eq!(out["motion"]["threshold"],30);assert_eq!(out["objects"]["filters"]["person"]["threshold"],0.7);assert_eq!(out["objects"]["track"],serde_json::json!(["person","car"]));
  d.left=0.5;assert!(!d.valid());d.left=0.0;d.object_score=f64::NAN;assert!(!d.valid());
 }
 #[test]fn migration_seals_legacy_and_rekeys_new_format(){
  let base=std::env::temp_dir().join(format!("tuya-camera-path-migrate-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
  fs::DirBuilder::new().mode(0o700).create(&base).unwrap();let _cleanup=Cleanup(base.clone());
  fixture(&base.join("a"));fixture(&base.join("b"));
  let src=Vault::open(&base.join("a/master.key")).unwrap();let dst=Vault::open(&base.join("b/master.key")).unwrap();
  let legacy="/synthetic_fixture/stream?pass=synthetic_token";
  let sealed=path(&src,&dst,legacy,"192.168.100.10",554).unwrap();assert!(sealed.starts_with("path:"));assert!(!sealed.contains("synthetic"));
  let clear=dst.camera_secret(sealed.strip_prefix("path:").unwrap().as_bytes()).unwrap();let value:serde_json::Value=serde_json::from_slice(&clear).unwrap();assert_eq!(value["path"],legacy);assert_eq!(value["kind"],"camera-path-v1");
  assert!(src.camera_secret(sealed.strip_prefix("path:").unwrap().as_bytes()).is_err());
  assert!(path(&dst,&src,&sealed,"192.168.100.11",554).is_err());
  let rekeyed=path(&dst,&src,&sealed,"192.168.100.10",554).unwrap();assert_ne!(sealed,rekeyed);assert!(src.camera_secret(rekeyed.strip_prefix("path:").unwrap().as_bytes()).is_ok());
  assert_eq!(path(&src,&dst,"","192.168.100.10",554).unwrap(),"");
 }
 #[test]fn migration_collision_rolls_back_prior_rows(){
  let base=std::env::temp_dir().join(format!("tuya-camera-migration-rollback-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
  fs::DirBuilder::new().mode(0o700).create(&base).unwrap();let _cleanup=Cleanup(base.clone());
  let a=fixture(&base.join("a"));let b=fixture(&base.join("b"));let src=Vault::open(&base.join("a/master.key")).unwrap();let dst=Vault::open(&base.join("b/master.key")).unwrap();
  let cred=br#"{"username":"","password":""}"#;let one="cam_00000000000000000000000000000001";let two="cam_00000000000000000000000000000002";
  let from=Connection::open(&a).unwrap();for id in [one,two]{from.execute("INSERT INTO camera_registry VALUES(?,1,'fixture','192.168.100.10',554,'/legacy?pass=synthetic','',?,1,'continuous',30,0,1)",params![id,src.encrypt_camera(cred).unwrap()]).unwrap();}
  let to=Connection::open(&b).unwrap();to.execute("INSERT INTO camera_registry VALUES(?,1,'existing','192.168.100.10',554,'/existing','',?,1,'off',30,0,1)",params![two,dst.encrypt_camera(cred).unwrap()]).unwrap();
  assert!(migrate(&a,&b).is_err());
  assert_eq!(to.query_row("SELECT count(*) FROM camera_registry",[],|r|r.get::<_,i64>(0)).unwrap(),1);
  assert_eq!(to.query_row("SELECT id FROM camera_registry",[],|r|r.get::<_,String>(0)).unwrap(),two);
 }
 #[test]fn migrate_rekeys_paths_and_credentials_without_overwriting(){
  let base=std::env::temp_dir().join(format!("tuya-camera-migration-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
  fs::DirBuilder::new().mode(0o700).create(&base).unwrap();let _cleanup=Cleanup(base.clone());
  let a=fixture(&base.join("a"));let b=fixture(&base.join("b"));let src=Vault::open(&base.join("a/master.key")).unwrap();let dst=Vault::open(&base.join("b/master.key")).unwrap();
  let clear=br#"{"username":"fixture","password":"synthetic-only"}"#;let secret=src.encrypt_camera(clear).unwrap();
  let path=br#"{"kind":"onvif-path-v1","address":"192.168.100.10","port":554,"path":"/stream"}"#;
  let sealed=format!("onvif:{}",String::from_utf8(src.encrypt_camera(path).unwrap()).unwrap());
  let id="cam_0123456789abcdef0123456789abcdef";
  Connection::open(&a).unwrap().execute("INSERT INTO camera_registry VALUES(?,1,'fixture','192.168.100.10',554,?,'',?,1,'continuous',30,0,1)",params![id,sealed,secret]).unwrap();
  let source=Connection::open(&a).unwrap();source.execute_batch(DETECTION_TABLE).unwrap();let mut settings=DetectionSettings::default();settings.zone_enabled=true;settings.right=0.75;
  let encoded=serde_json::to_string(&settings).unwrap();source.execute("INSERT INTO camera_detection VALUES(?1,?2)",params![id,encoded]).unwrap();drop(source);
  assert_eq!(migrate(&a,&b).unwrap(),1);
  let c=Connection::open(&b).unwrap();let (id2,new_path,new_secret):(String,String,Vec<u8>)=c.query_row("SELECT id,main_path,secret FROM camera_registry",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
  assert_eq!(c.query_row("SELECT settings FROM camera_detection WHERE id=?1",[id],|r|r.get::<_,String>(0)).unwrap(),encoded);
  assert_eq!(id,id2);assert_ne!(secret,new_secret);assert_eq!(dst.camera_secret(&new_secret).unwrap().as_slice(),clear);assert!(src.camera_secret(&new_secret).is_err());
  assert_eq!(dst.camera_secret(new_path.strip_prefix("onvif:").unwrap().as_bytes()).unwrap().as_slice(),path);
  assert!(migrate(&a,&b).is_err());assert_eq!(c.query_row("SELECT count(*) FROM camera_registry",[],|r|r.get::<_,i64>(0)).unwrap(),1);
 }
}
