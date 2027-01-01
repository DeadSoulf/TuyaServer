//! Read-only web API, ACL projection and live-data freshness.
use super::*;
#[derive(Clone,Copy)]enum Read{Modules,Cost,Devices,Zigbee,Live,Favorites,Order,Preferences,Events,Users,Diagnostics,Energy,Climate,Yandex,Consumption}
async fn read(app:Shared,h:HeaderMap,which:Read,mobile:bool)->ApiResult{
    work(app,move|app,db|{
        // Session, role and resource projection all use a single SQLite read snapshot.
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=if mobile{app.sessions.principal(&tx,&token(&h)?).map_err(internal)?.ok_or_else(unauth)?}else{principal(app,&tx,&h)?.ok_or_else(unauth)?};
        let policy=Policy::load(&tx,&u.username).map_err(internal)?;
        if matches!(which,Read::Events|Read::Users|Read::Diagnostics)&&u.role!="admin"{return Err(denied())}
        let value=match which{
            Read::Modules=>crate::modules::catalog(u.role=="admin"),
            Read::Cost=>mobile::cost_in(&tx,&policy,&u.username,jiff::Timestamp::now().as_second())?,
            Read::Yandex=>cloud_admin::account(app,&tx,&u,&policy)?,
            Read::Consumption=>mobile::consumption_in(&tx,&policy,jiff::Timestamp::now().as_second())?,
            Read::Energy=>inventory::energy(&tx,&policy)?,
            Read::Climate=>mobile::climate_in(app,&tx,&policy,&u.username)?,
            Read::Devices=>live_wifi(app,&tx,&policy,&u.username)?,
            Read::Zigbee=>live_zigbee(app,&tx,&policy,&u.username)?,
            Read::Live=>json!({"wifi":live_wifi(app,&tx,&policy,&u.username)?,"zigbee":live_zigbee(app,&tx,&policy,&u.username)?}),
            Read::Favorites=>{
                let mut q=tx.prepare(if u.owner{"SELECT source FROM device_favorites WHERE ?1='admin' ORDER BY source"}else{"SELECT source FROM user_favorites WHERE username=?1 ORDER BY source"}).map_err(internal)?;
                let rows=q.query_map([&u.username],|r|r.get::<_,String>(0)).map_err(internal)?;
                let mut out=Vec::new();for row in rows{let s=row.map_err(internal)?;if policy.can_view(&s){out.push(s)}}
                json!({"sources":out})
            },
            Read::Order=>settings::order_read(&tx,&u)?.0,
            Read::Preferences=>{
                let mut q=tx.prepare("SELECT source,hidden_json,revision FROM card_preferences").map_err(internal)?;
                let rows=q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,i64>(2)?))).map_err(internal)?;
                let mut cards=serde_json::Map::new();
                for row in rows{let(s,h,r)=row.map_err(internal)?;if policy.can_view(&s){let h=match h{Some(h)=>serde_json::to_value(serde_json::from_str::<Vec<String>>(&h).map_err(internal)?).map_err(internal)?,None=>Value::Null};cards.insert(s,json!({"hidden":h,"revision":r}));}}
                json!({"cards":cards})
            },
            Read::Events=>{
                let mut q=tx.prepare("SELECT ts,message FROM events ORDER BY id DESC LIMIT 100").map_err(internal)?;
                let rows=q.query_map([],|r|Ok(json!({"ts":r.get::<_,String>(0)?,"message":r.get::<_,String>(1)?}))).map_err(internal)?;
                json!(rows.collect::<rusqlite::Result<Vec<_>>>().map_err(internal)?)
            },
            Read::Users=>{
                let mut q=tx.prepare("SELECT u.username,u.role,u.enabled,(SELECT count(*) FROM family_access f WHERE f.username=u.username AND f.level='view' AND f.source NOT LIKE 'camera:%'),(SELECT count(*) FROM family_access f WHERE f.username=u.username AND f.level='control' AND f.source NOT LIKE 'camera:%'),(SELECT count(*) FROM family_access f WHERE f.username=u.username AND f.level='view' AND f.source LIKE 'camera:%') FROM users u ORDER BY u.username").map_err(internal)?;
                let mut users=vec![json!({"username":"admin","role":"admin","enabled":true,"owner":true})];
                let rows=q.query_map([],|r|Ok(json!({"username":r.get::<_,String>(0)?,"role":r.get::<_,String>(1)?,"enabled":r.get::<_,i64>(2)?==1,"owner":false,"grant_counts":{"view":r.get::<_,i64>(3)?,"control":r.get::<_,i64>(4)?,"cameras":r.get::<_,i64>(5)?}}))).map_err(internal)?;
                users.extend(rows.collect::<rusqlite::Result<Vec<_>>>().map_err(internal)?);json!({"users":users})
            },
            Read::Diagnostics=>{
                let check:String=tx.query_row("PRAGMA quick_check(1)",[],|r|r.get(0)).map_err(internal)?;
                let count:i64=tx.query_row("SELECT count(*) FROM devices",[],|r|r.get(0)).map_err(internal)?;
                json!({"version":env!("CARGO_PKG_VERSION"),"database":check,"devices":count,"tinytuya":"Rust preview","mode":"local","networks":[],"polling":app.poll_metrics.as_ref().and_then(|v|v.lock().ok().map(|v|v.clone())),"subsystems":crate::modules::status(&tx,app.live_since,jiff::Timestamp::now().as_second()).map_err(internal)?,"host":crate::host_metrics::snapshot(&app.db),"host_history":crate::host_metrics::history(&tx,jiff::Timestamp::now().as_second()).map_err(internal)?,"manual_read_enabled":app.diagnostics.is_some(),"settings_write_enabled":app.admin_write&&app.writes_allowed()})
            },
        };
        tx.commit().map_err(internal)?;Ok(Json(value))
    }).await
}
macro_rules! handler{($name:ident,$v:ident)=>{pub(super) async fn $name(State(app):State<Shared>,h:HeaderMap)->ApiResult{read(app,h,Read::$v,false).await}}}
handler!(modules,Modules);handler!(cost,Cost);handler!(devices,Devices);handler!(zigbee,Zigbee);handler!(live,Live);handler!(favorites,Favorites);handler!(order,Order);handler!(preferences,Preferences);handler!(events,Events);handler!(users,Users);handler!(diagnostics,Diagnostics);handler!(energy,Energy);handler!(consumption,Consumption);handler!(climate,Climate);handler!(yandex,Yandex);
async fn history(app:Shared,h:HeaderMap,q:HistoryQuery,domain:Domain)->ApiResult{
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let user=principal(app,&tx,&h)?.ok_or_else(unauth)?;
        let metric=q.metric.as_deref().unwrap_or(match domain{Domain::Energy=>"usage",Domain::Climate=>"temperature"});
        let outcome=mobile::history_in(app,&tx,&user.username,domain,&q.did,metric,q.period.as_deref().unwrap_or("day")).map_err(internal)?;
        tx.commit().map_err(internal)?;
        match outcome{Outcome::Found(v)=>Ok(Json(v)),Outcome::Denied=>Err(denied()),Outcome::Invalid(s)=>Err(ApiError(StatusCode::BAD_REQUEST,s))}
    }).await
}
pub(super) async fn energy_history(State(app):State<Shared>,h:HeaderMap,Query(q):Query<HistoryQuery>)->ApiResult{history(app,h,q,Domain::Energy).await}
pub(super) async fn climate_history(State(app):State<Shared>,h:HeaderMap,Query(q):Query<HistoryQuery>)->ApiResult{history(app,h,q,Domain::Climate).await}
// A snapshot never gains freshness merely because its timestamp is recent.
// Only this process's polling observations can be advertised as current.
fn zigbee_read_fresh(c:&Connection,g:&str,n:&str,start:i64,now:i64)->rusqlite::Result<bool>{
    // Only the exact battery climate profile has a 15-minute polling interval.
    // The gateway must still be healthy within 180 seconds, and observations must
    // come from this process. Never extend the freshness of relays or alarms.
    let climate_age=crate::poll::CLIMATE_FRESH_SECONDS;
    c.query_row("SELECT EXISTS(SELECT 1 FROM zigbee_nodes n JOIN zigbee_gateways g ON g.gateway_id=n.gateway_id WHERE n.gateway_id=?1 AND n.cid=?2 AND n.online=1 AND n.read_result='ok' AND unixepoch(n.read_at) BETWEEN max(?3,?4-CASE WHEN n.category='wsdcg' AND n.product='vtA4pDd6PLUZzXgZ' THEN ?5 ELSE 180 END) AND ?4 AND g.result='ok' AND unixepoch(g.checked_at) BETWEEN max(?3,?4-180) AND ?4)",rusqlite::params![g,n,start,now,climate_age],|r|r.get(0))
}
fn gateway_read_fresh(c:&Connection,id:&str,start:i64,now:i64)->rusqlite::Result<bool>{
    c.query_row("SELECT EXISTS(SELECT 1 FROM devices d JOIN zigbee_gateways g ON g.gateway_id=d.id WHERE d.id=?1 AND d.category='wg2' AND g.result='ok' AND unixepoch(g.checked_at) BETWEEN max(?2,?3-180) AND ?3)",rusqlite::params![id,start,now],|r|r.get(0))
}
pub(in crate::http) fn fresh(app:&App,c:&Connection,d:&Value,child:bool)->std::result::Result<bool,ApiError>{
    let Some(start)=app.live_since else{return Ok(false)};
    let now=jiff::Timestamp::now().as_second();
    let source=d["source_key"].as_str().unwrap_or("");
    let ok=if child{
        let Some((g,n))=source.strip_prefix("zigbee:").and_then(|s|s.split_once('/'))else{return Ok(false)};
        zigbee_read_fresh(c,g,n,start,now).map_err(internal)?
    }else{
        let Some(id)=source.strip_prefix("wifi:")else{return Ok(false)};
        if d["profile"]["kind"]=="gateway"{gateway_read_fresh(c,id,start,now).map_err(internal)?}
        else{c.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND connection='online' AND unixepoch(checked_at) BETWEEN max(?2,?3-90) AND ?3)",rusqlite::params![id,start,now],|r|r.get(0)).map_err(internal)?}
    };
    Ok(ok)
}
pub(in crate::http) fn live_wifi(app:&App,c:&Connection,p:&Policy,user:&str)->std::result::Result<Value,ApiError>{
    let mut v=inventory::wifi(c,p)?;
    for d in v.as_array_mut().expect("array"){
        let fresh=fresh(app,c,d,false)?;
        d["profile"]["fresh"]=json!(fresh);
        if fresh{d["profile"]["note"]=json!("Подтверждённый локальный опрос Rust")}
        if fresh&&d["profile"]["kind"]=="smart_meter"{
            let now=jiff::Timestamp::now().as_second();
            if let (Some(start),Some(id))=(app.live_since,d["id"].as_str()){
                if let Some((ts,values))=crate::cache::phase_live(c,id,start,now).map_err(internal)?{
                    d["profile"]["phase_ts"]=json!(ts);
                    for ((dp,label,unit),value) in [("6.voltage","Напряжение","V"),("6.current","Ток","A"),("6.power","Мощность","W")].into_iter().zip(values){
                        let metric=json!({"dp":dp,"label":label,"unit":unit,"value":value,"source_ts":ts});
                        d["profile"]["metrics"].as_array_mut().expect("metrics").push(metric.clone());
                        d["profile"]["summary_metrics"].as_array_mut().expect("summary").push(metric);
                    }
                }
            }
        }
        let has_key=d["has_key"]==true;
        let state=d["profile"]["relay"].as_bool();
        let confirmed=d["profile"]["kind"]=="gateway"||state.is_some()||d["profile"]["metrics"].as_array().is_some_and(|v|!v.is_empty());
        crate::device_drivers::live(&mut d["profile"]["driver"],fresh,has_key,confirmed);
        let source=d["source_key"].as_str().unwrap_or("");
        let granted=p.control_granted(source);
        let permitted=if let (Some(pilot),Some(state))=(&app.pilot,state){
            fresh&&pilot.can_switch(c,user,source,state).map_err(internal)?
        }else{false};
        let reason=crate::device_drivers::switch_reason(d["pilot"]["eligible"]==true,has_key,granted,fresh,state.is_some(),app.pilot.is_some(),permitted);
        d["pilot"]["permitted"]=json!(permitted);
        d["pilot"]["reason"]=json!(reason);
    }Ok(v)
}
pub(in crate::http) fn live_zigbee(app:&App,c:&Connection,p:&Policy,user:&str)->std::result::Result<Value,ApiError>{
    let mut v=inventory::zigbee(c,p)?;
    for d in v["nodes"].as_array_mut().expect("array"){
        let fresh=fresh(app,c,d,true)?;
        d["profile"]["fresh"]=json!(fresh);
        if fresh{d["profile"]["note"]=json!("Подтверждённый локальный опрос Rust")}
        let has_key=d["gateway_has_key"]==true;
        let state=d["dps"]["1"].as_bool();
        let confirmed=state.is_some()||d["profile"]["metrics"].as_array().is_some_and(|v|!v.is_empty());
        crate::device_drivers::live(&mut d["profile"]["driver"],fresh,has_key,confirmed);
        let source=d["source_key"].as_str().unwrap_or("");
        let granted=p.control_granted(source);
        let permitted=if let (Some(pilot),Some(state))=(&app.pilot,state){
            fresh&&pilot.can_switch(c,user,source,state).map_err(internal)?
        }else{false};
        let reason=crate::device_drivers::switch_reason(d["relay_control"]["eligible"]==true,has_key,granted,fresh,state.is_some(),app.pilot.is_some(),permitted);
        d["relay_control"]["permitted"]=json!(permitted);
        d["relay_control"]["reason"]=json!(reason);
    }Ok(v)
}

