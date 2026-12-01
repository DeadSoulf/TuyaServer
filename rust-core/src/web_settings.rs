//! Shared UI settings and household account management, only in the isolated web pilot.
use super::*;
use rusqlite::{params,TransactionBehavior};
use std::collections::{BTreeMap,BTreeSet};
use crate::auth::PublicAccount;
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Order{order:Vec<String>,revision:i64}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Card{source:String,hidden:Option<Vec<String>>,revision:i64}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct User{username:String,role:String,#[serde(default="yes")]enabled:bool,#[serde(default)]password:String,#[serde(default)]create:bool}
fn yes()->bool{true}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Grants{username:String,revision:i64,grants:BTreeMap<String,String>}
#[derive(Deserialize)]
struct Who{username:String}
#[derive(Deserialize)]
struct ZoneQuery{options:Option<String>}
pub(super) fn bad()->ApiError{ApiError(StatusCode::BAD_REQUEST,"Некорректные настройки")}
pub(super) fn conflict()->ApiError{ApiError(StatusCode::CONFLICT,"Настройки изменились. Обновите страницу.")}
fn account(app:&App,c:&Connection,h:&HeaderMap)->std::result::Result<PublicAccount,ApiError>{principal(app,c,h)?.ok_or_else(unauth)}
fn is_admin(u:&PublicAccount)->std::result::Result<(),ApiError>{if u.role!="admin"{Err(denied())}else{Ok(())}}
pub(super) async fn mutate(app:Shared,h:HeaderMap,admin_only:bool,f:impl FnOnce(&App,&Connection,&PublicAccount)->ApiResult+Send+'static)->ApiResult{
    work(app,move|app,db|{
        let user=account(app,db.connection(),&h)?;
        if admin_only{is_admin(&user)?}
        if !app.admin_write||!app.writes_allowed(){return Err(denied())}
        let _serial=app.write_guard()?;
        let mut cache=crate::cache::Cache::open(&app.db).map_err(internal)?;
        let tx=cache.writer().transaction_with_behavior(TransactionBehavior::Immediate).map_err(internal)?;
        let u=account(app,&tx,&h)?;
        if admin_only{is_admin(&u)?}
        let result=f(app,&tx,&u)?;
        tx.commit().map_err(internal)?;Ok(result)
    }).await
}
fn known(app:&App,c:&Connection,u:&PublicAccount,s:&str)->std::result::Result<bool,ApiError>{
    if s.starts_with("yandex:"){
        Ok(mobile::cloud(app,c,&u.username).and_then(|v|v["devices"].as_array().cloned()).is_some_and(|a|a.iter().any(|v|v["id"]==s)))
    }else{mobile::known_local(c,s).map_err(internal)}
}
fn valid_field(s:&str)->bool{
    if s.is_empty()||s.len()>160{return false}
    let digits=|v:&str|!v.is_empty()&&v.bytes().all(|b|b.is_ascii_digit());
    if matches!(s,"relay"|"raw"|"count"){return true}
    if let Some(v)=s.strip_prefix("detail:"){return digits(v)}
    if let Some(v)=s.strip_prefix("dp:"){return match v.split_once('.') {
        Some((a,b))=>digits(a)&&!b.is_empty()&&b.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'),
        None=>digits(v)
    }}
    s.strip_prefix("cloud:").is_some_and(|v|!v.is_empty()&&v.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'.'|b':'|b'-')))
}
async fn order_save(State(app):State<Shared>,h:HeaderMap,Json(b):Json<Order>)->ApiResult{
    mutate(app,h,true,move|app,c,u|{
        if b.revision<0||b.order.len()>2000||b.order.iter().collect::<BTreeSet<_>>().len()!=b.order.len(){return Err(bad())}
        let (raw,rev):(String,i64)=c.query_row("SELECT keys_json,revision FROM device_order WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(internal)?.unwrap_or(("[]".into(),0));
        if b.revision!=rev{return Err(conflict())}
        for s in &b.order{if !mobile::source_valid(s)||!known(app,c,u,s)?{return Err(bad())}}
        let old:Vec<String>=serde_json::from_str(&raw).map_err(internal)?;
        let new=if old!=b.order{
            let new=rev.checked_add(1).ok_or_else(bad)?;
            c.execute("INSERT INTO device_order(id,keys_json,revision) VALUES(1,?1,?2) ON CONFLICT(id) DO UPDATE SET keys_json=excluded.keys_json,revision=excluded.revision",params![serde_json::to_string(&b.order).map_err(internal)?,new]).map_err(internal)?;new
        }else{rev};
        Ok(Json(json!({"order":b.order,"revision":new})))
    }).await
}
async fn card_save(State(app):State<Shared>,h:HeaderMap,Json(mut b):Json<Card>)->ApiResult{
    mutate(app,h,true,move|app,c,u|{
        if b.revision<0||!mobile::source_valid(&b.source)||!known(app,c,u,&b.source)?{return Err(bad())}
        if let Some(v)=&mut b.hidden{
            if v.len()>500||v.iter().collect::<BTreeSet<_>>().len()!=v.len()||v.iter().any(|s|!valid_field(s)){return Err(bad())}v.sort();
        }
        let (raw,rev):(Option<String>,i64)=c.query_row("SELECT hidden_json,revision FROM card_preferences WHERE source=?1",[&b.source],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(internal)?.unwrap_or((None,0));
        if b.revision!=rev{return Err(conflict())}
        let old:Option<Vec<String>>=raw.map(|s|serde_json::from_str(&s)).transpose().map_err(internal)?;
        let new=if old!=b.hidden{
            let new=rev.checked_add(1).ok_or_else(bad)?;
            let raw=b.hidden.as_ref().map(serde_json::to_string).transpose().map_err(internal)?;
            c.execute("INSERT INTO card_preferences(source,hidden_json,revision) VALUES(?1,?2,?3) ON CONFLICT(source) DO UPDATE SET hidden_json=excluded.hidden_json,revision=excluded.revision",params![b.source,raw,new]).map_err(internal)?;new
        }else{rev};
        Ok(Json(json!({"source":b.source,"hidden":b.hidden,"revision":new})))
    }).await
}
async fn favorite(State(app):State<Shared>,h:HeaderMap,Json(b):Json<mobile::Favorite>)->ApiResult{
    mutate(app,h,false,move|app,c,u|mobile::favorite_in(app,c,u,b)).await
}
fn username(s:&str)->bool{(3..=40).contains(&s.len())&&s.as_bytes()[0].is_ascii_alphanumeric()&&s.bytes().all(|b|b.is_ascii_lowercase()||b.is_ascii_digit()||matches!(b,b'_'|b'.'|b'-'))}
async fn user_save(State(app):State<Shared>,h:HeaderMap,Json(mut b):Json<User>)->ApiResult{
    // Scrypt runs within bounded blocking worker before acquiring SQLite writer.
    work(app,move|app,db|{
        let u=account(app,db.connection(),&h)?;is_admin(&u)?;
        if !app.admin_write||!app.writes_allowed(){return Err(denied())}
        b.username=b.username.trim().to_ascii_lowercase();
        if !username(&b.username)||b.username=="admin"||b.username==u.username||!matches!(b.role.as_str(),"admin"|"operator"|"viewer")||
            (b.create||!b.password.is_empty())&&!(15..=256).contains(&b.password.chars().count()){return Err(bad())}
        let password=zeroize::Zeroizing::new(std::mem::take(&mut b.password));
        let hash=if password.is_empty(){None}else{Some(crate::auth::hash_password(&password).map_err(internal)?)};
        let _serial=app.write_guard()?;
        let mut cache=crate::cache::Cache::open(&app.db).map_err(internal)?;
        let tx=cache.writer().transaction_with_behavior(TransactionBehavior::Immediate).map_err(internal)?;
        let actor=account(app,&tx,&h)?;is_admin(&actor)?;if actor.username==b.username{return Err(denied())}
        let old:Option<String>=tx.query_row("SELECT role FROM users WHERE username=?1",[&b.username],|r|r.get(0)).optional().map_err(internal)?;
        if b.create{
            if old.is_some(){return Err(conflict())}
            if tx.query_row("SELECT count(*) FROM users",[],|r|r.get::<_,i64>(0)).map_err(internal)?>=100{return Err(bad())}
            tx.execute("INSERT INTO users(username,role,enabled,password,revision) VALUES(?1,?2,?3,?4,1)",params![b.username,b.role,b.enabled,hash]).map_err(internal)?;
        }else{
            let old=old.ok_or_else(bad)?;
            tx.execute("UPDATE users SET role=?2,enabled=?3,password=COALESCE(?4,password),revision=revision+1 WHERE username=?1",params![b.username,b.role,b.enabled,hash]).map_err(internal)?;
            if old!=b.role{
                if old=="admin"||b.role=="admin"{tx.execute("DELETE FROM family_access WHERE username=?1",[&b.username]).map_err(internal)?;}
                else if b.role=="viewer"{tx.execute("UPDATE family_access SET level='view' WHERE username=?1",[&b.username]).map_err(internal)?;}
            }
        }
        tx.commit().map_err(internal)?;
        app.sessions.revoke_user(&b.username).map_err(internal)?;
        Ok(Json(json!({"ok":true})))
    }).await
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct PasswordChange{current_password:String,new_password:String}
fn own_hash(c:&Connection,user:&str)->rusqlite::Result<String>{
    if user=="admin"{c.query_row("SELECT password FROM admin WHERE id=1",[],|r|r.get(0))}
    else{c.query_row("SELECT password FROM users WHERE username=?1 AND enabled=1",[user],|r|r.get(0))}
}
async fn password_change(State(app):State<Shared>,h:HeaderMap,Json(mut b):Json<PasswordChange>)->std::result::Result<Response,ApiError>{
    let _=work(app,move|app,db|{
        let u=account(app,db.connection(),&h)?;
        if !app.admin_write||!app.writes_allowed(){return Err(denied())}
        let current=zeroize::Zeroizing::new(std::mem::take(&mut b.current_password));
        let new=zeroize::Zeroizing::new(std::mem::take(&mut b.new_password));
        if !(1..=256).contains(&current.chars().count())||!(15..=256).contains(&new.chars().count())||new.chars().any(char::is_control)||*current==*new{
            return Err(ApiError(StatusCode::BAD_REQUEST,"Новый пароль должен отличаться от текущего и содержать от 15 до 256 символов"))
        }
        if !app.sessions.permit_login().map_err(internal)?{return Err(ApiError(StatusCode::TOO_MANY_REQUESTS,"Слишком много попыток. Подождите минуту."))}
        let old=zeroize::Zeroizing::new(own_hash(db.connection(),&u.username).map_err(internal)?);
        if !crate::auth::verify_password(&current,&old){
            return Err(ApiError(StatusCode::BAD_REQUEST,"Текущий пароль неверен"))
        }
        let hash=zeroize::Zeroizing::new(crate::auth::hash_password(&new).map_err(internal)?);
        // Revalidate the authenticated account and original hash after scrypt,
        // under the same write guard used for account and control mutations.
        let _serial=app.write_guard()?;
        let mut cache=crate::cache::Cache::open(&app.db).map_err(internal)?;
        let tx=cache.writer().transaction_with_behavior(TransactionBehavior::Immediate).map_err(internal)?;
        let actor=account(app,&tx,&h)?;
        if actor!=u{return Err(conflict())}
        let changed=if u.username=="admin"{
            tx.execute("UPDATE admin SET password=?1 WHERE id=1 AND password=?2",params![&*hash,&*old])
        }else{
            tx.execute("UPDATE users SET password=?1,revision=revision+1 WHERE username=?2 AND password=?3 AND enabled=1 AND revision<9223372036854775807",params![&*hash,&u.username,&*old])
        }.map_err(internal)?;
        if changed!=1{return Err(conflict())}
        tx.commit().map_err(internal)?;
        // All old sessions also fail fingerprint validation after commit.
        app.sessions.revoke_user(&u.username).map_err(internal)?;
        Ok(Json(json!({"ok":true})))
    }).await?;
    let mut response=Json(json!({"ok":true,"reauthenticate":true})).into_response();
    response.headers_mut().insert(header::SET_COOKIE,HeaderValue::from_static("tuya_session=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Strict"));
    Ok(response)
}

fn grants(c:&Connection,user:&str)->Result<BTreeMap<String,String>>{
    let mut q=c.prepare("SELECT source,level FROM family_access WHERE username=?1")?;
    let r=q.query_map([user],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?;
    Ok(r.collect::<rusqlite::Result<_>>()?)
}
fn member(c:&Connection,name:&str)->std::result::Result<(String,i64),ApiError>{
    if !username(name)||name=="admin"{return Err(bad())}
    let r:Option<(String,i64)>=c.query_row("SELECT role,revision FROM users WHERE username=?1",[name],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(internal)?;
    r.filter(|(role,_)|matches!(role.as_str(),"operator"|"viewer")).ok_or_else(bad)
}
async fn family_get(State(app):State<Shared>,h:HeaderMap,Query(q):Query<Who>)->ApiResult{
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=account(app,&tx,&h)?;is_admin(&u)?;
        let (role,revision)=member(&tx,&q.username)?;
        let p=Policy::load(&tx,&u.username).map_err(internal)?;
        let wifi=inventory::wifi(&tx,&p)?;let zig=inventory::zigbee(&tx,&p)?;
        let mut devices=vec![];
        for rows in [wifi.as_array().unwrap(),zig["nodes"].as_array().unwrap()]{
            for d in rows{
                if d["source_key"].as_str().is_some_and(mobile::source_valid){
                    devices.push(json!({"source":d["source_key"],"name":d["display_name"],"location":d["display_location"],"switch_available":false}))
                }
            }
        }
        if let Some(v)=mobile::cloud(app,&tx,&u.username){
            for d in v["devices"].as_array().into_iter().flatten(){devices.push(json!({"source":d["id"],"name":d["name"],"location":d["location"],"switch_available":false}))}
        }
        let v=json!({"username":q.username,"role":role,"revision":revision,"grants":grants(&tx,&q.username).map_err(internal)?,"devices":devices});
        tx.commit().map_err(internal)?;Ok(Json(v))
    }).await
}
async fn family_save(State(app):State<Shared>,h:HeaderMap,Json(b):Json<Grants>)->ApiResult{
    mutate(app,h,true,move|app,c,u|{
        let (role,rev)=member(c,&b.username)?;
        if b.username==u.username||b.grants.len()>2000||b.revision<0{return Err(bad())}
        if b.revision!=rev{return Err(conflict())}
        let old=grants(c,&b.username).map_err(internal)?;
        for(s,v)in &b.grants{
            if !mobile::source_valid(s)||!matches!(v.as_str(),"view"|"control"){return Err(bad())}
            // Do not add control grants while physical control is not enabled.
            if v=="control"&&(role!="operator"||old.get(s)!=Some(v)){return Err(denied())}
            if old.get(s)!=Some(v)&&!known(app,c,u,s)?{return Err(bad())}
        }
        c.execute("DELETE FROM family_access WHERE username=?1",[&b.username]).map_err(internal)?;
        for(s,v)in b.grants{c.execute("INSERT INTO family_access(username,source,level) VALUES(?1,?2,?3)",params![b.username,s,v]).map_err(internal)?;}
        c.execute("UPDATE users SET revision=revision+1 WHERE username=?1",[&b.username]).map_err(internal)?;
        Ok(Json(json!({"ok":true})))
    }).await
}
async fn zones(State(app):State<Shared>,h:HeaderMap,Query(q):Query<ZoneQuery>)->ApiResult{
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=account(app,&tx,&h)?;
        let mut v=json!({"timezone":crate::automation::timezone(&tx).map_err(internal)?});
        if u.role=="admin"&&q.options.as_deref()==Some("1"){
            let mut options:Vec<String>=jiff::tz::db().available().map(|s|s.to_string()).filter(|s|s=="UTC"||s.contains('/')&&!s.starts_with("posix/")&&!s.starts_with("right/")).collect();
            options.push("UTC".into());options.sort();options.dedup();v["options"]=json!(options);
        }
        tx.commit().map_err(internal)?;Ok(Json(v))
    }).await
}
async fn revoke_mobile(State(app):State<Shared>,h:HeaderMap,Json(_):Json<Empty>)->ApiResult{
    work(app,move|app,db|{
        is_admin(&account(app,db.connection(),&h)?)?;
        Ok(Json(json!({"revoked":app.sessions.revoke_mobile().map_err(internal)?})))
    }).await
}

/* Personal display preferences. Additive table, created only inside an authorized
 * settings transaction; older schema-22 databases and read-only previews still work.
 * Neither this table nor a group grants permission to control equipment. */
#[derive(Clone,Debug,serde::Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
struct PersonalGroup{id:String,name:String,keys:Vec<String>}
#[derive(Clone,Debug,serde::Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
struct PersonalTariff{value:Option<f64>,currency:String}
#[derive(Clone,Debug,serde::Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
struct PersonalPrefs{groups:Vec<PersonalGroup>,tariff:PersonalTariff,limits:BTreeMap<String,f64>,widgets:Vec<String>}
impl Default for PersonalPrefs{
    fn default()->Self{Self{groups:vec![],tariff:PersonalTariff{value:None,currency:"RUB".into()},limits:BTreeMap::new(),widgets:vec![]}}
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct PersonalSave{revision:i64,prefs:PersonalPrefs}
fn prefs_shape(p:&PersonalPrefs)->bool{
    let mut ids=BTreeSet::new();let mut names=BTreeSet::new();let mut total=0usize;
    if p.groups.len()>40||p.limits.len()>200||p.widgets.len()>4||
       p.tariff.currency!="RUB"||
       p.tariff.value.is_some_and(|v|!v.is_finite()||!(0. ..=100000.).contains(&v)){return false}
    for g in &p.groups{
        total=total.saturating_add(g.keys.len());
        if g.id.is_empty()||g.id.len()>80||!g.id.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'))||
           g.name.is_empty()||g.name.trim()!=g.name||g.name.chars().count()>80||g.name.chars().any(char::is_control)||
           !ids.insert(&g.id)||!names.insert(&g.name)||g.keys.len()>1000||
           g.keys.iter().collect::<BTreeSet<_>>().len()!=g.keys.len()||
           g.keys.iter().any(|s|!mobile::source_valid(s)){return false}
    }
    total<=2000&&p.limits.iter().all(|(id,v)|mobile::source_valid(&format!("wifi:{id}"))&&v.is_finite()&&*v>0.&&*v<=10000000.)&&
       p.widgets.iter().collect::<BTreeSet<_>>().len()==p.widgets.len()&&
       p.widgets.iter().all(|v|matches!(v.as_str(),"obsOverviewMain"|"favoriteHome"|"overviewRoomsSection"|"obsOverviewExtra"))
}
fn prefs_table(c:&Connection)->Result<bool>{
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='obsidian_personal_preferences')",[],|r|r.get(0))?)
}
fn prefs_row(c:&Connection,user:&str)->Result<(PersonalPrefs,i64)>{
    if !prefs_table(c)?{return Ok((PersonalPrefs::default(),0))}
    let row:Option<(String,i64)>=c.query_row("SELECT prefs_json,revision FROM obsidian_personal_preferences WHERE username=?1",[user],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    match row{Some((raw,rev))=>{let mut p:PersonalPrefs=serde_json::from_str(&raw)?;if matches!(p.tariff.currency.as_str(),"UAH"|"EUR"|"USD"){p.tariff=PersonalTariff{value:None,currency:"RUB".into()};}if rev<=0||!prefs_shape(&p){anyhow::bail!("Invalid stored personal preferences")}Ok((p,rev))},None=>Ok((PersonalPrefs::default(),0))}
}
pub(in crate::http) fn saved_tariff(c:&Connection,user:&str)->Result<(Option<f64>,String)>{
    let (prefs,_)=prefs_row(c,user)?;Ok((prefs.tariff.value,prefs.tariff.currency))
}
fn prefs_visible(app:&App,c:&Connection,u:&PublicAccount)->std::result::Result<(BTreeSet<String>,BTreeSet<String>),ApiError>{
    let p=Policy::load(c,&u.username).map_err(internal)?;
    let wifi=inventory::wifi(c,&p)?;let zig=inventory::zigbee(c,&p)?;
    let mut sources=BTreeSet::new();let mut meters=BTreeSet::new();
    for d in wifi.as_array().into_iter().flatten(){
        if let Some(k)=d["source_key"].as_str(){if mobile::source_valid(k){sources.insert(k.to_owned());}}
        if matches!(d["profile"]["kind"].as_str(),Some("metering_breaker"|"smart_meter"|"three_phase_meter")){
            if let Some(id)=d["id"].as_str(){if sources.contains(&format!("wifi:{id}")){meters.insert(id.to_owned());}}
        }
    }
    for d in zig["nodes"].as_array().into_iter().flatten(){if let Some(k)=d["source_key"].as_str(){if mobile::source_valid(k){sources.insert(k.to_owned());}}}
    if let Some(cloud)=mobile::cloud(app,c,&u.username){
        for d in cloud["devices"].as_array().into_iter().flatten(){if let Some(k)=d["id"].as_str(){if mobile::source_valid(k)&&p.can_view(k){sources.insert(k.to_owned());}}}
    }
    Ok((sources,meters))
}
fn prefs_filter(p:&mut PersonalPrefs,sources:&BTreeSet<String>,meters:&BTreeSet<String>){
    for g in &mut p.groups{g.keys.retain(|k|sources.contains(k));}
    p.limits.retain(|k,_|meters.contains(k));
}
fn prefs_authorized(p:&PersonalPrefs,sources:&BTreeSet<String>,meters:&BTreeSet<String>)->bool{
    p.groups.iter().all(|g|g.keys.iter().all(|k|sources.contains(k)))&&p.limits.keys().all(|k|meters.contains(k))
}
fn prefs_store(c:&Connection,user:&str,revision:i64,p:&PersonalPrefs)->std::result::Result<i64,ApiError>{
    if revision<0||!prefs_shape(p){return Err(bad())}
    let (old,rev)=prefs_row(c,user).map_err(internal)?;
    if rev!=revision{return Err(conflict())}
    if rev>0&&old==*p{return Ok(rev)}
    let next=rev.checked_add(1).ok_or_else(bad)?;
    c.execute_batch("CREATE TABLE IF NOT EXISTS obsidian_personal_preferences(username TEXT PRIMARY KEY,prefs_json TEXT NOT NULL,revision INTEGER NOT NULL CHECK(revision>0))").map_err(internal)?;
    c.execute("INSERT INTO obsidian_personal_preferences(username,prefs_json,revision) VALUES(?1,?2,?3) ON CONFLICT(username) DO UPDATE SET prefs_json=excluded.prefs_json,revision=excluded.revision",params![user,serde_json::to_string(p).map_err(internal)?,next]).map_err(internal)?;
    Ok(next)
}
pub(in crate::http) fn personal_read(app:&App,c:&Connection,u:&PublicAccount)->ApiResult{
    let(mut prefs,revision)=prefs_row(c,&u.username).map_err(internal)?;
    let(sources,meters)=prefs_visible(app,c,u)?;
    prefs_filter(&mut prefs,&sources,&meters);
    Ok(Json(json!({"prefs":prefs,"revision":revision,"writable":app.admin_write&&app.writes_allowed()})))
}
pub(in crate::http) fn personal_write(app:&App,c:&Connection,u:&PublicAccount,b:PersonalSave)->ApiResult{
    if b.revision<0||!prefs_shape(&b.prefs){return Err(bad())}
    let(sources,meters)=prefs_visible(app,c,u)?;
    if !prefs_authorized(&b.prefs,&sources,&meters){return Err(denied())}
    let revision=prefs_store(c,&u.username,b.revision,&b.prefs)?;
    Ok(Json(json!({"prefs":b.prefs,"revision":revision,"writable":true})))
}
async fn personal_get(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=account(app,&tx,&h)?;
        let v=personal_read(app,&tx,&u)?;tx.commit().map_err(internal)?;Ok(v)
    }).await
}
async fn personal_save(State(app):State<Shared>,h:HeaderMap,Json(b):Json<PersonalSave>)->ApiResult{
    mutate(app,h,false,move|app,c,u|personal_write(app,c,u,b)).await
}


