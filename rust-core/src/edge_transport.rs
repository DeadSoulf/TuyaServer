//! Explicit per-device Tuya route via the Edge Hub private Unix socket.
//! The native encrypted device protocol and all ACL/relay checks remain in
//! the Core. No network-learned trust, generic proxy, or direct fallback
//! for a remotely approved address.
use crate::control::Network;
use anyhow::{bail,Context,Result};
use serde::Deserialize;
use std::{
    collections::{BTreeMap,BTreeSet}, fs::{self,OpenOptions}, io::{self,Read,Write},
    net::{Ipv4Addr,SocketAddr,TcpStream},
    os::unix::{fs::{FileTypeExt,MetadataExt,OpenOptionsExt},net::UnixStream},
    path::{Path,PathBuf}, sync::OnceLock, time::Duration,
};
#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
struct Route { device_id:String, binding_id:String, node:String, site:String, mac:String, address:Ipv4Addr }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RouteFile { routes:Vec<Route> }
struct Table{routes:BTreeMap<Ipv4Addr,Route>, local:Vec<Network>, socket:PathBuf}
enum State { Disabled, Invalid(Vec<Network>), Ready(Table) }
static ROUTES:OnceLock<State>=OnceLock::new();

fn valid_id(id:&str,max:usize)->bool{
    !id.is_empty()&&id.len()<=max&&id.as_bytes()[0].is_ascii_alphanumeric()&&id.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'))
}
fn valid_mac(mac:&str)->bool{
    mac.len()==17&&mac!="00:00:00:00:00:00"&&mac==mac.to_ascii_uppercase()&&
    mac.split(':').all(|x|x.len()==2&&u8::from_str_radix(x,16).is_ok())&&
    mac.split(':').next().and_then(|x|u8::from_str_radix(x,16).ok()).is_some_and(|x|x&1==0)
}
fn private_owner(meta:&fs::Metadata)->bool{
    meta.mode()&0o077==0&&meta.uid()==rustix::process::geteuid().as_raw()
}
impl Table {
    fn validate(file:RouteFile,local:Vec<Network>,socket:PathBuf)->Result<Self>{
        if local.is_empty()||file.routes.is_empty()||file.routes.len()>128{bail!("invalid Edge route count")}
        let mut routes=BTreeMap::new();let mut ids=BTreeSet::new();let mut bindings=BTreeSet::new();let mut observations=BTreeSet::new();
        for r in file.routes {
            if !valid_id(&r.device_id,128)||!valid_id(&r.binding_id,48)||!valid_id(&r.node,48)||!valid_id(&r.site,48)||!valid_mac(&r.mac)||!r.address.is_private()
                || local.iter().any(|n|n.contains(r.address))||!ids.insert(r.device_id.clone())||!bindings.insert(r.binding_id.clone())
                || !observations.insert((r.site.clone(),r.mac.clone()))|| routes.insert(r.address,r).is_some(){bail!("ambiguous or unapproved Edge address")}
        }
        Ok(Self{routes,local,socket})
    }
    fn load(path:&Path,local:Vec<Network>)->Result<Self>{
        if !path.is_absolute()||path.file_name().and_then(|v|v.to_str())!=Some("transport-core.json"){bail!("invalid route configuration path")}
        let dir=path.parent().context("missing route directory")?;
        let dm=fs::symlink_metadata(dir)?;
        if !dm.is_dir()||!private_owner(&dm){bail!("private Edge directory required")}
        let f=OpenOptions::new().read(true)
            .custom_flags((rustix::fs::OFlags::NOFOLLOW|rustix::fs::OFlags::NONBLOCK).bits() as i32)
            .open(path)?;
        let m=f.metadata()?;
        if !m.is_file()||!private_owner(&m)||m.len()>32768{bail!("invalid route configuration")}
        let mut raw=Vec::new();f.take(32769).read_to_end(&mut raw)?;
        if raw.len()>32768{bail!("route configuration too large")}
        Self::validate(serde_json::from_slice(&raw)?,local,dir.join("tuya-session.sock"))
    }
    fn approved(&self,did:&str,ip:Ipv4Addr)->bool{
        self.routes.get(&ip).is_some_and(|r|r.device_id==did)
    }
    fn connect(&self,addr:SocketAddr,timeout:Duration)->Result<DeviceSocket>{
        if let SocketAddr::V4(v)=addr {
            if self.local.iter().any(|n|n.contains(*v.ip())) {return DeviceSocket::direct(addr,timeout)}
            let r=self.routes.get(v.ip()).context("no approved Edge route")?;
            if v.port()!=6668{bail!("only Tuya TCP is allowed")}
            return DeviceSocket::edge(&self.socket,&r.binding_id)
        }
        bail!("invalid Edge endpoint")
    }
}
fn state()->&'static State{
    ROUTES.get_or_init(||{
        let Some(path)=std::env::var_os("TUYA_EDGE_TRANSPORT_CONFIG") else{return State::Disabled};
        let local=std::env::var("TUYA_NETWORKS").ok().and_then(|v|v.split(',').filter(|x|!x.trim().is_empty())
            .map(|x|Network::parse(x.trim())).collect::<Option<Vec<_>>>()).unwrap_or_default();
        match Table::load(Path::new(&path),local.clone()){
            Ok(t)=>State::Ready(t),
            Err(_)=>State::Invalid(local)
        }
    })
}
// A route can expand reachability for just this explicitly registered device;
// the existing local CIDR and grant/profile checks remain untouched.
pub(crate) fn allowed_device_address(networks:&[Network],did:&str,ip:Ipv4Addr)->bool{
    if networks.iter().any(|n|n.contains(ip)){return true}
    matches!(state(),State::Ready(t) if t.approved(did,ip))
}
/// Only explicit site/node/MAC/IP bindings are projected into the admin
/// inventory. DHCP observations alone never identify a native device.
pub(crate) fn registration_hint(site:&str,node:&str,mac:&str,ip:Ipv4Addr)->Option<&'static str>{
    let State::Ready(t)=state() else{return None};
    let r=t.routes.get(&ip)?;
    if r.site!=site||r.node!=node||r.mac!=mac{return None}
    Some(&r.device_id)
}
pub(crate) enum DeviceSocket{
    Direct(TcpStream),
    Edge{stream:UnixStream,prefetched:Option<u8>}
}
impl From<TcpStream> for DeviceSocket{
    fn from(t:TcpStream)->Self{Self::Direct(t)}
}
impl DeviceSocket{
    pub(crate) fn connect(addr:SocketAddr,timeout:Duration)->Result<Self>{
        match state(){
            State::Disabled=>Self::direct(addr,timeout),
            State::Ready(t)=>t.connect(addr,timeout),
            State::Invalid(local)=>{
                if let SocketAddr::V4(v)=addr{
                    if local.iter().any(|n|n.contains(*v.ip())){return Self::direct(addr,timeout)}
                }
                bail!("invalid Edge transport configuration")
            }
        }
    }
    fn direct(addr:SocketAddr,timeout:Duration)->Result<Self>{
        let s=TcpStream::connect_timeout(&addr,timeout)?;s.set_nodelay(true)?;Ok(s.into())
    }
    fn edge(path:&Path,binding:&str)->Result<Self>{
        let m=fs::symlink_metadata(path)?;
        if !m.file_type().is_socket()||!private_owner(&m){bail!("invalid private Edge socket")}
        let mut s=UnixStream::connect(path)?;
        s.set_read_timeout(Some(Duration::from_secs(8)))?;
        s.set_write_timeout(Some(Duration::from_secs(3)))?;
        s.write_all(format!("{binding}\n").as_bytes())?;
        let mut ack=[0u8;3];s.read_exact(&mut ack)?;
        if &ack!=b"OK\n"{bail!("Edge session denied")}
        Ok(Self::Edge{stream:s,prefetched:None})
    }
    pub(crate) fn set_read_timeout(&self,t:Option<Duration>)->io::Result<()>{
        match self{Self::Direct(s)=>s.set_read_timeout(t),Self::Edge{stream,..}=>stream.set_read_timeout(t)}
    }
    pub(crate) fn set_write_timeout(&self,t:Option<Duration>)->io::Result<()>{
        match self{Self::Direct(s)=>s.set_write_timeout(t),Self::Edge{stream,..}=>stream.set_write_timeout(t)}
    }
    // The native gateway listener peeks one byte before reading a frame.
    // Preserve it for Unix streams rather than losing protocol bytes.
    pub(crate) fn peek(&mut self,out:&mut [u8])->io::Result<usize>{
        if out.is_empty(){return Ok(0)}
        match self{
            Self::Direct(s)=>s.peek(out),
            Self::Edge{stream,prefetched}=>{
                if prefetched.is_none(){
                    let mut b=[0u8;1];if stream.read(&mut b)?==0{return Ok(0)}
                    *prefetched=Some(b[0]);
                }
                out[0]=prefetched.unwrap();Ok(1)
            }
        }
    }
}
impl Read for DeviceSocket{
    fn read(&mut self,b:&mut [u8])->io::Result<usize>{
        if b.is_empty(){return Ok(0)}
        match self{
            Self::Direct(s)=>s.read(b),
            Self::Edge{stream,prefetched}=>if let Some(byte)=prefetched.take(){b[0]=byte;Ok(1)}else{stream.read(b)}
        }
    }
}
impl Write for DeviceSocket{
    fn write(&mut self,b:&[u8])->io::Result<usize>{
        match self{Self::Direct(s)=>s.write(b),Self::Edge{stream,..}=>stream.write(b)}
    }
    fn flush(&mut self)->io::Result<()>{
        match self{Self::Direct(s)=>s.flush(),Self::Edge{stream,..}=>stream.flush()}
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::os::unix::{fs::{PermissionsExt,DirBuilderExt},net::UnixListener};
    fn route()->Route{Route{device_id:"native1".into(),binding_id:"edge1".into(),node:"node1".into(),site:"site1".into(),mac:"02:00:00:00:00:01".into(),address:"10.33.90.4".parse().unwrap()}}
    fn networks()->Vec<Network>{vec![Network::parse("10.10.10.0/24").unwrap()]}
    #[test]
    fn route_is_exact_and_non_overlapping(){
        let t=Table::validate(RouteFile{routes:vec![route()]},networks(),"/tmp/unused".into()).unwrap();
        assert!(t.approved("native1",route().address));
        assert!(!t.approved("native2",route().address));assert!(!t.approved("native1","10.33.90.5".parse().unwrap()));
        let mut overlap=route();overlap.address="10.10.10.4".parse().unwrap();
        assert!(Table::validate(RouteFile{routes:vec![overlap]},networks(),"/tmp/unused".into()).is_err());
        assert!(Table::validate(RouteFile{routes:vec![route(),route()]},networks(),"/tmp/unused".into()).is_err());
        assert!(t.connect("10.33.90.4:80".parse().unwrap(),Duration::from_secs(1)).is_err());
        assert!(t.connect("10.33.90.5:6668".parse().unwrap(),Duration::from_secs(1)).is_err());
    }
    #[test]
    fn private_socket_handshake_preserves_bytes()->Result<()>{
        let dir=std::env::temp_dir().join(format!("ts-edge-adapter-{}-{}",std::process::id(),jiff::Timestamp::now().as_nanosecond()));
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let path=dir.join("tuya-session.sock");
        let listener=UnixListener::bind(&path)?;
        fs::set_permissions(&path,fs::Permissions::from_mode(0o600))?;
        let w=std::thread::spawn(move||{
            let (mut s,_)=listener.accept().unwrap();let mut b=[0u8;6];s.read_exact(&mut b).unwrap();
            assert_eq!(&b,b"edge1\n");s.write_all(b"OK\nabc").unwrap();
            let mut data=[0;4];s.read_exact(&mut data).unwrap();assert_eq!(&data,b"ping");
        });
        let t=Table::validate(RouteFile{routes:vec![route()]},networks(),path.clone())?;
        let mut sock=t.connect("10.33.90.4:6668".parse().unwrap(),Duration::from_secs(1))?;
        let mut first=[0;1];assert_eq!(sock.peek(&mut first)?,1);assert_eq!(first[0],b'a');
        let mut b=[0;3];sock.read_exact(&mut b)?;assert_eq!(&b,b"abc");sock.write_all(b"ping")?;
        w.join().unwrap();fs::remove_dir_all(&dir)?;Ok(())
    }
}
