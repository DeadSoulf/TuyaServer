//! Bounded encrypted ESPHome native API client. Only generated protobuf types are
//! reused from esphome-client; its TCP decoder is not used (fragmentation bug).
use anyhow::{bail,Result};
use base64ct::{Base64,Encoding};
use esphome_client::types::{self as t,EspHomeMessage as M};
use serde::{Serialize,Deserialize};
use serde_json::{Value,json};
use std::{collections::{BTreeMap,BTreeSet},io::{Read,Write},net::{TcpStream,SocketAddr,Ipv4Addr},time::{Duration,Instant}};
use zeroize::Zeroizing;

const LIMIT:usize=65535;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
pub(crate) struct Entity{
    pub key:String,pub name:String,pub kind:String,pub unit:String,pub class:String,
    pub value:Value,
}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub(crate) struct Snapshot{pub name:String,pub mac:String,pub firmware:String,pub entities:Vec<Entity>}

pub(crate) fn key(raw:&str)->Result<Zeroizing<Vec<u8>>>{
    if raw.len()!=44{bail!("invalid ESPHome key")}
    let v=Zeroizing::new(Base64::decode_vec(raw).map_err(|_|anyhow::anyhow!("invalid ESPHome key"))?);
    if v.len()!=32||Base64::encode_string(&v)!=raw{bail!("invalid ESPHome key")}Ok(v)
}
fn bounded(s:&str,max:usize)->String{s.chars().filter(|c|!c.is_control()).take(max).collect()}
fn identity(mac:&str)->Result<String>{
    let v=mac.replace(':',"").to_ascii_lowercase();
    if v.len()!=12||!v.bytes().all(|c|c.is_ascii_hexdigit())||v=="000000000000"{bail!("invalid ESPHome identity")}Ok(v)
}
fn remaining(deadline:Instant)->Result<Duration>{
    let left=deadline.saturating_duration_since(Instant::now());
    if left.is_zero(){bail!("ESPHome deadline")}Ok(left)
}
fn read_exact(s:&mut TcpStream,mut dst:&mut[u8],deadline:Instant)->Result<()>{
    while !dst.is_empty(){
        s.set_read_timeout(Some(remaining(deadline)?))?;
        match s.read(dst){Ok(0)=>bail!("ESPHome disconnected"),Ok(n)=>dst=&mut dst[n..],Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,Err(e)=>return Err(e.into())}
    }Ok(())
}
fn write_all(s:&mut TcpStream,mut bytes:&[u8],deadline:Instant)->Result<()>{
    while !bytes.is_empty(){s.set_write_timeout(Some(remaining(deadline)?))?;
        match s.write(bytes){Ok(0)=>bail!("ESPHome disconnected"),Ok(n)=>bytes=&bytes[n..],Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,Err(e)=>return Err(e.into())}
    }Ok(())
}
fn frame(s:&mut TcpStream,deadline:Instant)->Result<Vec<u8>>{
    let mut h=[0;3];read_exact(s,&mut h,deadline)?;
    if h[0]!=1{bail!("encrypted ESPHome transport required")}
    let size=u16::from_be_bytes([h[1],h[2]]) as usize;
    if size==0||size>LIMIT{bail!("invalid ESPHome frame")}
    let mut v=vec![0;size];read_exact(s,&mut v,deadline)?;Ok(v)
}
fn send_frame(s:&mut TcpStream,p:&[u8],deadline:Instant)->Result<()>{
    if p.len()>LIMIT{bail!("ESPHome frame too large")}
    let n=(p.len() as u16).to_be_bytes();write_all(s,&[1,n[0],n[1]],deadline)?;write_all(s,p,deadline)
}
fn handshake(s:&mut TcpStream,key:&[u8],deadline:Instant)->Result<snow::TransportState>{
    let key:&[u8;32]=key.try_into()?;
    let mut hs=snow::Builder::new("Noise_NNpsk0_25519_ChaChaPoly_SHA256".parse()?).prologue(b"NoiseAPIInit\0\0")?.psk(0,key)?.build_initiator()?;
    send_frame(s,&[],deadline)?;
    let mut message=vec![0;256];let n=hs.write_message(&[],&mut message[1..])?;message.truncate(n+1);
    send_frame(s,&message,deadline)?;
    let hello=frame(s,deadline)?;if hello.first()!=Some(&1)||hello.len()>512{bail!("invalid ESPHome server hello")}
    let response=frame(s,deadline)?;
    if response.first()!=Some(&0){bail!("ESPHome authentication failed")}
    let mut out=[0;256];hs.read_message(&response[1..],&mut out)?;
    Ok(hs.into_transport_mode()?)
}
fn send(s:&mut TcpStream,c:&mut snow::TransportState,m:M,deadline:Instant)->Result<()>{
    let p:Vec<u8>=m.into();if p.len()>4096{bail!("message too large")}
    let mut enc=vec![0;p.len()+16];let n=c.write_message(&p,&mut enc)?;send_frame(s,&enc[..n],deadline)
}
fn recv(s:&mut TcpStream,c:&mut snow::TransportState,deadline:Instant)->Result<Option<M>>{
    let p=frame(s,deadline)?;let mut dec=vec![0;p.len()];let n=c.read_message(&p,&mut dec)?;dec.truncate(n);
    if n<4||u16::from_be_bytes([dec[2],dec[3]]) as usize!=n-4{bail!("invalid encrypted ESPHome payload")}
    // Unknown protocol additions are ignored, never interpreted as a command.
    Ok(M::try_from(dec).ok())
}
fn entity_id(d:u32,k:u32)->String{format!("{d}-{k}")}
fn add(map:&mut BTreeMap<String,Entity>,d:u32,k:u32,kind:&str,name:&str,object:&str,unit:&str,class:&str)->Result<()>{
    if map.len()>=128{bail!("ESPHome entity limit")}
    let key=entity_id(d,k);let name=bounded(if name.is_empty(){object}else{name},100);
    let e=Entity{key:key.clone(),name,kind:kind.into(),unit:bounded(unit,32),class:bounded(class,64),value:Value::Null};
    if map.insert(key,e).is_some(){bail!("duplicate ESPHome entity")}Ok(())
}
fn state(map:&mut BTreeMap<String,Entity>,d:u32,k:u32,kind:&str,v:Value){
    if let Some(e)=map.get_mut(&entity_id(d,k)){if e.kind==kind{e.value=v}}
}
fn number(v:f32)->Value{if v.is_finite(){json!(v)}else{Value::Null}}
fn ingest(map:&mut BTreeMap<String,Entity>,m:M)->Result<bool>{
    macro_rules! simple{($v:ident,$kind:literal)=>{add(map,$v.device_id,$v.key,$kind,&$v.name,&$v.object_id,"","")?}}
    macro_rules! st{($v:ident,$kind:literal,$value:expr)=>{state(map,$v.device_id,$v.key,$kind,$value)}}
    match m{
        M::ListEntitiesSensorResponse(v)=>add(map,v.device_id,v.key,"sensor",&v.name,&v.object_id,&v.unit_of_measurement,&v.device_class)?,
        M::ListEntitiesBinarySensorResponse(v)=>add(map,v.device_id,v.key,"binary_sensor",&v.name,&v.object_id,"",&v.device_class)?,
        M::ListEntitiesTextSensorResponse(v)=>add(map,v.device_id,v.key,"text_sensor",&v.name,&v.object_id,"",&v.device_class)?,
        M::ListEntitiesSwitchResponse(v)=>simple!(v,"switch"),
        M::ListEntitiesLightResponse(v)=>simple!(v,"light"),
        M::ListEntitiesFanResponse(v)=>simple!(v,"fan"),
        M::ListEntitiesCoverResponse(v)=>simple!(v,"cover"),
        M::ListEntitiesClimateResponse(v)=>simple!(v,"climate"),
        M::ListEntitiesNumberResponse(v)=>add(map,v.device_id,v.key,"number",&v.name,&v.object_id,&v.unit_of_measurement,"")?,
        M::ListEntitiesSelectResponse(v)=>simple!(v,"select"),
        M::ListEntitiesButtonResponse(v)=>simple!(v,"button"),
        M::ListEntitiesTextResponse(v)=>simple!(v,"text"),
        M::ListEntitiesCameraResponse(v)=>simple!(v,"camera"),
        M::ListEntitiesLockResponse(v)=>simple!(v,"lock"),
        M::ListEntitiesWaterHeaterResponse(v)=>simple!(v,"water_heater"),
        M::ListEntitiesSirenResponse(v)=>simple!(v,"siren"),
        M::ListEntitiesMediaPlayerResponse(v)=>simple!(v,"media_player"),
        M::ListEntitiesAlarmControlPanelResponse(v)=>simple!(v,"alarm_control_panel"),
        M::ListEntitiesDateResponse(v)=>simple!(v,"date"),
        M::ListEntitiesTimeResponse(v)=>simple!(v,"time"),
        M::ListEntitiesEventResponse(v)=>simple!(v,"event"),
        M::ListEntitiesValveResponse(v)=>simple!(v,"valve"),
        M::ListEntitiesDateTimeResponse(v)=>simple!(v,"datetime"),
        M::ListEntitiesUpdateResponse(v)=>simple!(v,"update"),
        M::ListEntitiesInfraredResponse(v)=>simple!(v,"infrared"),
        M::ListEntitiesRadioFrequencyResponse(v)=>simple!(v,"radio_frequency"),
        M::SensorStateResponse(v)=>st!(v,"sensor",if v.missing_state{Value::Null}else{number(v.state)}),
        M::BinarySensorStateResponse(v)=>st!(v,"binary_sensor",if v.missing_state{Value::Null}else{json!(v.state)}),
        M::TextSensorStateResponse(v)=>st!(v,"text_sensor",if v.missing_state{Value::Null}else{json!(bounded(&v.state,256))}),
        M::SwitchStateResponse(v)=>st!(v,"switch",json!(v.state)),
        M::LightStateResponse(v)=>st!(v,"light",json!(v.state)),
        M::FanStateResponse(v)=>st!(v,"fan",json!(v.state)),
        M::CoverStateResponse(v)=>st!(v,"cover",json!(v.current_operation)),
        M::NumberStateResponse(v)=>st!(v,"number",if v.missing_state{Value::Null}else{number(v.state)}),
        M::SelectStateResponse(v)=>st!(v,"select",if v.missing_state{Value::Null}else{json!(bounded(&v.state,256))}),
        M::SirenStateResponse(v)=>st!(v,"siren",json!(v.state)),
        M::MediaPlayerStateResponse(v)=>st!(v,"media_player",json!(v.state)),
        M::LockStateResponse(v)=>st!(v,"lock",json!(v.state)),
        M::AlarmControlPanelStateResponse(v)=>st!(v,"alarm_control_panel",json!(v.state)),
        M::DateStateResponse(v)=>st!(v,"date",if v.missing_state||!(1..=12).contains(&v.month)||!(1..=31).contains(&v.day){Value::Null}else{json!(format!("{:04}-{:02}-{:02}",v.year,v.month,v.day))}),
        M::TimeStateResponse(v)=>st!(v,"time",if v.missing_state||v.hour>23||v.minute>59||v.second>59{Value::Null}else{json!(format!("{:02}:{:02}:{:02}",v.hour,v.minute,v.second))}),
        M::DateTimeStateResponse(v)=>st!(v,"datetime",if v.missing_state{Value::Null}else{json!(v.epoch_seconds)}),
        M::UpdateStateResponse(v)=>st!(v,"update",if v.missing_state{Value::Null}else{json!(bounded(&v.current_version,64))}),
        // Text entities may be password fields; never store their writeable values.
        // Climate, valve and water-heater metadata are enumerated, but their optional
        // numeric fields need capability-aware interpretation before showing values.
        M::ListEntitiesDoneResponse(_)=>return Ok(true),
        _=>{}
    }Ok(false)
}
pub(crate) fn snapshot(ip:Ipv4Addr,port:u16,key:&[u8])->Result<Snapshot>{
    exchange(ip,port,key,None).map(|(s,_)|s)
}
pub(crate) struct SwitchIntent<'a>{pub mac:&'a str,pub entity:&'a str,pub expected:bool,pub value:bool}
pub(crate) fn switch_once(ip:Ipv4Addr,port:u16,key:&[u8],intent:SwitchIntent<'_>)->Result<bool>{
    exchange(ip,port,key,Some(intent)).map(|(_,confirmed)|confirmed)
}
fn exchange(ip:Ipv4Addr,port:u16,key:&[u8],intent:Option<SwitchIntent<'_>>)->Result<(Snapshot,bool)>{
    if key.len()!=32||port==0{bail!("invalid ESPHome connection")}
    let deadline=Instant::now()+Duration::from_secs(10);
    let mut s=TcpStream::connect_timeout(&SocketAddr::from((ip,port)),Duration::from_secs(2))?;
    let mut c=handshake(&mut s,key,deadline)?;
    send(&mut s,&mut c,M::HelloRequest(t::HelloRequest{client_info:"TuyaServer".into(),api_version_major:1,api_version_minor:16}),deadline)?;
    let mut hello=None;
    for _ in 0..32{match recv(&mut s,&mut c,deadline)?{
        Some(M::HelloResponse(v))=>{if v.api_version_major!=1{bail!("unsupported ESPHome protocol")}hello=Some(v.api_version_minor);break},
        Some(M::PingRequest(_))=>send(&mut s,&mut c,M::PingResponse(t::PingResponse{}),deadline)?,
        _=>{}
    }}
    let minor=hello.ok_or_else(||anyhow::anyhow!("ESPHome hello missing"))?;
    if minor<14{
        // Older encrypted peers still require the legacy empty authentication request.
        send(&mut s,&mut c,M::AuthenticationRequest(t::AuthenticationRequest{password:String::new()}),deadline)?;
        let mut accepted=false;
        for _ in 0..32{match recv(&mut s,&mut c,deadline)?{
            Some(M::AuthenticationResponse(v))=>{if v.invalid_password{bail!("ESPHome legacy password required")}accepted=true;break},
            Some(M::PingRequest(_))=>send(&mut s,&mut c,M::PingResponse(t::PingResponse{}),deadline)?,
            _=>{}
        }}
        if !accepted{bail!("ESPHome authentication missing")}
    }
    send(&mut s,&mut c,M::DeviceInfoRequest(t::DeviceInfoRequest{}),deadline)?;
    send(&mut s,&mut c,M::ListEntitiesRequest(t::ListEntitiesRequest{}),deadline)?;
    let mut info=None;let mut entries=BTreeMap::new();let mut eligible=BTreeSet::new();let mut done=false;
    for _ in 0..384{match recv(&mut s,&mut c,deadline)?{
        Some(M::DeviceInfoResponse(v))=>info=Some((bounded(&v.name,100),identity(&v.mac_address)?,bounded(&v.esphome_version,64))),
        Some(M::PingRequest(_))=>send(&mut s,&mut c,M::PingResponse(t::PingResponse{}),deadline)?,
        Some(m)=>{
            if let M::ListEntitiesSwitchResponse(v)=&m{
                // Do not offer diagnostic, configuration, restart or assumed-state switches.
                if !v.assumed_state&&!v.disabled_by_default&&v.entity_category==0&&matches!(v.device_class.as_str(),""|"switch"|"outlet"){
                    eligible.insert(entity_id(v.device_id,v.key));
                }
            }
            if ingest(&mut entries,m)?{done=true}
        },
        None=>{}
    }if done&&info.is_some(){break}}
    if !done{bail!("incomplete ESPHome list")}
    let (name,mac,firmware)=info.ok_or_else(||anyhow::anyhow!("missing ESPHome identity"))?;
    send(&mut s,&mut c,M::SubscribeStatesRequest(t::SubscribeStatesRequest{}),deadline)?;
    let until=deadline.min(Instant::now()+Duration::from_secs(2));
    for _ in 0..384{
        if Instant::now()>=until{break}
        match recv(&mut s,&mut c,until){
            Ok(Some(M::PingRequest(_)))=>{send(&mut s,&mut c,M::PingResponse(t::PingResponse{}),until)?;},
            Ok(Some(m))=>{ingest(&mut entries,m)?;
                if intent.as_ref().is_some_and(|i|entries.get(i.entity).is_some_and(|e|e.value.is_boolean())){break}
            },
            Ok(None)=>{},
            Err(_)=>{if intent.is_some(){bail!("ESPHome initial state unavailable")}break}
        }
    }
    let mut confirmed=false;
    if let Some(cmd)=intent{
        if cmd.mac!=mac||cmd.expected==cmd.value||!eligible.contains(cmd.entity)||
            entries.get(cmd.entity).is_none_or(|e|e.kind!="switch"||e.value.as_bool()!=Some(cmd.expected)){
            bail!("ESPHome switch identity, profile or expected state not confirmed")
        }
        let (d,k)=cmd.entity.split_once('-').ok_or_else(||anyhow::anyhow!("invalid switch key"))?;
        let (device_id,key)=(d.parse::<u32>()?,k.parse::<u32>()?);
        // No retry after a send attempt, including partial write or timeout.
        let command_deadline=Instant::now()+Duration::from_secs(3);
        if send(&mut s,&mut c,M::SwitchCommandRequest(t::SwitchCommandRequest{key,state:cmd.value,device_id}),command_deadline).is_ok(){
            for _ in 0..128{
                match recv(&mut s,&mut c,command_deadline){
                    Ok(Some(M::SwitchStateResponse(v))) if v.device_id==device_id&&v.key==key&&v.state==cmd.value=>{confirmed=true;break},
                    Ok(Some(M::PingRequest(_)))=>{if send(&mut s,&mut c,M::PingResponse(t::PingResponse{}),command_deadline).is_err(){break}},
                    Ok(_)=>{},
                    Err(_)=>break
                }
            }
        }
    }
    Ok((Snapshot{name,mac,firmware,entities:entries.into_values().collect()},confirmed))
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn invalid_key_identity_and_values(){
        assert!(key("abc").is_err());assert!(key(&Base64::encode_string(&[7;32])).is_ok());
        assert_eq!(identity("12:34:56:78:AB:CD").unwrap(),"12345678abcd");
        assert!(identity("00:00:00:00:00:00").is_err());assert!(number(f32::NAN).is_null());
    }
    // Independent Noise responder: verify that actual wire exchange succeeds,
    // fragmented encrypted frames are reassembled, and only read requests arrive.
    #[test]fn encrypted_snapshot_wrong_key_and_switch_policy(){
        use std::net::TcpListener;
        for mode in 0..6{
            let wrong=mode==1;
            let l=TcpListener::bind("127.0.0.1:0").unwrap();let port=l.local_addr().unwrap().port();
            let server=std::thread::spawn(move||->Result<()>{
                let(mut s,_)=l.accept()?;let end=Instant::now()+Duration::from_secs(8);
                let mut hello=[0;3];read_exact(&mut s,&mut hello,end)?;
                assert_eq!(hello,[1,0,0]);
                let msg=frame(&mut s,end)?;assert_eq!(msg[0],0);
                let mut hs=snow::Builder::new("Noise_NNpsk0_25519_ChaChaPoly_SHA256".parse()?)
                    .prologue(b"NoiseAPIInit\0\0")?.psk(0,&[7u8;32])?.build_responder()?;
                let mut p=[0;256];
                if hs.read_message(&msg[1..],&mut p).is_err(){assert!(wrong);return Ok(())}
                send_frame(&mut s,b"\x01fixture\0aabbccddee01\0",end)?;
                let mut p=[0;256];let n=hs.write_message(&[],&mut p[1..])?;
                // Split response into single bytes to exercise framing under TCP fragmentation.
                let n=n+1;let mut bytes=vec![1,(n>>8) as u8,n as u8];bytes.extend_from_slice(&p[..n]);
                for x in bytes{write_all(&mut s,&[x],end)?;std::thread::sleep(Duration::from_micros(100))}
                let mut c=hs.into_transport_mode()?;
                if wrong{return Ok(())}
                assert!(matches!(recv(&mut s,&mut c,end)?,Some(M::HelloRequest(_))));
                send(&mut s,&mut c,M::HelloResponse(t::HelloResponse{name:"fixture".into(),server_info:"fixture".into(),api_version_major:1,api_version_minor:16}),end)?;
                assert!(matches!(recv(&mut s,&mut c,end)?,Some(M::DeviceInfoRequest(_))));
                assert!(matches!(recv(&mut s,&mut c,end)?,Some(M::ListEntitiesRequest(_))));
                send(&mut s,&mut c,M::DeviceInfoResponse(t::DeviceInfoResponse{name:"fixture".into(),mac_address:"AA:BB:CC:DD:EE:01".into(),esphome_version:"test".into(),..Default::default()}),end)?;
                send(&mut s,&mut c,M::ListEntitiesSensorResponse(t::ListEntitiesSensorResponse{object_id:"power".into(),name:"Power".into(),key:42,unit_of_measurement:"W".into(),device_class:"power".into(),..Default::default()}),end)?;
                send(&mut s,&mut c,M::ListEntitiesSwitchResponse(t::ListEntitiesSwitchResponse{object_id:"switch".into(),name:"Switch".into(),key:43,assumed_state:mode==4,..Default::default()}),end)?;
                send(&mut s,&mut c,M::ListEntitiesDoneResponse(t::ListEntitiesDoneResponse{}),end)?;
                assert!(matches!(recv(&mut s,&mut c,end)?,Some(M::SubscribeStatesRequest(_))));
                send(&mut s,&mut c,M::PingRequest(t::PingRequest{}),end)?;
                assert!(matches!(recv(&mut s,&mut c,end)?,Some(M::PingResponse(_))));
                send(&mut s,&mut c,M::SensorStateResponse(t::SensorStateResponse{key:42,state:21.5,missing_state:false,device_id:0}),end)?;
                send(&mut s,&mut c,M::SwitchStateResponse(t::SwitchStateResponse{key:43,state:true,device_id:0}),end)?;
                if matches!(mode,2|5){
                    let Some(M::SwitchCommandRequest(cmd))=recv(&mut s,&mut c,end)? else{bail!("expected exactly one command")};
                    assert_eq!((cmd.device_id,cmd.key,cmd.state),(0,43,false));
                    if mode==2{send(&mut s,&mut c,M::SwitchStateResponse(t::SwitchStateResponse{key:43,state:false,device_id:0}),end)?;}
                }else if matches!(mode,3|4){
                    assert!(recv(&mut s,&mut c,end).is_err(),"invalid command must not be sent");
                }
                Ok(())
            });
            if mode<2{
                let v=snapshot(Ipv4Addr::LOCALHOST,port,&[if wrong{8}else{7};32]);
                if wrong{assert!(v.is_err())}else{let v=v.unwrap();assert_eq!(v.mac,"aabbccddee01");assert_eq!(v.entities.len(),2);assert_eq!(v.entities[0].value,21.5);assert_eq!(v.entities[1].value,true);}
            }else{
                let v=switch_once(Ipv4Addr::LOCALHOST,port,&[7;32],SwitchIntent{mac:"aabbccddee01",entity:"0-43",expected:mode!=3,value:mode==3});
                match mode{2=>assert!(v.unwrap()),5=>assert!(!v.unwrap()),_=>assert!(v.is_err())}
            }
            server.join().unwrap().unwrap();
        }
    }
    #[test]fn fragmented_frame_and_truncation(){
        use std::net::TcpListener;
        let l=TcpListener::bind("127.0.0.1:0").unwrap();let addr=l.local_addr().unwrap();
        let t=std::thread::spawn(move||{let(mut s,_)=l.accept().unwrap();for b in [1,0,5,1,2,3,4,5]{s.write_all(&[b]).unwrap();std::thread::sleep(Duration::from_millis(2));}s.write_all(&[1,0,5,1,2]).unwrap();});
        let mut s=TcpStream::connect(addr).unwrap();let end=Instant::now()+Duration::from_secs(2);
        assert_eq!(frame(&mut s,end).unwrap(),vec![1,2,3,4,5]);assert!(frame(&mut s,end).is_err());t.join().unwrap();
    }
}
