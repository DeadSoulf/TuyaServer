//! Bootstrap an empty schema 22 installation without Python.
use anyhow::{bail,Result};
use base64ct::{Base64Url,Encoding};
use std::{fs::{self,File,OpenOptions},io::Write,os::unix::fs::{MetadataExt,OpenOptionsExt},path::Path};
use zeroize::Zeroizing;
pub fn initialize(dir:&Path)->Result<String>{
    let m=fs::symlink_metadata(dir)?;
    if !m.is_dir()||m.uid()!=rustix::process::getuid().as_raw()||m.mode()&0o077!=0||fs::read_dir(dir)?.next().is_some(){bail!("empty private data directory required")}
    let mut random=Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *random).map_err(|_|anyhow::anyhow!("random source failed"))?;
    let master=Zeroizing::new(Base64Url::encode_string(&*random));
    let mut secret=Zeroizing::new([0u8;24]);getrandom::getrandom(&mut *secret).map_err(|_|anyhow::anyhow!("random source failed"))?;
    let password=Zeroizing::new(hex::encode(&*secret));let hash=crate::auth::hash_password(&password)?;
    let key=dir.join("master.key");let db=dir.join("tuyaserver.sqlite3");
    // Never overwrite any existing installation. Reserve files with create_new.
    let mut f=OpenOptions::new().write(true).create_new(true).mode(0o600).open(&key)?;
    f.write_all(master.as_bytes())?;f.sync_all()?;drop(f);
    let f=OpenOptions::new().write(true).create_new(true).mode(0o600).open(&db)?;drop(f);
    let mut c=rusqlite::Connection::open_with_flags(&db,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE|rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    let tx=c.transaction()?;tx.execute_batch(include_str!("schema22.sql"))?;
    tx.execute("INSERT INTO admin(id,password) VALUES(1,?1)",[hash])?;tx.commit()?;
    c.pragma_update(None,"journal_mode","WAL")?;drop(c);
    crate::storage::Storage::open(&db)?.check()?;crate::vault::Vault::open(&key)?;
    File::open(dir)?.sync_all()?;
    Ok(password.to_string())
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn empty_database_login_and_no_overwrite(){
        use std::os::unix::fs::DirBuilderExt;
        let dir=std::env::temp_dir().join(format!("tuya-bootstrap-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let password=initialize(&dir).unwrap();let mut db=crate::storage::Storage::open(&dir.join("tuyaserver.sqlite3")).unwrap();
        assert_eq!(db.check().unwrap().local_devices,0);
        assert!(db.verify_credentials("admin",&password).unwrap().is_some());
        assert!(initialize(&dir).is_err());drop(db);fs::remove_dir_all(dir).unwrap();
    }
}