/* Shared administrator-only site plans. Geometry is metadata, not control authorization. */
#[derive(Clone,Debug,serde::Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
struct SiteObject{id:String,kind:String,name:String,x:f64,y:f64,w:f64,h:f64,angle:f64,fov:f64,range:f64,device:String,#[serde(default)]room:String}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct SiteSave{id:Option<i64>,revision:i64,name:String,objects:Vec<SiteObject>}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct SiteDelete{id:i64,revision:i64}
fn site_id(s:&str)->bool{!s.is_empty()&&s.len()<=80&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_')}
fn site_name(s:&str)->bool{!s.trim().is_empty()&&s.trim()==s&&s.chars().count()<=100&&!s.chars().any(char::is_control)}
fn site_shape(b:&SiteSave)->bool{
    let mut ids=BTreeSet::new();
    let rooms=b.objects.iter().filter(|o|o.kind=="room").map(|o|o.id.as_str()).collect::<BTreeSet<_>>();
    b.revision>=0&&b.id.is_none_or(|v|v>0)&&site_name(&b.name)&&b.objects.len()<=300&&b.objects.iter().all(|o|{
        site_id(&o.id)&&ids.insert(&o.id)&&site_name(&o.name)&&matches!(o.kind.as_str(),"building"|"room"|"device"|"camera")&&
        (-4000. ..=4000.).contains(&o.x)&&(-4000. ..=4000.).contains(&o.y)&&(20. ..=1000.).contains(&o.w)&&(20. ..=1000.).contains(&o.h)&&
        (0. ..=359.).contains(&o.angle)&&(10. ..=180.).contains(&o.fov)&&(20. ..=600.).contains(&o.range)&&
        (o.device.is_empty()||matches!(o.kind.as_str(),"device"|"camera")&&(mobile::source_valid(&o.device)||crate::esphome_store::source_valid(&o.device)))&&
        (o.room.is_empty()||matches!(o.kind.as_str(),"device"|"camera")&&rooms.contains(o.room.as_str()))
    })
}
fn site_exists(c:&Connection)->Result<bool>{
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='obsidian_site_plans')",[],|r|r.get(0))?)
}
fn site_row(c:&Connection,id:i64)->Result<Option<(String,String,i64)>>{
    if !site_exists(c)?{return Ok(None)}
    Ok(c.query_row("SELECT name,objects_json,revision FROM obsidian_site_plans WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?)
}
fn site_store(c:&Connection,b:&SiteSave)->std::result::Result<Value,ApiError>{
    if !site_shape(b){return Err(bad())}
    let raw=serde_json::to_string(&b.objects).map_err(internal)?;
    if raw.len()>240000{return Err(bad())}
    c.execute_batch("CREATE TABLE IF NOT EXISTS obsidian_site_plans(id INTEGER PRIMARY KEY AUTOINCREMENT,name TEXT NOT NULL UNIQUE,objects_json TEXT NOT NULL,revision INTEGER NOT NULL CHECK(revision>0))").map_err(internal)?;
    if let Some(id)=b.id{
        let Some((name,old,rev))=site_row(c,id).map_err(internal)? else{return Err(conflict())};
        if rev!=b.revision{return Err(conflict())}
        if name==b.name&&old==raw{return Ok(json!({"id":id,"revision":rev}))}
        let next=rev.checked_add(1).ok_or_else(bad)?;
        if c.query_row("SELECT EXISTS(SELECT 1 FROM obsidian_site_plans WHERE name=?1 AND id<>?2)",params![b.name,id],|r|r.get::<_,bool>(0)).map_err(internal)?{return Err(bad())}
        c.execute("UPDATE obsidian_site_plans SET name=?2,objects_json=?3,revision=?4 WHERE id=?1 AND revision=?5",params![id,b.name,raw,next,rev]).map_err(internal)?;
        Ok(json!({"id":id,"revision":next}))
    }else{
        if b.revision!=0||c.query_row("SELECT count(*) FROM obsidian_site_plans",[],|r|r.get::<_,i64>(0)).map_err(internal)?>=12||c.query_row("SELECT EXISTS(SELECT 1 FROM obsidian_site_plans WHERE name=?1)",[&b.name],|r|r.get::<_,bool>(0)).map_err(internal)?{return Err(bad())}
        c.execute("INSERT INTO obsidian_site_plans(name,objects_json,revision) VALUES(?1,?2,1)",params![b.name,raw]).map_err(internal)?;
        Ok(json!({"id":c.last_insert_rowid(),"revision":1}))
    }
}
pub(in crate::http) fn mobile_plans(c:&Connection,u:&PublicAccount)->ApiResult{
    is_admin(u)?;
    let mut plans=vec![];
    if site_exists(c).map_err(internal)?{
        let mut q=c.prepare("SELECT id,name,revision FROM obsidian_site_plans ORDER BY id").map_err(internal)?;
        plans=q.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"revision":r.get::<_,i64>(2)?}))).map_err(internal)?.collect::<rusqlite::Result<Vec<_>>>().map_err(internal)?;
    }
    Ok(Json(json!({"plans":plans,"writable":false})))
}
pub(in crate::http) fn mobile_plan(app:&App,c:&Connection,u:&PublicAccount,id:i64)->ApiResult{
    is_admin(u)?;
    let Some((name,raw,revision))=site_row(c,id).map_err(internal)? else{return Err(ApiError(StatusCode::NOT_FOUND,"План не найден"))};
    let mut objects:Vec<SiteObject>=serde_json::from_str(&raw).map_err(internal)?;
    let(mut sources,_)=prefs_visible(app,c,u)?;
    sources.extend(crate::esphome_store::sources(c).map_err(internal)?);
    for o in &mut objects{if !o.device.is_empty()&&!sources.contains(&o.device){o.device.clear()}}
    Ok(Json(json!({"id":id,"name":name,"revision":revision,"objects":objects})))
}
async fn site_list(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=account(app,&tx,&h)?;
        let Json(mut data)=mobile_plans(&tx,&u)?;
        data["writable"]=json!(app.admin_write&&app.writes_allowed());
        tx.commit().map_err(internal)?;Ok(Json(data))
    }).await
}
async fn site_get(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(id):axum::extract::Path<i64>)->ApiResult{
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=account(app,&tx,&h)?;
        let result=mobile_plan(app,&tx,&u,id)?;
        tx.commit().map_err(internal)?;Ok(result)
    }).await
}
pub(in crate::http) fn site_write(app:&App,c:&Connection,u:&PublicAccount,b:SiteSave)->ApiResult{
        is_admin(u)?;
        if !site_shape(&b){return Err(bad())}
        let(mut sources,_)=prefs_visible(app,c,u)?;
        sources.extend(crate::esphome_store::sources(c).map_err(internal)?);
        if b.objects.iter().any(|o|!o.device.is_empty()&&!sources.contains(&o.device)){return Err(denied())}
        Ok(Json(site_store(c,&b)?))
}
pub(in crate::http) fn site_delete(c:&Connection,b:SiteDelete)->ApiResult{
        if !site_exists(c).map_err(internal)?||c.execute("DELETE FROM obsidian_site_plans WHERE id=?1 AND revision=?2",params![b.id,b.revision]).map_err(internal)?!=1{return Err(conflict())}
        Ok(Json(json!({"ok":true})))
}
async fn site_save(State(app):State<Shared>,h:HeaderMap,Json(b):Json<SiteSave>)->ApiResult{
    mutate(app,h,true,move|app,c,u|site_write(app,c,u,b)).await
}
async fn site_remove(State(app):State<Shared>,h:HeaderMap,Json(b):Json<SiteDelete>)->ApiResult{
    mutate(app,h,true,move|_,c,_|site_delete(c,b)).await
}

