//! Per-account preferences and visibility projection.
use super::*;
/* Personal display preferences. Additive table, created only inside an authorized
 * settings transaction; older schema-22 databases and read-only previews still work.
 * Neither this table nor a group grants permission to control equipment. */
#[derive(Clone,Debug,serde::Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
struct PersonalGroup{id:String,name:String,keys:Vec<String>}
use crate::tariff::Tariff as PersonalTariff;
#[derive(Clone,Debug,serde::Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
struct PersonalPrefs{groups:Vec<PersonalGroup>,tariff:PersonalTariff,limits:BTreeMap<String,f64>,widgets:Vec<String>}
impl Default for PersonalPrefs{
    fn default()->Self{Self{groups:vec![],tariff:PersonalTariff::default(),limits:BTreeMap::new(),widgets:vec![]}}
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct PersonalSave{revision:i64,prefs:PersonalPrefs}
fn prefs_shape(p:&PersonalPrefs)->bool{
    let mut ids=BTreeSet::new();let mut names=BTreeSet::new();let mut total=0usize;
    if p.groups.len()>40||p.limits.len()>200||p.widgets.len()>4||
       !p.tariff.valid(){return false}
    for g in &p.groups{
        total=total.saturating_add(g.keys.len());
        if g.id.is_empty()||g.id.len()>80||!g.id.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'))||
           g.name.is_empty()||g.name.trim()!=g.name||g.name.chars().count()>80||g.name.chars().any(char::is_control)||
           !ids.insert(&g.id)||!names.insert(&g.name)||g.keys.len()>1000||
           g.keys.iter().collect::<BTreeSet<_>>().len()!=g.keys.len()||
           g.keys.iter().any(|s|!mobile::source_valid(s)&&!crate::esphome_store::source_valid(s)){return false}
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
    match row{Some((raw,rev))=>{let mut p:PersonalPrefs=serde_json::from_str(&raw)?;if matches!(p.tariff.currency.as_str(),"UAH"|"EUR"|"USD"){p.tariff=PersonalTariff::default();}if rev<=0||!prefs_shape(&p){anyhow::bail!("Invalid stored personal preferences")}Ok((p,rev))},None=>Ok((PersonalPrefs::default(),0))}
}
pub(in crate::http) fn saved_tariff(c:&Connection,user:&str)->Result<PersonalTariff>{
    let (prefs,_)=prefs_row(c,user)?;Ok(prefs.tariff)
}
pub(super) fn prefs_visible(app:&App,c:&Connection,u:&PublicAccount)->std::result::Result<(BTreeSet<String>,BTreeSet<String>),ApiError>{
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
    if u.role=="admin"{sources.extend(crate::esphome_store::sources(c).map_err(internal)?);}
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
    if old.tariff.dual.is_some()&&p.tariff.mode.is_none(){return Err(conflict())} // old clients must not erase dual tariff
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
// A client only sees the filtered projection. Preserve previously stored,
// still-permitted but unavailable keys/limits when it saves another setting.
// Omitted visible keys and deleted groups are intentional edits; revoked
// entries are not restored. Never accept new hidden keys from a client.
fn prefs_save_visible(
    c:&Connection,u:&PublicAccount,b:PersonalSave,sources:&BTreeSet<String>,meters:&BTreeSet<String>
)->ApiResult{
    if b.revision<0||!prefs_shape(&b.prefs){return Err(bad())}
    if !prefs_authorized(&b.prefs,sources,meters){return Err(denied())}
    let(old,rev)=prefs_row(c,&u.username).map_err(internal)?;
    if rev!=b.revision{return Err(conflict())}
    let policy=Policy::load(c,&u.username).map_err(internal)?;
    let mut stored=b.prefs.clone();
    for group in &mut stored.groups{
        if let Some(prior)=old.groups.iter().find(|g|g.id==group.id){
            for (index,key) in prior.keys.iter().enumerate(){
                if !sources.contains(key)&&policy.can_view(key)&&
                    (!key.starts_with("esphome:")||u.role=="admin"){
                    group.keys.insert(index.min(group.keys.len()),key.clone());
                }
            }
        }
    }
    for (id,value) in old.limits{
        if !meters.contains(&id)&&policy.can_view(&format!("wifi:{id}")){
            stored.limits.insert(id,value);
        }
    }
    // The unfiltered value is persisted, but the response must use exactly
    // the visible submitted projection (same visibility as GET).
    let revision=prefs_store(c,&u.username,b.revision,&stored)?;
    Ok(Json(json!({"prefs":b.prefs,"revision":revision,"writable":true})))
}
pub(in crate::http) fn personal_write(app:&App,c:&Connection,u:&PublicAccount,b:PersonalSave)->ApiResult{
    if b.revision<0||!prefs_shape(&b.prefs){return Err(bad())}
    let(sources,meters)=prefs_visible(app,c,u)?;
    prefs_save_visible(c,u,b,&sources,&meters)
}
pub(super) async fn personal_get(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=account(app,&tx,&h)?;
        let v=personal_read(app,&tx,&u)?;tx.commit().map_err(internal)?;Ok(v)
    }).await
}
pub(super) async fn personal_save(State(app):State<Shared>,h:HeaderMap,Json(b):Json<PersonalSave>)->ApiResult{
    mutate_preferences(app,h,move|app,c,u|personal_write(app,c,u,b)).await
}



#[cfg(test)]mod tests{
    use super::*;
    #[test]fn old_client_cannot_silently_erase_dual_tariff(){
        let c=Connection::open_in_memory().unwrap();let mut p=PersonalPrefs::default();
        p.tariff=serde_json::from_value(json!({"value":null,"currency":"RUB","mode":"dual","dual":{"day_rate":4.,"night_rate":2.,"day_start":"07:00","night_start":"23:00"}})).unwrap();
        assert_eq!(prefs_store(&c,"alice",0,&p).ok(),Some(1));
        let legacy=PersonalPrefs::default();
        assert!(prefs_store(&c,"alice",1,&legacy).is_err());
        assert_eq!(prefs_row(&c,"alice").unwrap(),(p,1));
        let mut explicit=legacy;explicit.tariff.mode=Some("single".into());
        assert_eq!(prefs_store(&c,"alice",1,&explicit).ok(),Some(2));
    }
    #[test]
    fn projected_preference_save_preserves_unavailable_permitted_values_only(){
        let c=Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE users(username TEXT PRIMARY KEY,role TEXT,enabled INTEGER);
            CREATE TABLE family_access(username TEXT,source TEXT,level TEXT);
            CREATE TABLE yandex_visible(cloud_id TEXT);
            INSERT INTO users VALUES('alice','viewer',1);
            INSERT INTO yandex_visible VALUES('cloud');
            INSERT INTO family_access VALUES('alice','wifi:visible','view'),('alice','wifi:meter','view'),('alice','yandex:cloud','view');").unwrap();
        let u=PublicAccount{username:"alice".into(),role:"viewer".into(),enabled:true,owner:false};
        let mut saved=PersonalPrefs::default();
        saved.groups.push(PersonalGroup{id:"g1".into(),name:"Group".into(),keys:vec!["yandex:cloud".into(),"wifi:visible".into(),"wifi:revoked".into()]});
        saved.groups.push(PersonalGroup{id:"g2".into(),name:"Delete me".into(),keys:vec!["yandex:cloud".into()]});
        saved.limits.insert("meter".into(),100.);
        saved.limits.insert("revoked".into(),200.);
        assert_eq!(prefs_store(&c,"alice",0,&saved).ok(),Some(1));
        let sources=BTreeSet::from(["wifi:visible".into()]);
        let meters=BTreeSet::new();
        let mut visible=saved.clone();
        prefs_filter(&mut visible,&sources,&meters);
        assert_eq!(visible.groups[0].keys,vec!["wifi:visible"]);
        assert!(visible.limits.is_empty());
        // A hidden value may not be introduced (or forcibly re-submitted).
        let mut forged=visible.clone();
        forged.groups[0].keys.push("yandex:cloud".into());
        assert!(matches!(prefs_save_visible(&c,&u,PersonalSave{revision:1,prefs:forged},&sources,&meters),Err(ApiError(StatusCode::FORBIDDEN,_))));
        assert_eq!(prefs_row(&c,"alice").unwrap().1,1);
        // Unrelated tariff save + explicit removal of a visible key and
        // an entire group. Hidden still-authorized entries are preserved;
        // revoked entries and removed groups are not.
        visible.tariff.value=Some(5.);
        visible.groups[0].keys.clear();
        visible.groups.pop();
        let Json(reply)=prefs_save_visible(&c,&u,PersonalSave{revision:1,prefs:visible.clone()},&sources,&meters).ok().unwrap();
        assert_eq!(reply["prefs"],serde_json::to_value(&visible).unwrap());
        assert_eq!(reply["revision"],2);
        let (stored,rev)=prefs_row(&c,"alice").unwrap();
        assert_eq!(rev,2);
        assert_eq!(stored.groups.len(),1);
        assert_eq!(stored.groups[0].keys,vec!["yandex:cloud"]);
        assert_eq!(stored.limits,BTreeMap::from([("meter".into(),100.)]));
        // Reappearance restores the hidden data to the normal projection.
        let mut restored=stored.clone();
        prefs_filter(&mut restored,&BTreeSet::from(["yandex:cloud".into()]),&BTreeSet::from(["meter".into()]));
        assert_eq!(restored,stored);
        // Stale writes and hidden limit injections remain rejected.
        assert!(matches!(prefs_save_visible(&c,&u,PersonalSave{revision:1,prefs:visible.clone()},&sources,&meters),Err(ApiError(StatusCode::CONFLICT,_))));
        let mut forged=visible;
        forged.limits.insert("meter".into(),500.);
        assert!(matches!(prefs_save_visible(&c,&u,PersonalSave{revision:2,prefs:forged},&sources,&meters),Err(ApiError(StatusCode::FORBIDDEN,_))));
        assert_eq!(prefs_row(&c,"alice").unwrap(),(stored,2));
    }

    #[test]fn personal_preferences_isolated_revision_and_acl(){
        let c=Connection::open_in_memory().unwrap();
        let mut p=PersonalPrefs::default();
        assert_eq!(prefs_row(&c,"alice").unwrap().1,0);
        assert!(!prefs_table(&c).unwrap());
        p.groups.push(PersonalGroup{id:"g-1".into(),name:"Кухня".into(),keys:vec!["wifi:light".into(),"zigbee:hub/relay".into()]});
        p.tariff.value=Some(4.32);p.limits.insert("light".into(),100.);
        p.widgets.push("favoriteHome".into());
        p.groups[0].keys.push("esphome:aabbccddee01".into());
        assert!(prefs_shape(&p));
        assert!(!prefs_authorized(&p,&BTreeSet::from(["wifi:light".into(),"zigbee:hub/relay".into()]),&BTreeSet::from(["light".into()])));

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
}
