//! Read existing Python Fernet secrets. Never generates or rewrites master.key.
use anyhow::{bail,Result};
use fernet::Fernet;
use std::{fs::File,io::Read,path::Path,os::unix::fs::MetadataExt};
use rustix::{fs::{open,Mode,OFlags},process::getuid};
use zeroize::Zeroizing;
pub struct Vault(Fernet);
impl Vault {
    pub fn open(path:&Path)->Result<Self>{
        let fd=open(path,OFlags::RDONLY|OFlags::NOFOLLOW|OFlags::CLOEXEC|OFlags::NONBLOCK,Mode::empty())?;
        let file=File::from(fd);let m=file.metadata()?;
        if !m.is_file()||m.nlink()!=1||m.uid()!=getuid().as_raw()||m.mode()&0o077!=0{bail!("unsafe master key file")}
        let mut bytes=Zeroizing::new(Vec::new());file.take(129).read_to_end(&mut bytes)?;
        let key=std::str::from_utf8(&bytes)?;
        if key.len()!=44{bail!("invalid master key")}
        Ok(Self(Fernet::new(key).ok_or_else(||anyhow::anyhow!("invalid master key"))?))
    }
    /// Verify encrypted local keys without returning their values or device identifiers.
    pub fn check_device_keys(&self,db:&crate::storage::Storage)->Result<usize>{
        let mut q=db.connection().prepare("SELECT local_key FROM devices WHERE local_key IS NOT NULL")?;
        let mut rows=q.query([])?;
        let mut count=0;
        while let Some(row)=rows.next()?{
            let encrypted:Vec<u8>=row.get(0)?;
            let _key=self.local_key(&encrypted)?;
            count+=1;
        }
        if crate::esphome_store::exists(db.connection())?{
            let mut q=db.connection().prepare("SELECT key_token FROM esphome_nodes")?;
            for r in q.query_map([],|r|r.get::<_,Vec<u8>>(0))?{let _=self.esphome_key(&r?)?;}
        }
        Ok(count)
    }
    pub(crate) fn read_json(&self,path:&Path)->Result<serde_json::Value>{
        serde_json::from_slice(&self.read_json_bytes(path)?).map_err(|_|anyhow::anyhow!("invalid cache format"))
    }
    pub(crate) fn read_json_bytes(&self,path:&Path)->Result<Zeroizing<Vec<u8>>>{
        const MAX:u64=8*1024*1024;
        let fd=open(path,OFlags::RDONLY|OFlags::NOFOLLOW|OFlags::CLOEXEC|OFlags::NONBLOCK,Mode::empty())?;
        let file=File::from(fd);let m=file.metadata()?;
        if !m.is_file()||m.nlink()!=1||m.uid()!=getuid().as_raw()||m.mode()&0o077!=0||m.len()>MAX{bail!("unsafe encrypted cache")}
        let mut data=Zeroizing::new(Vec::new());file.take(MAX+1).read_to_end(&mut data)?;
        if data.len() as u64>MAX{bail!("encrypted cache too large")}
        let token=std::str::from_utf8(&data).map_err(|_|anyhow::anyhow!("invalid encrypted cache"))?;
        let raw=Zeroizing::new(self.0.decrypt(token).map_err(|_|anyhow::anyhow!("cache authentication failed"))?);
        Ok(raw)
    }
    pub(crate) fn write_json(&self,path:&Path,value:&impl serde::Serialize)->Result<()>{
        use std::{io::Write,os::unix::fs::OpenOptionsExt};
        let parent=path.parent().ok_or_else(||anyhow::anyhow!("missing private directory"))?;
        let m=std::fs::symlink_metadata(parent)?;
        if !m.is_dir()||m.uid()!=getuid().as_raw()||m.mode()&0o077!=0{bail!("unsafe secret directory")}
        if let Ok(m)=std::fs::symlink_metadata(path){
            if !m.is_file()||m.nlink()!=1||m.uid()!=getuid().as_raw()||m.mode()&0o077!=0{bail!("unsafe destination")}
        }
        let raw=Zeroizing::new(serde_json::to_vec(value)?);
        if raw.len()>5*1024*1024{bail!("secret payload too large")}
        let encrypted=self.0.encrypt(&raw);
        let mut random=[0;16];getrandom::getrandom(&mut random).map_err(|_|anyhow::anyhow!("random source failed"))?;
        let tmp=parent.join(format!(".yandex-{}",hex::encode(random)));
        let result=(||->Result<()>{
            let mut f=std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
            f.write_all(encrypted.as_bytes())?;f.sync_all()?;std::fs::rename(&tmp,path)?;File::open(parent)?.sync_all()?;Ok(())
        })();
        let _=std::fs::remove_file(tmp);result
    }
    pub(crate) fn encrypt_esphome(&self,raw:&[u8])->Result<Vec<u8>>{
        if raw.len()!=32{bail!("invalid ESPHome key length")}
        // Domain separation prevents a Tuya key or other token from being adopted.
        let mut bytes=Zeroizing::new(b"esphome-key-v1:".to_vec());bytes.extend_from_slice(raw);
        Ok(self.0.encrypt(&bytes).into_bytes())
    }
    pub(crate) fn esphome_key(&self,encrypted:&[u8])->Result<Zeroizing<Vec<u8>>>{
        if encrypted.len()>4096{bail!("invalid encrypted ESPHome key")}
        let token=std::str::from_utf8(encrypted)?;
        let raw=Zeroizing::new(self.0.decrypt(token).map_err(|_|anyhow::anyhow!("ESPHome secret authentication failed"))?);
        let key=raw.strip_prefix(b"esphome-key-v1:").filter(|k|k.len()==32).ok_or_else(||anyhow::anyhow!("invalid ESPHome key"))?;
        Ok(Zeroizing::new(key.to_vec()))
    }
    pub(crate) fn encrypt_local(&self,raw:&[u8])->Result<Vec<u8>>{
        if raw.len()!=16{bail!("invalid local key length")}
        Ok(self.0.encrypt(raw).into_bytes())
    }
    pub fn local_key(&self,encrypted:&[u8])->Result<Zeroizing<[u8;16]>>{
        if encrypted.len()>4096{bail!("invalid encrypted key")}
        let token=std::str::from_utf8(encrypted).map_err(|_|anyhow::anyhow!("invalid encrypted key"))?;
        let raw=Zeroizing::new(self.0.decrypt(token).map_err(|_|anyhow::anyhow!("secret authentication failed"))?);
        let key:[u8;16]=raw.as_slice().try_into().map_err(|_|anyhow::anyhow!("invalid local key length"))?;
        Ok(Zeroizing::new(key))
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::{fs::{self,OpenOptions},io::Write,os::unix::fs::{OpenOptionsExt,PermissionsExt,symlink}};
    #[test]fn python_fernet_fixture_and_file_policy(){
        let dir=std::env::temp_dir().join(format!("tuya-vault-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        let path=dir.join("master.key");
        let token=b"gAAAAABlU_EAw-bsH3aqCa2KK0iRznv-G17sCPTY-n1u7JmCf4nthgXx-TEJUD0QYXCcFAE_zaPSOFywcjU4z54R6LogXD926KOuo8bkitv65IhZ6xKvz88=";
        assert!(Vault::open(&path).is_err());
        OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).unwrap().write_all(b"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
        let v=Vault::open(&path).unwrap();assert_eq!(&*v.local_key(token).unwrap(),b"0123456789abcdef");
        let mut bad=token.to_vec();bad[30]=if bad[30]==b'A'{b'B'}else{b'A'};assert!(v.local_key(&bad).is_err());
        fs::set_permissions(&path,fs::Permissions::from_mode(0o644)).unwrap();assert!(Vault::open(&path).is_err());
        fs::set_permissions(&path,fs::Permissions::from_mode(0o600)).unwrap();symlink(&path,dir.join("link")).unwrap();assert!(Vault::open(&dir.join("link")).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
