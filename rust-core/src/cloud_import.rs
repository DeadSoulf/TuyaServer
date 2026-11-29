//! One-shot cloud inventory import. No remote control, no new local devices.
use anyhow::{bail,Result};
use serde_json::{json,Value};
use rusqlite::{Connection,OptionalExtension,params,TransactionBehavior};
use crate::{vault::Vault,cache::Cache};
use std::{path::Path,io::Read,time::{SystemTime,UNIX_EPOCH,Duration}};
use zeroize::Zeroizing;
use sha2::{Sha256,Digest};
fn id(s:&str)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'|b':'))}
fn txt(v:&Value,n:usize)->String{v.as_str().unwrap_or("").chars().filter(|c|!c.is_control()).take(n).collect()}
fn first(v:&Value,keys:&[&str],n:usize)->String{keys.iter().map(|k|txt(&v[*k],n)).find(|s|!s.is_empty()).unwrap_or_default()}
fn host(region:&str)->Result<&'static str>{Ok(match region{"eu"=>"openapi.tuyaeu.com","eu-w"=>"openapi-weaz.tuyaeu.com","us"=>"openapi.tuyaus.com","us-e"=>"openapi-ueaz.tuyaus.com","cn"=>"openapi.tuyacn.com","in"=>"openapi.tuyain.com","sg"=>"openapi-sg.iotbing.com",_=>bail!("unsupported region")})}
fn sign(client:&str,secret:&str,token:&str,t:&str,path:&str)->String{
    let data=Zeroizing::new(format!("{client}{token}{t}GET\n{}\n\n{path}",hex::encode(Sha256::digest(b""))));
    hex::encode_upper(ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256,secret.as_bytes()),data.as_bytes()).as_ref())
}
fn fetch(c:&reqwest::blocking::Client,host:&str,client:&str,secret:&str,token:&str,path:&str)->Result<Value>{
    let t=SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis().to_string();
    let mut r=c.get(format!("https://{host}{path}")).header("client_id",client).header("t",&t).header("sign_method","HMAC-SHA256").header("sign",sign(client,secret,token,&t,path));
    if !token.is_empty(){r=r.header("access_token",token)}
    let response=r.send().map_err(|_|anyhow::anyhow!("Tuya request failed"))?;
    if !response.status().is_success(){bail!("Tuya HTTP {}",response.status().as_u16())}
    let mut buf=Zeroizing::new(Vec::new());response.take(4*1024*1024+1).read_to_end(&mut buf)?;
    if buf.len()>4*1024*1024{bail!("response too large")}
    let mut value:Value=serde_json::from_slice(&buf).map_err(|_|anyhow::anyhow!("invalid Tuya response"))?;
    if value["success"]!=true{bail!("Tuya API rejected request")}
    Ok(value.get_mut("result").map(std::mem::take).unwrap_or(Value::Null))
}
pub(crate) fn apply(c:&mut Connection,vault:&Vault,items:&[Value])->Result<Value>{
    if items.len()>10000{bail!("too many devices")}
    let tx=c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let(mut matched,mut keyed,mut unmatched,mut zigbee_matched,mut zigbee_unmatched)=(0,0,0,0,0);
    let mut seen=std::collections::BTreeSet::new();
    for item in items{
        let Some(did)=item["id"].as_str().filter(|s|id(s))else{continue};
        if !seen.insert(did){bail!("duplicate cloud identity")}
        let name=first(item,&["name","id"],100);let model=first(item,&["model","product_name"],128);let product=first(item,&["product_id","product_name"],128);let category=txt(&item["category"],64);
        if item["sub"]==true{
            let ids:Vec<_>=["node_id","cid","uuid"].iter().filter_map(|k|item[*k].as_str().filter(|s|id(s))).collect();
            let parent=first(item,&["gateway_id","parent_id"],128);
            let mut q=tx.prepare("SELECT n.gateway_id,n.cid,COALESCE(n.cloud_id,'') FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id WHERE d.category='wg2' AND n.online IS NOT NULL")?;
            let matches=q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().filter(|(g,c,_)|ids.contains(&c.as_str())&&(parent.is_empty()||parent==*g)).collect::<Vec<_>>();
            if matches.len()!=1{zigbee_unmatched+=1;continue}
            let(g,n,old)=&matches[0];
            let conflict:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM zigbee_nodes WHERE cloud_id=?1 AND (gateway_id!=?2 OR cid!=?3))",params![did,g,n],|r|r.get(0))?;
            if conflict||!old.is_empty()&&old!=did{zigbee_unmatched+=1;continue}
            tx.execute("UPDATE zigbee_nodes SET cloud_id=?1,name=COALESCE(NULLIF(?2,''),name),model=COALESCE(NULLIF(?3,''),model),category=COALESCE(NULLIF(?4,''),category),product=COALESCE(NULLIF(?5,''),product) WHERE gateway_id=?6 AND cid=?7",params![did,name,model,category,product,g,n])?;
            zigbee_matched+=1;continue
        }
        let old:Option<Option<Vec<u8>>>=tx.query_row("SELECT local_key FROM devices WHERE id=?1 AND protocol='wifi'",[did],|r|r.get(0)).optional()?;
        let Some(old)=old else{unmatched+=1;continue};
        let key=item["local_key"].as_str().or(item["key"].as_str()).filter(|s|s.as_bytes().len()==16);
        let mut token=None;let mut changed=false;
        if let Some(k)=key{
            changed=match old{Some(ref e)=>&*vault.local_key(e)?!=k.as_bytes(),None=>true};
            token=Some(vault.encrypt_local(k.as_bytes())?);keyed+=1;
        }
        tx.execute("UPDATE devices SET name=CASE WHEN name=id THEN ?2 ELSE name END,model=COALESCE(NULLIF(?3,''),model),product=COALESCE(NULLIF(?4,''),product),category=COALESCE(NULLIF(?5,''),category),local_key=COALESCE(?6,local_key),cloud_synced=CURRENT_TIMESTAMP WHERE id=?1",params![did,name,model,product,category,token])?;
        if changed{tx.execute("UPDATE devices SET dps=NULL,connection=NULL,checked_at=NULL,switches=NULL WHERE id=?1",[did])?;}
        matched+=1;
    }
    tx.commit()?;
    Ok(json!({"received":items.len(),"matched":matched,"keyed":keyed,"unmatched":unmatched,"zigbee_matched":zigbee_matched,"zigbee_unmatched":zigbee_unmatched}))
}
pub fn run(dir:&Path,remote:bool)->Result<Value>{
    if dir.file_name().and_then(|s|s.to_str())!=Some("rust-cloud-pilot"){bail!("private named cloud pilot required")}
    let _lock=crate::permanent::lock_private(dir)?;
    let vault=Vault::open(&dir.join("master.key"))?;let mut cache=Cache::open(&dir.join("rust-pilot.sqlite"))?;
    let items=if remote{
        let raw=vault.read_json_bytes(&dir.join("tuya_credentials.enc"))?;
        let cred:Value=serde_json::from_slice(&raw).map_err(|_|anyhow::anyhow!("invalid credentials"))?;
        let h=host(cred["region"].as_str().unwrap_or(""))?;
        let client=cred["access_id"].as_str().filter(|s|id(s)).ok_or_else(||anyhow::anyhow!("invalid access ID"))?;
        let secret=cred["access_secret"].as_str().filter(|s|s.len()<=256&&!s.is_empty()&&s.bytes().all(|b|b.is_ascii_graphic())).ok_or_else(||anyhow::anyhow!("invalid secret"))?;
        let device=cred["device_id"].as_str().filter(|s|id(s)).ok_or_else(||anyhow::anyhow!("invalid device ID"))?;
        if !cache.writer().query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND protocol='wifi')",[device],|r|r.get::<_,bool>(0))?{bail!("unknown local device")}
        let _=rustls::crypto::ring::default_provider().install_default();
        let c=reqwest::blocking::Client::builder().https_only(true).no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(5)).timeout(Duration::from_secs(25)).build().map_err(|_|anyhow::anyhow!("TLS setup failed"))?;
        let t=fetch(&c,h,client,secret,"","/v1.0/token?grant_type=1")?;
        let token=t["access_token"].as_str().filter(|s|!s.is_empty()&&s.len()<=8192).ok_or_else(||anyhow::anyhow!("missing token"))?;
        let info=fetch(&c,h,client,secret,token,&format!("/v1.0/devices/{device}"))?;
        let uid=info["uid"].as_str().filter(|s|id(s)).ok_or_else(||anyhow::anyhow!("missing user ID"))?;
        fetch(&c,h,client,secret,token,&format!("/v1.0/users/{uid}/devices"))?
    }else{vault.read_json(&dir.join("smartlife_inventory.enc"))?};
    let rows=items.as_array().ok_or_else(||anyhow::anyhow!("expected inventory array"))?;
    apply(cache.writer(),&vault,rows)
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn signature_and_regions(){
        assert_eq!(sign("client","secret","token","1700000000000","/v1.0/users/test/devices"),"5BB53F5796A03E375A6C5A3FD5F83F22205A50F3B8BD5BA70A9FF5D3902F409B");
        assert!(host("evil.example").is_err());
    }
    #[test]fn matching_and_key_rotation(){
        let dir=std::env::temp_dir().join(format!("tuya-import-{}",std::process::id()));std::fs::create_dir(&dir).unwrap();
        let path=dir.join("key");std::fs::write(&path,"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
        use std::os::unix::fs::PermissionsExt;std::fs::set_permissions(&path,std::fs::Permissions::from_mode(0o600)).unwrap();
        let v=Vault::open(&path).unwrap();let mut c=Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE devices(id TEXT PRIMARY KEY,protocol TEXT,name TEXT,model TEXT,product TEXT,category TEXT,local_key BLOB,cloud_synced TEXT,dps TEXT,connection TEXT,checked_at TEXT,switches TEXT); INSERT INTO devices VALUES('known','wifi','known','','','',NULL,NULL,'{}','online',NULL,NULL),('hub','wifi','hub','','','wg2',NULL,NULL,NULL,NULL,NULL,NULL); CREATE TABLE zigbee_nodes(gateway_id TEXT,cid TEXT,cloud_id TEXT,name TEXT,model TEXT,category TEXT,product TEXT,online INTEGER); INSERT INTO zigbee_nodes VALUES('hub','node',NULL,NULL,NULL,NULL,NULL,1);").unwrap();
        let r=apply(&mut c,&v,&[json!({"id":"known","local_key":"0123456789abcdef","name":"Meter"}),json!({"id":"unknown"}),json!({"id":"child","sub":true,"cid":"node","gateway_id":"hub"})]).unwrap();
        assert_eq!(r["matched"],1);assert_eq!(r["unmatched"],1);assert_eq!(r["zigbee_matched"],1);
        let(k,dp):(Vec<u8>,Option<String>)=c.query_row("SELECT local_key,dps FROM devices WHERE id='known'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(&*v.local_key(&k).unwrap(),b"0123456789abcdef");assert!(dp.is_none());
        assert_eq!(c.query_row("SELECT count(*) FROM devices",[],|r|r.get::<_,i64>(0)).unwrap(),2);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
