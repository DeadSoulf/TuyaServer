//! Offline maintenance primitives. No service switch, no automatic executable installation.
use anyhow::{bail,Result};
use std::{path::Path,fs::{File,OpenOptions},io::Read,os::unix::fs::{MetadataExt,OpenOptionsExt},time::Duration};
use sha2::{Digest,Sha256};
use serde::Deserialize;
use serde_json::{json,Value};
use crate::storage::Storage;
fn private_dir(p:&Path)->Result<()>{
    let m=std::fs::symlink_metadata(p)?;
    if !m.is_dir()||m.uid()!=rustix::process::getuid().as_raw()||m.mode()&0o077!=0{bail!("private maintenance directory required")}
    Ok(())
}
pub fn backup(source:&Path,dest:&Path)->Result<Value>{
    let parent=dest.parent().ok_or_else(||anyhow::anyhow!("missing destination directory"))?;
    private_dir(parent)?;
    let src=Storage::open(source)?;
    // Reserve a new private file, never overwrite a backup or the source.
    let f=OpenOptions::new().write(true).create_new(true).mode(0o600).open(dest)?;drop(f);
    let result=(||->Result<Value>{
        let mut dst=rusqlite::Connection::open_with_flags(dest,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE|rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
        {
            // Pin one WAL snapshot across steps so concurrent commits cannot restart the copy.
            let snapshot=src.connection().unchecked_transaction()?;
            snapshot.query_row("SELECT count(*) FROM sqlite_schema",[],|row|row.get::<_,i64>(0))?;
            let backup=rusqlite::backup::Backup::new(&snapshot,&mut dst)?;
            // Bound retries; abort if the live writer is excessively busy.
            let deadline=std::time::Instant::now()+Duration::from_secs(30);
            loop{
                if std::time::Instant::now()>=deadline{bail!("backup deadline exceeded")}
                if matches!(backup.step(128)?,rusqlite::backup::StepResult::Done){break}
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let check:String=dst.query_row("PRAGMA quick_check",[],|r|r.get(0))?;
        if check!="ok"{bail!("backup integrity failed")}
        let schema:i64=dst.pragma_query_value(None,"user_version",|r|r.get(0))?;
        if schema!=crate::storage::SCHEMA_VERSION{bail!("backup schema mismatch")}
        drop(dst);File::open(dest)?.sync_all()?;File::open(parent)?.sync_all()?;
        Ok(json!({"status":"ok","schema":schema,"bytes":std::fs::metadata(dest)?.len(),"database_only":true}))
    })();
    if result.is_err(){let _=std::fs::remove_file(dest);}
    result
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Manifest{version:String,sha256:String,bytes:u64,schema_min:i64,schema_max:i64,architecture:String}
pub(crate) fn safe_read(p:&Path,max:u64)->Result<Vec<u8>>{
    let f=File::from(rustix::fs::open(p,rustix::fs::OFlags::RDONLY|rustix::fs::OFlags::NOFOLLOW|rustix::fs::OFlags::NONBLOCK|rustix::fs::OFlags::CLOEXEC,rustix::fs::Mode::empty())?);
    let m=f.metadata()?;if !m.is_file()||m.len()>max{bail!("invalid file")}
    let mut bytes=Vec::new();f.take(max+1).read_to_end(&mut bytes)?;
    if bytes.len() as u64>max{bail!("file limit")}Ok(bytes)
}
pub(crate) fn version(s:&str)->Option<[u32;4]>{
    let (core,rank)=if let Some((core,rc))=s.split_once("-rc."){
        if rc.is_empty()||rc.len()>9||rc.starts_with('0')||!rc.bytes().all(|b|b.is_ascii_digit()){return None}
        (core,rc.parse::<u32>().ok()?)
    }else{(s,u32::MAX)};
    let mut out=[0;4];let mut parts=core.split('.');
    for v in &mut out[..3]{let p=parts.next()?;if p.is_empty()||p.len()>9||p.len()>1&&p.starts_with('0')||!p.bytes().all(|b|b.is_ascii_digit()){return None}*v=p.parse().ok()?}
    if parts.next().is_some(){return None}out[3]=rank;Some(out)
}
/// Verify exact signed manifest bytes and executable digest; never installs.
pub fn verify_update(dir:&Path,pubkey:&Path)->Result<Value>{
    private_dir(dir)?;
    let manifest=safe_read(&dir.join("manifest.json"),8192)?;
    let signature=safe_read(&dir.join("manifest.sig"),64)?;
    let key=safe_read(pubkey,32)?;
    if key.len()!=32||signature.len()!=64{bail!("invalid signature format")}
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519,&key).verify(&manifest,&signature).map_err(|_|anyhow::anyhow!("manifest signature rejected"))?;
    let m:Manifest=serde_json::from_slice(&manifest)?;
    let next=version(&m.version).ok_or_else(||anyhow::anyhow!("invalid version"))?;
    if next<=version(env!("CARGO_PKG_VERSION")).ok_or_else(||anyhow::anyhow!("invalid current version"))?{bail!("downgrade or repeated version refused")}
    if !(m.schema_min..=m.schema_max).contains(&crate::storage::SCHEMA_VERSION)||m.architecture!=std::env::consts::ARCH||m.bytes==0||m.bytes>128*1024*1024{bail!("incompatible release")}
    let exe=safe_read(&dir.join("tuyaserver-core"),m.bytes)?;
    if exe.len() as u64!=m.bytes||hex::encode(Sha256::digest(&exe))!=m.sha256{bail!("executable digest mismatch")}
    if !exe.starts_with(b"\x7fELF"){bail!("not an ELF executable")}
    Ok(json!({"status":"verified","version":m.version,"bytes":m.bytes,"schema":crate::storage::SCHEMA_VERSION,"installed":false}))
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn stable_and_candidate_order(){
        assert!(version("0.19.3")<version("0.99.0-rc.1"));
        assert!(version("0.99.0-rc.1")<version("0.99.0-rc.2"));
        assert!(version("0.99.0-rc.2")<version("0.99.0"));
        assert!(version("0.99.0-rc.0").is_none());
        assert!(version("0.99.0-rc.01").is_none());
    }
    #[test]fn signed_manifest_and_digest(){
        use ring::{signature::{Ed25519KeyPair,KeyPair},rand::SystemRandom};
        let dir=std::env::temp_dir().join(format!("tuya-update-{}",std::process::id()));std::fs::create_dir(&dir).unwrap();
        use std::os::unix::fs::PermissionsExt;std::fs::set_permissions(&dir,std::fs::Permissions::from_mode(0o700)).unwrap();
        let pkcs=Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();let k=Ed25519KeyPair::from_pkcs8(pkcs.as_ref()).unwrap();
        let key=dir.join("pubkey");std::fs::write(&key,k.public_key().as_ref()).unwrap();
        let exe=b"\x7fELFsynthetic";std::fs::write(dir.join("tuyaserver-core"),exe).unwrap();
        let m=serde_json::to_vec(&json!({"version":"999.0.0","sha256":hex::encode(Sha256::digest(exe)),"bytes":exe.len(),"schema_min":22,"schema_max":22,"architecture":std::env::consts::ARCH})).unwrap();
        std::fs::write(dir.join("manifest.json"),&m).unwrap();std::fs::write(dir.join("manifest.sig"),k.sign(&m).as_ref()).unwrap();
        assert_eq!(verify_update(&dir,&key).unwrap()["installed"],false);
        std::fs::write(dir.join("tuyaserver-core"),b"\x7fELFtampered!").unwrap();assert!(verify_update(&dir,&key).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// A locally staged test release. The trust key is provisioned by the host
/// operator, never by a browser request or by the release archive.
#[derive(Deserialize,serde::Serialize,Clone)]
#[serde(deny_unknown_fields)]
pub struct WebRelease{
    pub version:String,pub commit:String,pub architecture:String,
    pub schema:i64,pub bytes:u64,pub sha256:String
}
impl WebRelease{
    pub fn token(&self)->String{format!("{} {} {}\n",self.version,self.commit,self.sha256)}
}
pub(crate) fn verify_web_manifest(raw:&[u8],signature:&[u8],key:&Path)->Result<WebRelease>{
    if raw.len()>4096{bail!("manifest too large")}
    let public=safe_read(key,32)?;
    if public.len()!=32||signature.len()!=64{bail!("invalid signature")}
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519,&public).verify(raw,signature).map_err(|_|anyhow::anyhow!("signature rejected"))?;
    let m:WebRelease=serde_json::from_slice(raw)?;
    if !m.version.bytes().all(|b|b.is_ascii_digit()||b==b'.')||
        version(&m.version).is_none_or(|v|v<=version(env!("CARGO_PKG_VERSION")).unwrap())||
        m.commit.len()!=40||!m.commit.bytes().all(|b|b.is_ascii_hexdigit())||
        m.architecture!=std::env::consts::ARCH||m.schema!=crate::storage::SCHEMA_VERSION||
        m.bytes==0||m.bytes>128*1024*1024||m.sha256.len()!=64||
        !m.sha256.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f')){bail!("incompatible staged update")}
    Ok(m)
}
pub fn web_release(dir:&Path,key:&Path,verify_bytes:bool)->Result<WebRelease>{
    let raw=safe_read(&dir.join("ready.json"),4096)?;
    let signature=safe_read(&dir.join("ready.sig"),64)?;
    let m=verify_web_manifest(&raw,&signature,key)?;
    let meta=std::fs::symlink_metadata(dir.join("package.tar.gz"))?;
    if !meta.is_file()||meta.len()!=m.bytes{bail!("invalid staged archive")}
    if verify_bytes{
        let data=safe_read(&dir.join("package.tar.gz"),m.bytes)?;
        if data.len() as u64!=m.bytes||hex::encode(Sha256::digest(&data))!=m.sha256{bail!("archive digest mismatch")}
    }
    Ok(m)
}


// A second, operator-provisioned public key is exclusively for GitHub releases.
// Never fetch trust material from a release. Keep the existing local trust.
pub fn web_release_trusted(dir:&Path,key:&Path,verify_bytes:bool)->Result<WebRelease>{
    web_release(dir,key,verify_bytes).or_else(|error|{
        if key.file_name().and_then(|v|v.to_str())!=Some("trusted.key"){return Err(error)}
        web_release(dir,&key.with_file_name("github-trusted.key"),verify_bytes)
    })
}

#[cfg(test)]mod github_trust_tests{
    use super::*;
    use ring::{signature::{Ed25519KeyPair,KeyPair},rand::SystemRandom};
    #[test]fn github_key_is_separate_and_no_downgrade(){
        let d=std::env::temp_dir().join(format!("tuya-github-trust-{}-{}",std::process::id(),jiff::Timestamp::now().as_nanosecond()));
        std::fs::create_dir(&d).unwrap();
        let k=Ed25519KeyPair::from_pkcs8(Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap().as_ref()).unwrap();
        let other=Ed25519KeyPair::from_pkcs8(Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap().as_ref()).unwrap();
        let local=d.join("trusted.key");let remote=d.join("github-trusted.key");
        std::fs::write(&local,other.public_key().as_ref()).unwrap();std::fs::write(&remote,k.public_key().as_ref()).unwrap();
        let bytes=b"fixture archive";std::fs::write(d.join("package.tar.gz"),bytes).unwrap();
        let m=|version:&str|serde_json::to_vec(&json!({"version":version,"commit":"0123456789abcdef0123456789abcdef01234567","architecture":std::env::consts::ARCH,"schema":crate::storage::SCHEMA_VERSION,"bytes":bytes.len(),"sha256":hex::encode(Sha256::digest(bytes))})).unwrap();
        let raw=m("999.0.0");std::fs::write(d.join("ready.json"),&raw).unwrap();std::fs::write(d.join("ready.sig"),k.sign(&raw).as_ref()).unwrap();
        assert!(web_release(&d,&local,true).is_err());assert!(web_release_trusted(&d,&local,true).is_ok());
        std::fs::write(d.join("package.tar.gz"),b"tampered archive").unwrap();assert!(web_release_trusted(&d,&local,true).is_err());
        std::fs::write(d.join("package.tar.gz"),bytes).unwrap();let raw=m(env!("CARGO_PKG_VERSION"));
        std::fs::write(d.join("ready.json"),&raw).unwrap();std::fs::write(d.join("ready.sig"),k.sign(&raw).as_ref()).unwrap();
        assert!(web_release_trusted(&d,&local,true).is_err());std::fs::remove_dir_all(d).unwrap();
    }
}
