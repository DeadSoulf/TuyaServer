//! Independent ESPHome LAN adapter, admin-only discovery and read-only web_server REST.
use super::*;
use crate::control::Network;
use std::{collections::{BTreeMap,BTreeSet},io::Read,net::{Ipv4Addr,SocketAddr,UdpSocket},time::{Duration,Instant}};
const NATIVE:&str="_esphomelib._tcp.local";
const WEB:&str="_http._tcp.local";
fn allowed(ip:Ipv4Addr,nets:&[Network])->bool{ip.is_private()&&nets.iter().any(|n|n.contains(ip))}
fn invalid()->ApiError{ApiError(StatusCode::BAD_REQUEST,"Некорректный адрес, порт или имя ESPHome")}
fn admin(app:&App,c:&Connection,h:&HeaderMap)->std::result::Result<crate::auth::PublicAccount,ApiError>{
    let u=principal(app,c,h)?.ok_or_else(unauth)?;if !app.production||u.role!="admin"{return Err(denied())}Ok(u)
}
fn nets()->std::result::Result<Vec<Network>,ApiError>{
    super::registry::networks().map_err(|_|ApiError(StatusCode::BAD_REQUEST,"Настройте разрешённую локальную сеть (TUYA_NETWORKS)"))
}
fn word(b:&[u8],i:usize)->Option<u16>{Some(u16::from_be_bytes(b.get(i..i+2)?.try_into().ok()?))}
/// Bounded DNS name decompression; reject forward pointers, loops and invalid labels.
fn name(b:&[u8],pos:&mut usize)->Option<String>{
    let mut p=*pos;let mut jumped=false;let mut parts=Vec::new();let mut len=0;
    for _ in 0..128{
        let n=*b.get(p)?;
        if n&0xc0==0xc0{
            let q=(((n&63)as usize)<<8)|*b.get(p+1)? as usize;
            if q>=p{return None}if !jumped{*pos=p+2;jumped=true}p=q;continue
        }
        if n>63{return None}p+=1;
        if n==0{if !jumped{*pos=p}return Some(parts.join("."))}
        let label=std::str::from_utf8(b.get(p..p+n as usize)?).ok()?;
        if label.contains('.')||label.chars().any(char::is_control){return None}
        len+=label.len()+1;if len>254{return None}
        parts.push(label.to_owned());p+=n as usize;
    }None
}
fn query(service:&str)->Vec<u8>{
    let mut b=vec![0,0,0,0,0,1,0,0,0,0,0,0];
    for label in service.split('.'){b.push(label.len() as u8);b.extend(label.as_bytes())}
    b.extend([0,0,12,0x80,1]);b
}
#[derive(Default)]struct Record{port:Option<u16>,host:Option<String>,ptr:bool,txt:BTreeSet<String>,macs:BTreeSet<String>}
fn canonical_mac(s:&str)->Option<String>{
    let value=match s.len(){
        12=>s.to_owned(),
        17 if s.is_ascii()&&matches!(s.as_bytes()[2],b':'|b'-')=>{
            let parts=s.split(s.as_bytes()[2] as char);
            if !parts.clone().all(|p|p.len()==2)||parts.clone().count()!=6{return None}
            parts.collect::<String>()
        },
        _=>return None,
    };
    if !value.bytes().all(|b|b.is_ascii_hexdigit())||value=="000000000000"||u8::from_str_radix(&value[..2],16).ok()?&1!=0{return None}
    Some(value.to_ascii_lowercase())
}
fn records(b:&[u8])->Option<BTreeMap<String,Record>>{
    if b.len()<12||b.len()>8192||b[2]&0x80==0||b[3]&0x0f!=0{return None}
    let q=word(b,4)? as usize;
    let total=word(b,6)? as usize+word(b,8)? as usize+word(b,10)? as usize;
    if q>16||total>128{return None}
    let mut p=12;for _ in 0..q{name(b,&mut p)?;p+=4;if p>b.len(){return None}}
    let mut out:BTreeMap<String,Record>=BTreeMap::new();
    for _ in 0..total{
        let owner=name(b,&mut p)?.to_ascii_lowercase();let kind=word(b,p)?;let class=word(b,p+2)?&0x7fff;
        let live=b.get(p+4..p+8)?.iter().any(|x|*x!=0);
        let size=word(b,p+8)? as usize;p+=10;let end=p.checked_add(size)?;let data=b.get(p..end)?;
        if class==1&&live{
            if kind==12&&matches!(owner.as_str(),NATIVE|WEB){
                let mut start=p;let n=name(b,&mut start)?.to_ascii_lowercase();
                if start!=end{return None}
                if n.strip_suffix(&format!(".{owner}")).is_some_and(|s|!s.is_empty()){out.entry(n).or_default().ptr=true}
            }else if owner.ends_with(&format!(".{NATIVE}"))||owner.ends_with(&format!(".{WEB}")){
                let r=out.entry(owner).or_default();
                if kind==33&&size>=7{
                    let port=word(b,p+4)?;let mut start=p+6;let target=name(b,&mut start)?;
                    if start!=end||port==0||!target.to_ascii_lowercase().ends_with(".local"){return None}
                    r.port=Some(port);r.host=Some(target);
                }else if kind==16{
                    let mut i=0;while i<data.len(){
                        let n=data[i] as usize;i+=1;let v=data.get(i..i+n)?;i+=n;
                        if let Ok(s)=std::str::from_utf8(v){if let Some((k,value))=s.split_once('='){if !value.is_empty(){r.txt.insert(k.to_ascii_lowercase());if k.eq_ignore_ascii_case("mac"){if let Some(mac)=canonical_mac(value){r.macs.insert(mac);}}}}}
                    }
                }
            }
        }p=end;
    }Some(out)
}
fn results(records:&BTreeMap<(Ipv4Addr,String),Record>)->Vec<Value>{
    let mut nodes=BTreeMap::<(Ipv4Addr,String),(Option<u16>,Option<u16>,BTreeSet<String>)>::new();
    for ((ip,key),r) in records{
        if !r.ptr{continue}let (Some(port),Some(host))=(r.port,&r.host)else{continue};
        let native=key.ends_with(&format!(".{NATIVE}"));
        if !native&&!(r.txt.contains("version")&&r.txt.contains("mac")&&r.txt.contains("config_hash"))&&
           !records.iter().any(|((other,k),x)|other==ip&&k.ends_with(&format!(".{NATIVE}"))&&x.ptr&&x.host.as_ref()==Some(host)){continue}
        let e=nodes.entry((*ip,host.clone())).or_default();e.2.extend(r.macs.iter().cloned());if native{e.0=Some(port)}else{e.1=Some(port)}
    }
    nodes.into_iter().take(128).map(|((ip,host),(api,web,macs))|json!({"mac":if macs.len()==1{macs.first()}else{None},"name":host,"address":ip.to_string(),"api_port":api,"web_port":web,"verified":false})).collect()
}
pub(in crate::http) fn mobile_discover(c:&Connection)->ApiResult{
    let data=discover(&nets()?).map_err(|_|ApiError(StatusCode::BAD_GATEWAY,"mDNS-поиск ESPHome недоступен"))?;
    let data=super::registry::annotate_local(c,data,true).map_err(internal)?;
    Ok(Json(json!({"devices":data,"verified":false})))
}
fn discover(nets:&[Network])->Result<Vec<Value>>{
    let s=UdpSocket::bind("0.0.0.0:0")?;s.set_multicast_ttl_v4(1)?;
    for service in [NATIVE,WEB]{s.send_to(&query(service),("224.0.0.251",5353))?;}
    let end=Instant::now()+Duration::from_secs(4);let mut buf=[0u8;8193];let mut found=BTreeMap::<(Ipv4Addr,String),Record>::new();
    for _ in 0..256{
        let left=end.saturating_duration_since(Instant::now());if left.is_zero(){break}s.set_read_timeout(Some(left))?;
        let (n,src)=match s.recv_from(&mut buf){Ok(x)=>x,Err(e) if matches!(e.kind(),std::io::ErrorKind::TimedOut|std::io::ErrorKind::WouldBlock)=>break,Err(e)=>return Err(e.into())};
        let SocketAddr::V4(src)=src else{continue};let ip=*src.ip();if src.port()!=5353||!allowed(ip,nets){continue}
        if let Some(rows)=records(&buf[..n]){
            for (k,v) in rows{if found.len()>=256{break}let e=found.entry((ip,k)).or_default();e.ptr|=v.ptr;e.txt.extend(v.txt);e.macs.extend(v.macs);if v.port.is_some(){e.port=v.port;e.host=v.host}}
        }
    }Ok(results(&found))
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Entity{address:String,port:u16,domain:String,entity:String}
fn entity_url(b:&Entity,nets:&[Network])->Option<reqwest::Url>{
    let ip:Ipv4Addr=b.address.parse().ok()?;
    if !allowed(ip,nets)||b.port==0||!matches!(b.domain.as_str(),"sensor"|"binary_sensor"|"text_sensor"|"switch"|"light"|"number"|"select"|"fan"|"climate"){return None}
    let e=b.entity.trim();
    if e.is_empty()||e.len()>128||e=="."||e==".."||e.chars().any(|c|c.is_control()||matches!(c,'/'|'\\'|'%'|'?'|'#')){return None}
    let mut url=reqwest::Url::parse(&format!("http://{ip}:{}/",b.port)).ok()?;
    url.path_segments_mut().ok()?.pop_if_empty().push(&b.domain).push(e);
    Some(url)
}
fn read_entity(url:reqwest::Url,domain:&str)->Result<Value>{
    let _=rustls::crypto::ring::default_provider().install_default();
    let client=reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never()).connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(4)).build()?;
    let res=client.get(url).header("Accept","application/json").send()?;
    if !res.status().is_success(){anyhow::bail!("ESPHome unavailable")}
    let mut body=Vec::new();res.take(16385).read_to_end(&mut body)?;
    if body.len()>16384{anyhow::bail!("response too large")}
    let v:Value=serde_json::from_slice(&body)?;
    let id=v["id"].as_str().filter(|s|s.len()<=256&&s.starts_with(&format!("{domain}/"))&&!s.chars().any(char::is_control)).ok_or_else(||anyhow::anyhow!("not an ESPHome response"))?;
    let state=v["state"].as_str().filter(|s|s.len()<=512&&!s.chars().any(char::is_control)).ok_or_else(||anyhow::anyhow!("invalid state"))?;
    let value=match &v["value"]{x@Value::Bool(_)|x@Value::Number(_)=>x.clone(),Value::String(s) if s.len()<=512&&!s.chars().any(char::is_control)=>json!(s),_=>Value::Null};
    Ok(json!({"id":id,"state":state,"value":value,"read_only":true,"checked_at":jiff::Timestamp::now().to_string()}))
}
async fn scan(State(app):State<Shared>,h:HeaderMap,Json(_):Json<Empty>)->ApiResult{
    work(app,move|app,db|{
        let u=admin(&app,db.connection(),&h)?;
        let data=discover(&nets()?).map_err(|_|ApiError(StatusCode::BAD_GATEWAY,"mDNS-поиск ESPHome недоступен"))?;
        if principal(&app,db.connection(),&h)?.as_ref()!=Some(&u){return Err(denied())}
        Ok(Json(json!(super::registry::annotate_local(db.connection(),data,true).map_err(internal)?)))
    }).await
}
async fn read(State(app):State<Shared>,h:HeaderMap,Json(b):Json<Entity>)->ApiResult{
    work(app,move|app,db|{
        let u=admin(&app,db.connection(),&h)?;
        let url=entity_url(&b,&nets()?).ok_or_else(invalid)?;
        let v=read_entity(url,&b.domain).map_err(|_|ApiError(StatusCode::BAD_GATEWAY,"ESPHome не ответил: проверьте web_server, порт, имя компонента и авторизацию"))?;
        if principal(&app,db.connection(),&h)?.as_ref()!=Some(&u){return Err(denied())}
        Ok(Json(v))
    }).await
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
pub(in crate::http) struct NativeAdd{address:String,port:u16,key:String}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct NativeRemove{id:String}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct NativeHistory{id:String,key:String,hours:i64}
async fn native_add(State(app):State<Shared>,h:HeaderMap,Json(b):Json<NativeAdd>)->ApiResult{
    work(app,move|app,db|{
        let u=admin(app,db.connection(),&h)?;
        register_native(app,b,|c|Ok(principal(app,c,&h)?.as_ref()==Some(&u)))
    }).await
}
pub(in crate::http) fn register_native(app:&App,mut b:NativeAdd,authorized:impl FnOnce(&Connection)->std::result::Result<bool,ApiError>)->ApiResult{
        if !app.production||!app.admin_write||!app.writes_allowed(){return Err(denied())}
        let address:Ipv4Addr=b.address.parse().map_err(|_|invalid())?;
        if !allowed(address,&nets()?)||b.port==0{return Err(invalid())}
        let raw=zeroize::Zeroizing::new(std::mem::take(&mut b.key));
        let k=crate::esphome_native::key(&raw).map_err(|_|ApiError(StatusCode::BAD_REQUEST,"Нужен ключ шифрования ESPHome: 32 байта в Base64"))?;
        let v=crate::esphome_native::snapshot(address,b.port,&k).map_err(|_|ApiError(StatusCode::BAD_GATEWAY,"Не удалось подтвердить ESPHome Native API: проверьте адрес, порт и ключ"))?;
        let vault=crate::vault::Vault::open(&app.db.parent().ok_or_else(invalid)?.join("master.key")).map_err(internal)?;
        let token=vault.encrypt_esphome(&k).map_err(internal)?;
        let _guard=app.write_guard()?;
        let mut cache=crate::cache::Cache::open(&app.db).map_err(internal)?;
        let tx=cache.writer().transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(internal)?;
        if !authorized(&tx)?{return Err(denied())}
        crate::esphome_store::register(&tx,address,b.port,&token,&v,jiff::Timestamp::now().as_second()).map_err(|_|ApiError(StatusCode::CONFLICT,"Узел уже зарегистрирован, достигнут лимит или реестр недоступен"))?;
        tx.commit().map_err(internal)?;
        Ok(Json(json!({"id":v.mac,"name":v.name,"components":v.entities.len(),"read_only":true})))
}
async fn native_list(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    work(app,move|app,db|{
        let user=admin(app,db.connection(),&h)?;
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let mut v=crate::esphome_store::listing(&tx,jiff::Timestamp::now().as_second()).map_err(internal)?;
        for n in &mut v{
            let id=n["id"].as_str().unwrap_or_default().to_owned();
            let fresh=n["online"]==true&&app.live_since.is_some_and(|since|n["checked"].as_i64().is_some_and(|t|t>=since));
            if !fresh{n["online"]=json!(false);}
            if let Some(entities)=n["entities"].as_array_mut(){
                for e in entities{
                    if !fresh||app.live_since.is_none_or(|since|e["ts"].as_i64().is_none_or(|t|t<since)){e["value"]=Value::Null;}
                    let permit=user.owner&&app.admin_write&&app.writes_allowed()&&fresh&&e["kind"]=="switch"&&e["value"].is_boolean()&&e["key"].as_str().is_some_and(|k|crate::esphome_store::switch_allowed(&id,k));
                    e["switch_allowed"]=json!(permit);
                }
            }
        }
        tx.commit().map_err(internal)?;
        Ok(Json(json!({"nodes":v,"max_nodes":crate::esphome_store::MAX_NODES})))
    }).await
}
async fn native_history(State(app):State<Shared>,h:HeaderMap,axum::extract::Query(b):axum::extract::Query<NativeHistory>)->ApiResult{
    work(app,move|app,db|{
        admin(app,db.connection(),&h)?;
        let v=crate::esphome_store::history(db.connection(),&b.id,&b.key,b.hours,jiff::Timestamp::now().as_second()).map_err(|_|invalid())?;
        Ok(Json(v))
    }).await
}
async fn native_remove(State(app):State<Shared>,h:HeaderMap,Json(b):Json<NativeRemove>)->ApiResult{
    super::settings::mutate(app,h,true,move|app,c,_|{
        if !app.production{return Err(denied())}
        if !crate::esphome_store::remove(c,&b.id).map_err(|_|ApiError(StatusCode::CONFLICT,"Сначала удалите привязки к карте и правилам"))?{return Err(ApiError(StatusCode::NOT_FOUND,"ESPHome не найден"))}
        Ok(Json(json!({"ok":true})))
    }).await
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct NativeSwitch{id:String,key:String,expected:bool,value:bool}
async fn native_switch(State(app):State<Shared>,h:HeaderMap,Json(b):Json<NativeSwitch>)->ApiResult{
    work(app,move|app,db|{
        let u=admin(app,db.connection(),&h)?;
        if !u.owner||!app.admin_write||!crate::esphome_store::switch_allowed(&b.id,&b.key)||b.expected==b.value{return Err(denied())}
        let since=app.live_since.ok_or_else(denied)?;
        let _guard=app.write_guard()?;
        let _io=crate::esphome_store::IO.try_lock().map_err(|_|ApiError(StatusCode::CONFLICT,"ESPHome опрашивается; повторите вручную"))?;
        let (address,port,token)=crate::esphome_store::switch_target(db.connection(),&b.id,&b.key,b.expected,jiff::Timestamp::now().as_second(),since).map_err(|_|ApiError(StatusCode::CONFLICT,"Состояние или разрешение изменилось"))?;
        let ip:Ipv4Addr=address.parse().map_err(|_|invalid())?;
        if !allowed(ip,&nets()?)||principal(app,db.connection(),&h)?.as_ref()!=Some(&u){return Err(denied())}
        let vault=crate::vault::Vault::open(&app.db.parent().ok_or_else(invalid)?.join("master.key")).map_err(internal)?;
        let key=vault.esphome_key(&token).map_err(internal)?;
        // Record intent and invalidate cached state before the network attempt.
        // This leaves no falsely confirmed state if transport or database fails.
        let mut cache=crate::cache::Cache::open(&app.db).map_err(internal)?;
        let tx=cache.writer().transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(internal)?;
        tx.execute("UPDATE esphome_nodes SET online=0 WHERE id=?1",[&b.id]).map_err(internal)?;
        tx.execute("INSERT INTO events(message) VALUES(?1)",[format!("ESPHome: ручная команда {} / {}",b.id,b.key)]).map_err(internal)?;
        tx.commit().map_err(internal)?;
        let r=crate::esphome_native::switch_once(ip,port,&key,crate::esphome_native::SwitchIntent{mac:&b.id,entity:&b.key,expected:b.expected,value:b.value});
        let status=match r{Ok(true)=>"confirmed",Ok(false)=>"unconfirmed",Err(_)=>"rejected"};
        // No automatic retry and no automation/actuator API exposure.
        let _=cache.writer().execute("INSERT INTO events(message) VALUES(?1)",[format!("ESPHome: {} / {} — {status}",b.id,b.key)]);
        Ok(Json(json!({"status":status,"automatic_retry":false})))
    }).await
}
pub(super) fn routes()->Router<Shared>{Router::new().route("/api/esphome/discover",post(scan)).route("/api/esphome/read",post(read)).route("/api/esphome/nodes",get(native_list).post(native_add)).route("/api/esphome/history",get(native_history)).route("/api/esphome/remove",post(native_remove)).route("/api/esphome/switch",post(native_switch))}
#[cfg(test)]mod tests{
    use super::*;
    fn labels(s:&str)->Vec<u8>{let mut b=vec![];for l in s.split('.') {b.push(l.len() as u8);b.extend(l.as_bytes())}b.push(0);b}
    fn rr(b:&mut Vec<u8>,owner:&str,kind:u16,data:&[u8]){b.extend(labels(owner));b.extend(kind.to_be_bytes());b.extend([0,1,0,0,0,120]);b.extend((data.len() as u16).to_be_bytes());b.extend(data)}
    #[test]fn mdns_parser_and_service_identity(){
        let mut b=vec![0,0,0x84,0,0,0,0,2,0,0,0,0];
        let k="test._esphomelib._tcp.local";rr(&mut b,NATIVE,12,&labels(k));
        let mut srv=vec![0,0,0,0,0x17,0xa5];srv.extend(labels("test.local"));rr(&mut b,k,33,&srv);
        b[7]=3;rr(&mut b,k,16,b"\x15mac=AA:bb:cc:dd:ee:ff");
        let rows=records(&b).unwrap();let ip="192.168.1.5".parse().unwrap();
        let all=rows.into_iter().map(|(k,v)|((ip,k),v)).collect();
        let v=results(&all);assert_eq!(v.len(),1);assert_eq!(v[0]["api_port"],6053);assert_eq!(v[0]["address"],"192.168.1.5");
        assert_eq!(v[0]["mac"],"aabbccddeeff");
        assert!(canonical_mac("01-00-00-00-00-01").is_none());
        assert!(canonical_mac("00:00:00:00:00:00").is_none());
        assert!(records(&b[..b.len()-1]).is_none());
        let mut p=0;assert!(name(&[0xc0,0],&mut p).is_none());
    }
    #[test]fn strict_read_url(){
        let nets=[Network::parse("192.168.1.0/24").unwrap()];
        let mut e=Entity{address:"192.168.1.5".into(),port:80,domain:"sensor".into(),entity:"Outside Temperature".into()};
        assert_eq!(entity_url(&e,&nets).unwrap().as_str(),"http://192.168.1.5/sensor/Outside%20Temperature");
        e.entity="../admin".into();assert!(entity_url(&e,&nets).is_none());e.entity="temp".into();
        e.address="127.0.0.1".into();assert!(entity_url(&e,&nets).is_none());
        e.address="192.168.2.5".into();assert!(entity_url(&e,&nets).is_none());
    }
}
