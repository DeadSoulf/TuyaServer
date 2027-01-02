//! Shared UI settings and household account management, only in the isolated web pilot.
use super::*;
use crate::auth::PublicAccount;
use rusqlite::{params, TransactionBehavior};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct Order {
    order: Vec<String>,
    revision: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Card {
    source: String,
    hidden: Option<Vec<String>>,
    revision: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct User {
    username: String,
    role: String,
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default)]
    password: String,
    #[serde(default)]
    create: bool,
}
fn yes() -> bool {
    true
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grants {
    username: String,
    revision: i64,
    grants: BTreeMap<String, String>,
}
#[derive(Deserialize)]
struct Who {
    username: String,
}
#[derive(Deserialize)]
struct ZoneQuery {
    options: Option<String>,
}
pub(super) fn bad() -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, "Некорректные настройки")
}
pub(super) fn conflict() -> ApiError {
    ApiError(
        StatusCode::CONFLICT,
        "Настройки изменились. Обновите страницу.",
    )
}
fn account(
    app: &App,
    c: &Connection,
    h: &HeaderMap,
) -> std::result::Result<PublicAccount, ApiError> {
    principal(app, c, h)?.ok_or_else(unauth)
}
fn account_transport(
    app: &App,
    c: &Connection,
    h: &HeaderMap,
    mobile: bool,
) -> std::result::Result<PublicAccount, ApiError> {
    if mobile {
        app.sessions
            .principal(c, &token(h)?)
            .map_err(internal)?
            .ok_or_else(unauth)
    } else {
        account(app, c, h)
    }
}
fn is_admin(u: &PublicAccount) -> std::result::Result<(), ApiError> {
    if u.role != "admin" {
        Err(denied())
    } else {
        Ok(())
    }
}
// Account/ACL changes must remain serialized with physical commands, but
// should wait for an in-flight poll instead of failing on its first lock.
fn metadata_write_guard<'a>(
    app: &'a App,
    busy_message: &'static str,
) -> std::result::Result<Option<std::sync::MutexGuard<'a, ()>>, ApiError> {
    if !app.writes_allowed() {
        return Err(denied());
    }
    app.write_serial
        .as_ref()
        .map(|lock| {
            lock.metadata(std::time::Duration::from_secs(8))
                .ok_or(ApiError(
                    StatusCode::CONFLICT,
                    busy_message,
                ))
        })
        .transpose()
}
fn account_write_guard(
    app: &App,
) -> std::result::Result<Option<std::sync::MutexGuard<'_, ()>>, ApiError> {
    metadata_write_guard(app, "Контроллер занят; изменения аккаунта не сохранены. Повторите позже")
}
fn plan_write_guard(
    app: &App,
) -> std::result::Result<Option<std::sync::MutexGuard<'_, ()>>, ApiError> {
    metadata_write_guard(app, "Контроллер занят; план не сохранён. Повторите позже")
}
enum WriteKind {
    Immediate,
    Account,
    Plan,
    Label,
}
pub(super) async fn mutate(
    app: Shared,
    h: HeaderMap,
    admin_only: bool,
    f: impl FnOnce(&App, &Connection, &PublicAccount) -> ApiResult + Send + 'static,
) -> ApiResult {
    mutate_with_guard(app, h, false, admin_only, WriteKind::Immediate, f).await
}
pub(super) async fn mutate_label(
    app: Shared,
    h: HeaderMap,
    f: impl FnOnce(&App, &Connection, &PublicAccount) -> ApiResult + Send + 'static,
) -> ApiResult {
    mutate_with_guard(app, h, false, true, WriteKind::Label, f).await
}
pub(super) async fn mutate_plan(
    app: Shared,
    h: HeaderMap,
    f: impl FnOnce(&App, &Connection, &PublicAccount) -> ApiResult + Send + 'static,
) -> ApiResult {
    mutate_with_guard(app, h, false, true, WriteKind::Plan, f).await
}
pub(super) async fn mutate_preferences(
    app: Shared,
    h: HeaderMap,
    f: impl FnOnce(&App, &Connection, &PublicAccount) -> ApiResult + Send + 'static,
) -> ApiResult {
    mutate_with_guard(app, h, false, false, WriteKind::Account, f).await
}
pub(super) async fn mutate_camera(
    app: Shared,
    h: HeaderMap,
    f: impl FnOnce(&App, &Connection, &PublicAccount) -> ApiResult + Send + 'static,
) -> ApiResult {
    super::cameras::mutate_and_sync(app, move |a, c| account(a, c, &h), f).await
}
async fn mutate_with_guard(
    app: Shared,
    h: HeaderMap,
    mobile: bool,
    admin_only: bool,
    kind: WriteKind,
    f: impl FnOnce(&App, &Connection, &PublicAccount) -> ApiResult + Send + 'static,
) -> ApiResult {
    work(app, move |app, db| {
        let user = account_transport(app, db.connection(), &h, mobile)?;
        if admin_only {
            is_admin(&user)?
        }
        if !app.admin_write || !app.writes_allowed() {
            return Err(denied());
        }
        let _serial = match kind {
            WriteKind::Account => account_write_guard(app)?,
            WriteKind::Plan => plan_write_guard(app)?,
            WriteKind::Label => app.label_write_guard()?,
            WriteKind::Immediate => app.write_guard()?,
        };
        let mut cache = crate::cache::Cache::open(&app.db).map_err(internal)?;
        let tx = cache
            .writer()
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(internal)?;
        let u = account_transport(app, &tx, &h, mobile)?;
        if admin_only {
            is_admin(&u)?
        }
        let result = f(app, &tx, &u)?;
        tx.commit().map_err(internal)?;
        Ok(result)
    })
    .await
}
fn known(
    app: &App,
    c: &Connection,
    u: &PublicAccount,
    s: &str,
) -> std::result::Result<bool, ApiError> {
    if s.starts_with("yandex:") {
        Ok(mobile::cloud(app, c, &u.username)
            .and_then(|v| v["devices"].as_array().cloned())
            .is_some_and(|a| a.iter().any(|v| v["id"] == s)))
    } else {
        mobile::known_local(c, s).map_err(internal)
    }
}
fn valid_field(s: &str) -> bool {
    if s.is_empty() || s.len() > 160 {
        return false;
    }
    let digits = |v: &str| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
    if matches!(s, "relay" | "raw" | "count") {
        return true;
    }
    if let Some(v) = s.strip_prefix("detail:") {
        return digits(v);
    }
    if let Some(v) = s.strip_prefix("dp:") {
        return match v.split_once('.') {
            Some((a, b)) => {
                digits(a)
                    && !b.is_empty()
                    && b.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            }
            None => digits(v),
        };
    }
    s.strip_prefix("cloud:").is_some_and(|v| {
        !v.is_empty()
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
    })
}
pub(in crate::http) fn order_read(c: &Connection, u: &PublicAccount) -> ApiResult {
    let policy = Policy::load(c, &u.username).map_err(internal)?;
    let row: Option<(String, i64)> = c
        .query_row(
            "SELECT keys_json,revision FROM device_order WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(internal)?;
    let (raw, revision) = row.unwrap_or(("[]".into(), 0));
    let mut order: Vec<String> = serde_json::from_str(&raw).map_err(internal)?;
    order.retain(|s| policy.can_view(s));
    Ok(Json(json!({"order":order,"revision":revision})))
}
pub(in crate::http) fn order_write(
    app: &App,
    c: &Connection,
    u: &PublicAccount,
    b: Order,
) -> ApiResult {
    if u.role != "admin" {
        return Err(denied());
    }
    if b.revision < 0
        || b.order.len() > 2000
        || b.order.iter().collect::<BTreeSet<_>>().len() != b.order.len()
    {
        return Err(bad());
    }
    let (raw, rev): (String, i64) = c
        .query_row(
            "SELECT keys_json,revision FROM device_order WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(internal)?
        .unwrap_or(("[]".into(), 0));
    if b.revision != rev {
        return Err(conflict());
    }
    for s in &b.order {
        if !mobile::source_valid(s) || !known(app, c, u, s)? {
            return Err(bad());
        }
    }
    let old: Vec<String> = serde_json::from_str(&raw).map_err(internal)?;
    let new = if old != b.order {
        let new = rev.checked_add(1).ok_or_else(bad)?;
        c.execute("INSERT INTO device_order(id,keys_json,revision) VALUES(1,?1,?2) ON CONFLICT(id) DO UPDATE SET keys_json=excluded.keys_json,revision=excluded.revision",params![serde_json::to_string(&b.order).map_err(internal)?,new]).map_err(internal)?;
        new
    } else {
        rev
    };
    Ok(Json(json!({"order":b.order,"revision":new})))
}
async fn order_save(State(app): State<Shared>, h: HeaderMap, Json(b): Json<Order>) -> ApiResult {
    mutate(app, h, true, move |app, c, u| order_write(app, c, u, b)).await
}
async fn card_save(State(app): State<Shared>, h: HeaderMap, Json(mut b): Json<Card>) -> ApiResult {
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
async fn favorite(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<mobile::Favorite>,
) -> ApiResult {
    mutate(app, h, false, move |app, c, u| {
        mobile::favorite_in(app, c, u, b)
    })
    .await
}
fn username(s: &str) -> bool {
    (3..=40).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
        })
}
fn valid_account_password(role: &str, password: &str) -> bool {
    let min = if role == "admin" { 15 } else { 6 };
    (min..=256).contains(&password.chars().count()) && !password.chars().any(char::is_control)
}
async fn user_save(State(app): State<Shared>, h: HeaderMap, Json(b): Json<User>) -> ApiResult {
    user_save_in(app, h, b, false).await
}
async fn user_save_mobile(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<User>,
) -> ApiResult {
    post_header(&h)?;
    user_save_in(app, h, b, true).await
}
async fn user_save_in(app: Shared, h: HeaderMap, mut b: User, mobile: bool) -> ApiResult {
    // Scrypt runs within bounded blocking worker before acquiring SQLite writer.
    work(app,move|app,db|{
        let u=account_transport(app,db.connection(),&h,mobile)?;is_admin(&u)?;
        if !app.admin_write||!app.writes_allowed(){return Err(denied())}
        b.username=b.username.trim().to_ascii_lowercase();
        if !username(&b.username)||b.username=="admin"||b.username==u.username||!matches!(b.role.as_str(),"admin"|"operator"|"viewer")||
            (b.create||!b.password.is_empty())&&(!valid_account_password(&b.role,&b.password)){return Err(bad())}
        let password=zeroize::Zeroizing::new(std::mem::take(&mut b.password));
        let hash=if password.is_empty(){None}else{Some(crate::auth::hash_password(&password).map_err(internal)?)};
        let _serial=account_write_guard(app)?;
        let mut cache=crate::cache::Cache::open(&app.db).map_err(internal)?;
        let tx=cache.writer().transaction_with_behavior(TransactionBehavior::Immediate).map_err(internal)?;
        let actor=account_transport(app,&tx,&h,mobile)?;is_admin(&actor)?;if actor.username==b.username{return Err(denied())}
        let old:Option<String>=tx.query_row("SELECT role FROM users WHERE username=?1",[&b.username],|r|r.get(0)).optional().map_err(internal)?;
        if b.create{
            if old.is_some(){return Err(conflict())}
            if tx.query_row("SELECT count(*) FROM users",[],|r|r.get::<_,i64>(0)).map_err(internal)?>=100{return Err(bad())}
            tx.execute("INSERT INTO users(username,role,enabled,password,revision) VALUES(?1,?2,?3,?4,1)",params![b.username,b.role,b.enabled,hash]).map_err(internal)?;
        }else{
            let old=old.ok_or_else(bad)?;
            if old!="admin"&&b.role=="admin"&&hash.is_none(){return Err(ApiError(StatusCode::BAD_REQUEST,"Для повышения до администратора задайте пароль не короче 15 символов"))}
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PasswordChange {
    current_password: String,
    new_password: String,
}
fn own_hash(c: &Connection, user: &str) -> rusqlite::Result<String> {
    if user == "admin" {
        c.query_row("SELECT password FROM admin WHERE id=1", [], |r| r.get(0))
    } else {
        c.query_row(
            "SELECT password FROM users WHERE username=?1 AND enabled=1",
            [user],
            |r| r.get(0),
        )
    }
}
async fn password_change(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(mut b): Json<PasswordChange>,
) -> std::result::Result<Response, ApiError> {
    let _=work(app,move|app,db|{
        let u=account(app,db.connection(),&h)?;
        if !app.admin_write||!app.writes_allowed(){return Err(denied())}
        let current=zeroize::Zeroizing::new(std::mem::take(&mut b.current_password));
        let new=zeroize::Zeroizing::new(std::mem::take(&mut b.new_password));
        if !(1..=256).contains(&current.chars().count())||!valid_account_password(&u.role,&new)||*current==*new{
            return Err(ApiError(StatusCode::BAD_REQUEST,"Новый пароль должен отличаться от текущего: 6–256 символов для обычного пользователя, 15–256 для администратора"))
        }
        if !app.sessions.permit_login().map_err(internal)?{return Err(ApiError(StatusCode::TOO_MANY_REQUESTS,"Слишком много попыток. Подождите минуту."))}
        let old=zeroize::Zeroizing::new(own_hash(db.connection(),&u.username).map_err(internal)?);
        if !crate::auth::verify_password(&current,&old){
            return Err(ApiError(StatusCode::BAD_REQUEST,"Текущий пароль неверен"))
        }
        let hash=zeroize::Zeroizing::new(crate::auth::hash_password(&new).map_err(internal)?);
        // Revalidate the authenticated account and original hash after scrypt,
        // under the same write guard used for account and control mutations.
        let _serial=account_write_guard(app)?;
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
    let mut response = Json(json!({"ok":true,"reauthenticate":true})).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static(
            "tuya_session=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Strict",
        ),
    );
    Ok(response)
}

fn grants(c: &Connection, user: &str) -> Result<BTreeMap<String, String>> {
    let mut q = c.prepare("SELECT source,level FROM family_access WHERE username=?1")?;
    let r = q.query_map([user], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    Ok(r.collect::<rusqlite::Result<_>>()?)
}
fn member(c: &Connection, name: &str) -> std::result::Result<(String, i64), ApiError> {
    if !username(name) || name == "admin" {
        return Err(bad());
    }
    let r: Option<(String, i64)> = c
        .query_row(
            "SELECT role,revision FROM users WHERE username=?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(internal)?;
    r.filter(|(role, _)| matches!(role.as_str(), "operator" | "viewer"))
        .ok_or_else(bad)
}
async fn family_get(State(app): State<Shared>, h: HeaderMap, Query(q): Query<Who>) -> ApiResult {
    family_get_in(app, h, q, false).await
}
async fn family_get_mobile(
    State(app): State<Shared>,
    h: HeaderMap,
    Query(q): Query<Who>,
) -> ApiResult {
    family_get_in(app, h, q, true).await
}
async fn family_get_in(app: Shared, h: HeaderMap, q: Who, mobile: bool) -> ApiResult {
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=account_transport(app,&tx,&h,mobile)?;is_admin(&u)?;
        let (role,revision)=member(&tx,&q.username)?;
        let p=Policy::load(&tx,&u.username).map_err(internal)?;
        let wifi=inventory::wifi(&tx,&p)?;let zig=inventory::zigbee(&tx,&p)?;
        let mut devices=vec![];
        for rows in [inventory::rows(&wifi)?,inventory::rows(&zig["nodes"])?]{
            for d in rows{
                if d["source_key"].as_str().is_some_and(mobile::source_valid){
                    devices.push(json!({"source":d["source_key"],"name":d["display_name"],"location":d["display_location"],"switch_available":false}))
                }
            }
        }
        if let Some(v)=mobile::cloud(app,&tx,&u.username){
            for d in v["devices"].as_array().into_iter().flatten(){devices.push(json!({"source":d["id"],"name":d["name"],"location":d["location"],"switch_available":false}))}
        }
        for camera in super::cameras::grant_catalog(&tx).map_err(internal)?{devices.push(camera)}
        let v=json!({"username":q.username,"role":role,"revision":revision,"grants":grants(&tx,&q.username).map_err(internal)?,"devices":devices});
        tx.commit().map_err(internal)?;Ok(Json(v))
    }).await
}
async fn family_save(State(app): State<Shared>, h: HeaderMap, Json(b): Json<Grants>) -> ApiResult {
    family_save_in(app, h, b, false).await
}
async fn family_save_mobile(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<Grants>,
) -> ApiResult {
    post_header(&h)?;
    family_save_in(app, h, b, true).await
}
async fn family_save_in(app: Shared, h: HeaderMap, b: Grants, mobile: bool) -> ApiResult {
    mutate_with_guard(
        app,
        h,
        mobile,
        true,
        WriteKind::Account,
        move |app, c, u| {
            let (role, rev) = member(c, &b.username)?;
            if b.username == u.username || b.grants.len() > 2000 || b.revision < 0 {
                return Err(bad());
            }
            if b.revision != rev {
                return Err(conflict());
            }
            let old = grants(c, &b.username).map_err(internal)?;
            for (s, v) in &b.grants {
                if let Some(id) = s.strip_prefix("camera:") {
                    if v != "view" || !super::cameras::grant_known(c, id).map_err(internal)? {
                        return Err(bad());
                    }
                    continue;
                }
                if !mobile::source_valid(s) || !matches!(v.as_str(), "view" | "control") {
                    return Err(bad());
                }
                // Do not add control grants while physical control is not enabled.
                if v == "control" && (role != "operator" || old.get(s) != Some(v)) {
                    return Err(denied());
                }
                if old.get(s) != Some(v) && !known(app, c, u, s)? {
                    return Err(bad());
                }
            }
            c.execute("DELETE FROM family_access WHERE username=?1", [&b.username])
                .map_err(internal)?;
            for (s, v) in b.grants {
                c.execute(
                    "INSERT INTO family_access(username,source,level) VALUES(?1,?2,?3)",
                    params![b.username, s, v],
                )
                .map_err(internal)?;
            }
            c.execute(
                "UPDATE users SET revision=revision+1 WHERE username=?1",
                [&b.username],
            )
            .map_err(internal)?;
            Ok(Json(json!({"ok":true})))
        },
    )
    .await
}
async fn zones(State(app): State<Shared>, h: HeaderMap, Query(q): Query<ZoneQuery>) -> ApiResult {
    work(app, move |app, db| {
        let tx = db.connection().unchecked_transaction().map_err(internal)?;
        let u = account(app, &tx, &h)?;
        let mut v = json!({"timezone":crate::automation::timezone(&tx).map_err(internal)?});
        if u.role == "admin" && q.options.as_deref() == Some("1") {
            let mut options: Vec<String> = jiff::tz::db()
                .available()
                .map(|s| s.to_string())
                .filter(|s| {
                    s == "UTC"
                        || s.contains('/') && !s.starts_with("posix/") && !s.starts_with("right/")
                })
                .collect();
            options.push("UTC".into());
            options.sort();
            options.dedup();
            v["options"] = json!(options);
        }
        tx.commit().map_err(internal)?;
        Ok(Json(v))
    })
    .await
}
async fn revoke_mobile(State(app): State<Shared>, h: HeaderMap, Json(_): Json<Empty>) -> ApiResult {
    work(app, move |app, db| {
        is_admin(&account(app, db.connection(), &h)?)?;
        Ok(Json(
            json!({"revoked":app.sessions.revoke_mobile().map_err(internal)?}),
        ))
    })
    .await
}

#[path = "web_settings_personal.rs"]
mod personal;
#[path = "web_settings_site.rs"]
mod site;
use personal::{personal_get, personal_save};
pub(in crate::http) use personal::{personal_read, personal_write, saved_tariff, PersonalSave};
pub(in crate::http) use site::{
    mobile_plan, mobile_plans, place_cloud, site_delete, site_move, site_write, Placement,
    SiteDelete, SiteMove, SiteSave,
};
use site::{site_get, site_list, site_readings, site_remove, site_save};

pub(in crate::http) fn mobile_account_routes() -> Router<Shared> {
    Router::new()
        .route(
            "/api/v1/users",
            get(super::reads::users_mobile).post(user_save_mobile),
        )
        .route(
            "/api/v1/family-access",
            get(family_get_mobile).post(family_save_mobile),
        )
}
pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/site-plans/readings", get(site_readings))
        .route("/api/site-plans", get(site_list))
        .route("/api/site-plans/{id}", get(site_get))
        .route(
            "/api/site-plans/save",
            post(site_save).layer(axum::extract::DefaultBodyLimit::max(256 * 1024)),
        )
        .route("/api/site-plans/remove", post(site_remove))
        .route(
            "/api/personal-preferences",
            get(personal_get).post(personal_save),
        )
        .route("/api/device-order", post(order_save))
        .route("/api/card-preferences", post(card_save))
        .route("/api/favorites", post(favorite))
        .route("/api/account/password", post(password_change))
        .route("/api/users", post(user_save))
        .route("/api/family-access", get(family_get).post(family_save))
        .route("/api/timezone", get(zones))
        .route("/api/mobile-sessions/revoke", post(revoke_mobile))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn account_guard_waits_for_poll_and_respects_freeze() {
        let controller = Arc::new(crate::controller_lock::Controller::default());
        let app = App {
            production: true,
            write_serial: Some(controller.clone()),
            cloud_sync: None,
            station_lock: std::sync::Mutex::new(()),
            poll_metrics: None,
            diagnostics: None,
            live_since: None,
            smartlife: std::sync::Mutex::new(crate::smartlife::SmartLife::default()),
            discovery_hints: Default::default(),
            admin_write: true,
            preference_lock: None,
            web: None,
            db: PathBuf::new(),
            sessions: crate::auth::Sessions::default(),
            workers: Arc::new(tokio::sync::Semaphore::new(2)),
            cloud: None,
            pilot: None,
        };
        let poll = controller.try_lock().unwrap();
        assert!(app.write_guard().is_err());
        std::thread::scope(|scope| {
            let (started, ready) = std::sync::mpsc::channel();
            let (done, result) = std::sync::mpsc::channel();
            let app_ref = &app;
            let waiter = scope.spawn(move || {
                started.send(()).unwrap();
                let guard = account_write_guard(app_ref);
                done.send(matches!(guard, Ok(Some(_)))).unwrap();
            });
            ready.recv().unwrap();
            assert!(matches!(
                result.recv_timeout(std::time::Duration::from_millis(50)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ));
            drop(poll);
            assert!(result
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap());
            waiter.join().unwrap();
        });
        let poll = controller.try_lock().unwrap();
        std::thread::scope(|scope| {
            let (started, ready) = std::sync::mpsc::channel();
            let (done, result) = std::sync::mpsc::channel();
            let app_ref = &app;
            let waiter = scope.spawn(move || {
                started.send(()).unwrap();
                let guard = plan_write_guard(app_ref);
                done.send(matches!(guard, Ok(Some(_)))).unwrap();
            });
            ready.recv().unwrap();
            assert!(matches!(
                result.recv_timeout(std::time::Duration::from_millis(50)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ));
            drop(poll);
            assert!(result.recv_timeout(std::time::Duration::from_secs(2)).unwrap());
            waiter.join().unwrap();
        });
        let poll = controller.try_lock().unwrap();
        std::thread::scope(|scope| {
            let (started, ready) = std::sync::mpsc::channel();
            let (done, result) = std::sync::mpsc::channel();
            let app_ref = &app;
            let waiter = scope.spawn(move || {
                started.send(()).unwrap();
                let guard = app_ref.label_write_guard();
                done.send(matches!(guard, Ok(Some(_)))).unwrap();
            });
            ready.recv().unwrap();
            // Longer than the former 300 ms timeout, but still a bounded wait.
            assert!(matches!(result.recv_timeout(std::time::Duration::from_millis(400)),Err(std::sync::mpsc::RecvTimeoutError::Timeout)));
            drop(poll);
            assert!(result.recv_timeout(std::time::Duration::from_secs(2)).unwrap());
            waiter.join().unwrap();
        });
        let command = controller.command(std::time::Duration::ZERO).unwrap();
        controller.freeze(&command);
        drop(command);
        assert!(matches!(
            account_write_guard(&app),
            Err(ApiError(StatusCode::CONFLICT, _))
        ));
        assert!(matches!(app.label_write_guard(),Err(ApiError(StatusCode::CONFLICT,_))));
        assert!(matches!(
            plan_write_guard(&app),
            Err(ApiError(StatusCode::CONFLICT, "Контроллер занят; план не сохранён. Повторите позже"))
        ));
    }
    #[test]
    fn account_password_minimum() {
        assert!(!valid_account_password("viewer", "12345"));
        assert!(valid_account_password("viewer", "123456"));
        assert!(valid_account_password("operator", "abcdef"));
        assert!(!valid_account_password("admin", "123456"));
        assert!(valid_account_password("admin", "123456789012345"));
        assert!(!valid_account_password("viewer", "abc\ndef"));
    }
    #[test]
    fn field_and_username_validation() {
        for s in [
            "dp:6.power",
            "dp:16",
            "cloud:temperature",
            "relay",
            "detail:1",
        ] {
            assert!(valid_field(s))
        }
        for s in ["dp:", "dp:1.", "cloud:", "detail:x", "<script>", "dp:1.a.b"] {
            assert!(!valid_field(s))
        }
        assert!(username("test.user-1"));
        assert!(!username("A_bad"));
        assert!(!username("a"));
        assert!(!username("a/b"));
    }
}