pub(super) fn routes()->Router<Shared>{
    Router::new().route("/api/site-plans",get(site_list)).route("/api/site-plans/{id}",get(site_get)).route("/api/site-plans/save",post(site_save).layer(axum::extract::DefaultBodyLimit::max(256*1024))).route("/api/site-plans/remove",post(site_remove)).route("/api/personal-preferences",get(personal_get).post(personal_save)).route("/api/device-order",post(order_save)).route("/api/card-preferences",post(card_save)).route("/api/favorites",post(favorite))
        .route("/api/account/password",post(password_change)).route("/api/users",post(user_save)).route("/api/family-access",get(family_get).post(family_save))
        .route("/api/timezone",get(zones)).route("/api/mobile-sessions/revoke",post(revoke_mobile))
}
#[cfg(test)]mod tests{
    use super::*;

    #[test]fn site_plan_bounds_rooms_revisions_and_isolation(){
        let c=Connection::open_in_memory().unwrap();
        assert!(!site_exists(&c).unwrap());
        let mut b=SiteSave{id:None,revision:0,name:"Первый этаж".into(),objects:vec![]};
        let o=SiteObject{id:"r".into(),kind:"room".into(),name:"Кухня".into(),x:10.,y:20.,w:100.,h:100.,angle:0.,fov:90.,range:100.,device:String::new(),room:String::new()};
        let mut d=o.clone();d.id="d".into();d.kind="device".into();d.room="r".into();d.device="wifi:lamp".into();
        b.objects=vec![o.clone(),d.clone()];assert!(site_shape(&b));
        let saved=site_store(&c,&b).ok().unwrap();let id=saved["id"].as_i64().unwrap();assert_eq!(saved["revision"],1);
        b.id=Some(id);b.revision=1;b.name="Дом".into();assert_eq!(site_store(&c,&b).ok().unwrap()["revision"],2);
        assert!(site_store(&c,&b).is_err());b.revision=2;
        b.objects.remove(0);assert!(!site_shape(&b));b.objects[0].room.clear();assert!(site_shape(&b));
        b.objects[0].x=f64::NAN;assert!(!site_shape(&b));b.objects[0].x=0.;
        b.objects.push(d);assert!(!site_shape(&b));
        assert_eq!(site_row(&c,id).unwrap().unwrap().0,"Дом");
        assert!(site_row(&c,id+1).unwrap().is_none());
    }


    #[test]fn personal_preferences_isolated_revision_and_acl(){
        let c=Connection::open_in_memory().unwrap();
        let mut p=PersonalPrefs::default();
        assert_eq!(prefs_row(&c,"alice").unwrap().1,0);
        assert!(!prefs_table(&c).unwrap());
        p.groups.push(PersonalGroup{id:"g-1".into(),name:"Кухня".into(),keys:vec!["wifi:light".into(),"zigbee:hub/relay".into()]});
        p.tariff.value=Some(4.32);p.limits.insert("light".into(),100.);
        p.widgets.push("favoriteHome".into());
        assert!(prefs_shape(&p));
        let sources=BTreeSet::from(["wifi:light".into()]);let meters=BTreeSet::from(["light".into()]);
        assert!(!prefs_authorized(&p,&sources,&meters));
        let mut filtered=p.clone();prefs_filter(&mut filtered,&sources,&meters);
        assert_eq!(filtered.groups[0].keys,vec!["wifi:light"]);
        assert!(prefs_authorized(&filtered,&sources,&meters));
        assert_eq!(prefs_store(&c,"alice",0,&filtered).ok().unwrap(),1);
        assert_eq!(prefs_row(&c,"alice").unwrap(),(filtered.clone(),1));
        assert_eq!(prefs_row(&c,"bob").unwrap(),(PersonalPrefs::default(),0));
        assert!(prefs_store(&c,"alice",0,&filtered).is_err());
        assert_eq!(prefs_store(&c,"alice",1,&filtered).ok().unwrap(),1);
        filtered.tariff.value=Some(0.);
        assert_eq!(prefs_store(&c,"alice",1,&filtered).ok().unwrap(),2);
        filtered.groups[0].keys.push("wifi:light".into());assert!(!prefs_shape(&filtered));
        filtered.groups[0].keys.pop();filtered.limits.insert("light".into(),-1.);assert!(!prefs_shape(&filtered));
    }

    #[test]fn field_and_username_validation(){
        for s in ["dp:6.power","dp:16","cloud:temperature","relay","detail:1"]{assert!(valid_field(s))}
        for s in ["dp:","dp:1.","cloud:","detail:x","<script>","dp:1.a.b"]{assert!(!valid_field(s))}
        assert!(username("test.user-1"));assert!(!username("A_bad"));assert!(!username("a"));assert!(!username("a/b"));
    }
}
