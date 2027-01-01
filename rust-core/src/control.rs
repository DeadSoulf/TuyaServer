//! Native relay command policy and read-before-write/readback state machine.
//! Used by the explicitly enabled, isolated native control pilot.
use crate::{access::Policy,storage::Storage};
use anyhow::Result;
use rusqlite::{params,OptionalExtension};
use serde_json::Value;
use std::{collections::HashSet,net::Ipv4Addr};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Failure { Invalid, Denied, Changed, Blocked, Unconfirmed, Busy }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Profile { Sy1, Sys, Zigbee }
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Target { source:String, gateway_or_device:String, child:Option<String>, address:Ipv4Addr, version:String, profile:Profile }
impl Target {
    pub fn source(&self)->&str{&self.source}
    pub fn device_id(&self)->&str{&self.gateway_or_device}
    pub fn child_id(&self)->Option<&str>{self.child.as_deref()}
    pub fn address(&self)->Ipv4Addr{self.address}
    pub fn version(&self)->&str{&self.version}
    pub fn dp(&self)->&'static str{if self.profile==Profile::Sys{"16"}else{"1"}}
}
#[derive(Default)]
pub struct Config {
    pub mobile_enabled:bool,
    pub wifi_enabled:bool,
    pub zigbee_enabled:bool,
    pub wifi_ids:HashSet<String>,
    pub zigbee_ids:HashSet<String>,
    pub networks:Vec<Network>,
}
#[derive(Clone,Copy)]
pub struct Network { base:u32, mask:u32 }
impl Network {
    pub fn parse(s:&str)->Option<Self>{
        let (addr,bits)=s.split_once('/')?;
        let ip=u32::from(addr.parse::<Ipv4Addr>().ok()?);
        let bits=bits.parse::<u32>().ok()?;
        if bits>30{return None}
        let mask=if bits==0{0}else{u32::MAX<<(32-bits)};
        if ip&mask!=ip{return None}
        Some(Self{base:ip,mask})
    }
    /// Enumerate only bounded configured subnets, excluding network/broadcast.
    pub(crate) fn bounded_hosts(self,limit:usize)->Option<Vec<Ipv4Addr>>{
        let count=u64::from(!self.mask).saturating_sub(1);
        if count>limit as u64{return None}
        Some((1..=count).map(|n|Ipv4Addr::from(self.base+(n as u32))).filter(|ip|self.contains(*ip)).collect())
    }
    pub(crate) fn contains(self,ip:Ipv4Addr)->bool{
        let i=u32::from(ip);
        i&self.mask==self.base && i!=self.base && i!=(self.base|!self.mask) &&
            !ip.is_unspecified()&&!ip.is_loopback()&&!ip.is_multicast()&&!ip.is_broadcast()
    }
}
fn valid(s:&str)->bool{!s.is_empty()&&s.len()<=128&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'||b==b'-')}
pub struct Command { pub source:String,pub expected:bool,pub value:bool }
pub struct Authorized { target:Target,expected:bool,value:bool }
impl Authorized {pub fn target(&self)->&Target{&self.target}}
/// Call only after authentication. Configuration defaults deny; authorization
/// must be repeated under the controller lock before physical execution.
pub fn authorize(db:&Storage,user:&str,cfg:&Config,cmd:&Command)->Result<std::result::Result<Authorized,Failure>>{
    let tx=db.connection().unchecked_transaction()?;
    let result=authorize_in(&tx,user,cfg,cmd)?;
    tx.commit()?;Ok(result)
}
pub(crate) fn authorize_in(tx:&rusqlite::Connection,user:&str,cfg:&Config,cmd:&Command)->Result<std::result::Result<Authorized,Failure>>{
    if cmd.expected==cmd.value{return Ok(Err(Failure::Invalid))}
    let (did,child)=if let Some(id)=cmd.source.strip_prefix("wifi:"){
        if !valid(id){return Ok(Err(Failure::Invalid))}
        (id,None)
    }else if let Some(ids)=cmd.source.strip_prefix("zigbee:"){
        let Some((g,n))=ids.split_once('/')else{return Ok(Err(Failure::Invalid))};
        if !valid(g)||n.is_empty()||n.len()>128||!n.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'-'|b':')){return Ok(Err(Failure::Invalid))}
        (g,Some(n))
    }else{return Ok(Err(Failure::Denied))};
    if !cfg.mobile_enabled||!Policy::load(&tx,user)?.control_granted(&cmd.source){return Ok(Err(Failure::Denied))}
    let row:Option<(String,String,String,Option<String>,Option<String>,bool,Option<String>)>=tx.query_row(
        "SELECT COALESCE(category,''),COALESCE(model,''),COALESCE(product,''),address,version,COALESCE(length(local_key),0)>0,dps FROM devices WHERE id=?1",[did],
        |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).optional()?;
    let Some((category,model,product,addr,version,true,cached))=row else{return Ok(Err(Failure::Denied))};
    let (Some(address),Some(version))=(addr.and_then(|s|s.parse::<Ipv4Addr>().ok()),version)else{return Ok(Err(Failure::Denied))};
    if !matches!(version.as_str(),"3.4"|"3.5")||!crate::edge_transport::allowed_device_address(&cfg.networks,did,address){return Ok(Err(Failure::Denied))}
    let profile=if let Some(cid)=child{
        if !cfg.zigbee_enabled||!cfg.zigbee_ids.contains(&format!("{did}/{cid}"))||category!="wg2"{return Ok(Err(Failure::Denied))}
        let permitted:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM zigbee_nodes WHERE gateway_id=?1 AND cid=?2 AND category='kg' AND product='LnAjU2Xj3hTvIHQ1')",params![did,cid],|r|r.get(0))?;
        if !permitted{return Ok(Err(Failure::Denied))}
        Profile::Zigbee
    }else{
        if !cfg.wifi_enabled||!cfg.wifi_ids.contains(did){return Ok(Err(Failure::Denied))}
        let p=match (category.as_str(),model.as_str(),product.as_str()){
            (_,"TO-Q-SY1-JWT","jdj6ccklup7btq3a")=>Profile::Sy1,
            ("dlq","TO-Q-SYS-JWT","npz3qtdolailwnw3")=>Profile::Sys,
            _=>return Ok(Err(Failure::Denied)),
        };
        let dp=if p==Profile::Sys{"16"}else{"1"};
        if cached.as_deref().and_then(|v|serde_json::from_str::<Value>(v).ok()).and_then(|v|v.get(dp).and_then(Value::as_bool))!=Some(cmd.expected){return Ok(Err(Failure::Changed))}
        p
    };
    Ok(Ok(Authorized{target:Target{source:cmd.source.clone(),gateway_or_device:did.into(),child:child.map(str::to_owned),address,version,profile},expected:cmd.expected,value:cmd.value}))
}
/// Adapter must authenticate responses and bind Zigbee replies to the exact CID.
/// A single controller lock must serialize polling, commands and settings changes.
pub trait Transport {
    fn read(&mut self,target:&Target)->Result<Readback>;
    fn write_once(&mut self,target:&Target,value:bool)->Result<()>;
}
pub struct Readback {pub source:String,pub dps:Value}
fn state(target:&Target,r:&Readback)->Option<bool>{
    if r.source!=target.source{return None}
    r.dps.get(target.dp()).and_then(Value::as_bool)
}
fn protected_on(target:&Target,r:&Readback,value:bool)->bool{
    if target.profile!=Profile::Sys||!value{return true}
    matches!(r.dps.get("108").and_then(Value::as_str),Some("Full_Control"|"Remote_Mode")) &&
    matches!(r.dps.get("110").and_then(Value::as_str),Some("Normal"|"Manual_ON"|"Manual_OFF"|"Remote_ON"|"Remote_OFF"|"Timing_switch_ON"|"Timing_switch_OFF")) &&
    r.dps.get("11").and_then(Value::as_bool)==Some(false)
}
/// A failed/ambiguous write is never repeated automatically. Readback is the only success criterion.
/// This API does not open sockets itself; the isolated pilot supplies the transport.
pub fn execute(t:&mut impl Transport,cmd:Authorized,recheck:impl FnOnce()->Result<bool>)->std::result::Result<bool,Failure>{
    let before=t.read(&cmd.target).map_err(|_|Failure::Unconfirmed)?;
    let before_value=state(&cmd.target,&before).ok_or(Failure::Unconfirmed)?;
    if before_value!=cmd.expected{return Err(Failure::Changed)}
    if !protected_on(&cmd.target,&before,cmd.value){return Err(Failure::Blocked)}
    if !recheck().map_err(|_|Failure::Denied)?{return Err(Failure::Denied)}
    t.write_once(&cmd.target,cmd.value).map_err(|_|Failure::Unconfirmed)?;
    let after=t.read(&cmd.target).map_err(|_|Failure::Unconfirmed)?;
    if state(&cmd.target,&after)!=Some(cmd.value){return Err(Failure::Unconfirmed)}
    Ok(cmd.value)
}
#[cfg(test)]
mod tests{
    use super::*;
    use serde_json::json;
    use std::collections::VecDeque;
    struct Mock{reads:VecDeque<Readback>,writes:usize,fail:bool}
    impl Transport for Mock{
        fn read(&mut self,_:&Target)->Result<Readback>{self.reads.pop_front().ok_or_else(||anyhow::anyhow!("no reply"))}
        fn write_once(&mut self,_:&Target,_:bool)->Result<()>{self.writes+=1;if self.fail{anyhow::bail!("timeout")}Ok(())}
    }
    fn cmd(profile:Profile)->Authorized{Authorized{target:Target{source:"wifi:test".into(),gateway_or_device:"test".into(),child:None,address:"192.0.2.2".parse().unwrap(),version:"3.5".into(),profile},expected:false,value:true}}
    fn read(v:Value)->Readback{Readback{source:"wifi:test".into(),dps:v}}
    fn mock(v:Vec<Readback>)->Mock{Mock{reads:v.into(),writes:0,fail:false}}
    #[test]fn confirmed_and_stale(){
        let mut m=mock(vec![read(json!({"1":false})),read(json!({"1":true}))]);
        assert_eq!(execute(&mut m,cmd(Profile::Sy1),||Ok(true)),Ok(true));assert_eq!(m.writes,1);
        let mut m=mock(vec![read(json!({"1":true}))]);assert_eq!(execute(&mut m,cmd(Profile::Sy1),||Ok(true)),Err(Failure::Changed));assert_eq!(m.writes,0);
    }
    #[test]fn uncertain_no_retry_and_revocation(){
        let mut m=mock(vec![read(json!({"1":false})),read(json!({"1":false}))]);assert_eq!(execute(&mut m,cmd(Profile::Sy1),||Ok(true)),Err(Failure::Unconfirmed));assert_eq!(m.writes,1);
        let mut m=mock(vec![read(json!({"1":false}))]);m.fail=true;assert_eq!(execute(&mut m,cmd(Profile::Sy1),||Ok(true)),Err(Failure::Unconfirmed));assert_eq!(m.writes,1);
        let mut m=mock(vec![read(json!({"1":false}))]);assert_eq!(execute(&mut m,cmd(Profile::Sy1),||Ok(false)),Err(Failure::Denied));assert_eq!(m.writes,0);
    }
    #[test]fn protection_and_wrong_source(){
        let mut m=mock(vec![read(json!({"16":false,"108":"Remote_Mode","110":"Over_Current_Trip","11":false}))]);assert_eq!(execute(&mut m,cmd(Profile::Sys),||Ok(true)),Err(Failure::Blocked));assert_eq!(m.writes,0);
        let mut m=mock(vec![Readback{source:"zigbee:other/relay".into(),dps:json!({"1":false})}]);assert_eq!(execute(&mut m,cmd(Profile::Zigbee),||Ok(true)),Err(Failure::Unconfirmed));assert_eq!(m.writes,0);
        let mut m=mock(vec![read(json!({"16":false,"108":"Full_Control","110":"Normal","11":false})),read(json!({"16":true}))]);assert_eq!(execute(&mut m,cmd(Profile::Sys),||Ok(true)),Ok(true));
    }
    #[test]fn networks(){
        let n=Network::parse("192.0.2.0/24").unwrap();assert!(n.contains("192.0.2.2".parse().unwrap()));assert!(!n.contains("192.0.2.0".parse().unwrap()));assert!(!n.contains("192.0.2.255".parse().unwrap()));assert!(Network::parse("192.0.2.2/24").is_none());
    }
}
