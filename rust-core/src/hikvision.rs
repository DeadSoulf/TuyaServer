use anyhow::{ensure,Result,Context};
use rusqlite::{Connection,OpenFlags};
use std::{path::Path,net::Ipv4Addr,process::{Command,Stdio},io::Write,env};
use crate::{vault::Vault,control::Network};

#[derive(serde::Deserialize,zeroize::ZeroizeOnDrop)]
struct Credentials {username:String,password:String}

fn target(db:&Connection,id:&str,networks:&str)->Result<(Ipv4Addr,Vec<u8>)>{
 let (address,token):(String,Vec<u8>)=db.query_row(
 "SELECT address,secret FROM camera_registry WHERE id=?1 AND enabled=1 AND archived=0 AND revision=saved_revision AND length(secret)<=4096",[id],|row|Ok((row.get(0)?,row.get(1)?))).context("no saved active camera")?;
 let ip=address.parse::<Ipv4Addr>()?;
 let nets=networks.split(',').map(|s|Network::parse(s.trim()).context("invalid LAN")).collect::<Result<Vec<_>>>()?;
 ensure!(ip.is_private()&&nets.iter().any(|net|net.contains(ip)),"camera outside LAN");
 Ok((ip,token))
}

/// Read-only operator command. Never accept a movement argument.
pub fn diagnose(db:&Path,key:&Path)->Result<()> {
 let helper=env::var("TUYA_HIKVISION_PTZ_HELPER")?;
 ensure!(Path::new(&helper).is_absolute(),"absolute helper path required");
 let db=Connection::open_with_flags(db,OpenFlags::SQLITE_OPEN_READ_ONLY)?;
 let (ip,token)=target(&db,&env::var("TUYA_HIKVISION_PTZ_CAMERA_ID")?,&env::var("TUYA_NETWORKS")?)?;
 let raw=Vault::open(key)?.camera_secret(&token)?;
 let c:Credentials=serde_json::from_slice(&raw).map_err(|_|anyhow::anyhow!("invalid credential record"))?;
 for field in [&c.username,&c.password] {ensure!(!field.is_empty()&&field.len()<=63&&!field.chars().any(char::is_control),"invalid SDK credentials");}
 println!("registry=ok vault=ok movement=disabled");
 let mut child=Command::new("/usr/bin/timeout").env_clear().args(["-k","2","15",&helper,&ip.to_string(),"probe"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
 let mut pipe=child.stdin.take().context("missing stdin")?;
 let sent=writeln!(pipe,"{}\n{}",c.username,c.password);
 drop(pipe);
 let report=child.wait_with_output()?;
 sent?;
 if !report.status.success(){
 let code=std::str::from_utf8(&report.stderr).ok().and_then(|s|s.trim().strip_prefix("login error ")).and_then(|n|n.parse::<u32>().ok());
 anyhow::bail!("probe failed: {} sdk_login_code={:?}",report.status,code)
 }
 ensure!(report.stdout.ends_with(b"OK channel=1\n"),"channel unconfirmed");
 println!("sdk_login=ok channel=1 movement=untested");
 Ok(())
}
#[test]
fn restrict_camera(){
 let db=Connection::open_in_memory().unwrap();
 db.execute_batch("CREATE TABLE camera_registry AS SELECT 'a' id,1 enabled,0 archived,1 revision,1 saved_revision,'192.168.1.2' address,x'00' secret").unwrap();
 let lan="192.168.1.0/24";
 assert!(target(&db,"a",lan).is_ok());
 assert!(target(&db,"b",lan).is_err());
 assert!(target(&db,"a","192.168.2.0/24").is_err());
 for change in ["enabled=0","archived=1","revision=2"] {
 db.execute_batch(&format!("SAVEPOINT t; UPDATE camera_registry SET {change}")).unwrap();
 assert!(target(&db,"a",lan).is_err());
 db.execute_batch("ROLLBACK TO t; RELEASE t").unwrap();
 }
}