#[cfg(test)]mod freshness_tests{
    use super::*;
    #[test]fn gateway_freshness_uses_only_current_authenticated_gateway_reads(){
        let c=Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE devices(id TEXT,category TEXT,connection TEXT);CREATE TABLE zigbee_gateways(gateway_id TEXT,result TEXT,checked_at TEXT);
            INSERT INTO devices VALUES('g','wg2','offline'),('r','dlq','online');
            INSERT INTO zigbee_gateways VALUES('g','ok',datetime(9900,'unixepoch')),('r','ok',datetime(9900,'unixepoch'));").unwrap();
        assert!(gateway_read_fresh(&c,"g",9800,10000).unwrap());
        assert!(!gateway_read_fresh(&c,"g",9950,10000).unwrap());
        assert!(!gateway_read_fresh(&c,"r",9800,10000).unwrap());
        assert!(!gateway_read_fresh(&c,"g",9800,10081).unwrap());
        c.execute("UPDATE zigbee_gateways SET result='error'",[]).unwrap();
        assert!(!gateway_read_fresh(&c,"g",9800,10000).unwrap());
    }
    #[test]fn climate_window_matches_polling_without_extending_alarm_or_relay_freshness(){
        let c=Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE zigbee_nodes(gateway_id TEXT,cid TEXT,online INTEGER,read_result TEXT,read_at TEXT,category TEXT,product TEXT);
            CREATE TABLE zigbee_gateways(gateway_id TEXT, result TEXT, checked_at TEXT);
            INSERT INTO zigbee_gateways VALUES('g','ok',datetime(9990,'unixepoch'));
            INSERT INTO zigbee_nodes VALUES('g','climate',1,'ok',datetime(9200,'unixepoch'),'wsdcg','vtA4pDd6PLUZzXgZ'),
            ('g','other',1,'ok',datetime(9200,'unixepoch'),'wsdcg','unverified'),
            ('g','relay',1,'ok',datetime(9200,'unixepoch'),'kg','LnAjU2Xj3hTvIHQ1'),
            ('g','smoke',1,'ok',datetime(9200,'unixepoch'),'ywbj','up3pngle');").unwrap();
        assert!(zigbee_read_fresh(&c,"g","climate",9000,10000).unwrap());
        for n in ["other","relay","smoke"]{assert!(!zigbee_read_fresh(&c,"g",n,9000,10000).unwrap());}
        assert!(!zigbee_read_fresh(&c,"g","climate",9300,10000).unwrap());
        c.execute("UPDATE zigbee_gateways SET checked_at=datetime(10100,'unixepoch')",[]).unwrap();
        assert!(!zigbee_read_fresh(&c,"g","climate",9000,10161).unwrap());
        assert!(zigbee_read_fresh(&c,"g","climate",9000,10160).unwrap());
        c.execute("UPDATE zigbee_nodes SET online=0",[]).unwrap();
        assert!(!zigbee_read_fresh(&c,"g","climate",9000,10160).unwrap());
    }
}

pub(super) async fn users_mobile(State(app):State<Shared>,h:HeaderMap)->ApiResult{read(app,h,Read::Users,true).await}
