//! Admin-only preview routes. Writes are limited to explicitly isolated SQLite.
use super::*;
use crate::automation as a;
use axum::extract::Path;
use rusqlite::TransactionBehavior;
fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}
fn admin(app: &App, c: &Connection, h: &HeaderMap) -> std::result::Result<(), ApiError> {
    if principal(app, c, h)?.ok_or_else(unauth)?.role != "admin" {
        return Err(denied());
    }
    Ok(())
}
async fn read(State(app): State<Shared>, h: HeaderMap, Path(which): Path<String>) -> ApiResult {
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        admin(app,&tx,&h)?;
        let value=match which.as_str(){
            "scenario-preview"=>a::scenario_listing(&tx).map_err(internal)?,
            "event-queue"=>crate::event_queue::listing(&tx).map_err(internal)?,
            "alerts"=>a::alert_listing(&tx).map_err(internal)?,
            "alert-summary"=>a::alert_summary(&tx).map_err(internal)?,
            "compound-alerts"=>a::compound_listing(&tx).map_err(internal)?,
            "cloud"=>{
                let(t,k,s,p,last):(i64,i64,i64,i64,Option<String>)=tx.query_row("SELECT count(*),count(local_key),count(cloud_synced),COALESCE(sum(CASE WHEN mapping IS NOT NULL AND mapping!='{}' THEN 1 ELSE 0 END),0),max(cloud_synced) FROM devices",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).map_err(internal)?;
                json!({"total":t,"keyed":k,"synced":s,"profiles":p,"last_sync":last,"mode":"one-shot"})
            },
            _=>return Err(ApiError(StatusCode::NOT_IMPLEMENTED,"Маршрут пока не перенесён"))
        };
        tx.commit().map_err(internal)?;Ok(Json(value))
    }).await
}
async fn event_feed(
    State(app): State<Shared>,
    h: HeaderMap,
    Query(cursor): Query<crate::event_feed::Cursor>,
) -> ApiResult {
    work(app, move |app, db| {
        let tx = db.connection().unchecked_transaction().map_err(internal)?;
        admin(app, &tx, &h)?;
        if !cursor.valid() {
            return Err(ApiError(StatusCode::BAD_REQUEST, "Некорректный курсор"));
        }
        let v = crate::event_feed::feed(&tx, &cursor).map_err(internal)?;
        tx.commit().map_err(internal)?;
        Ok(Json(v))
    })
    .await
}
async fn scenario_catalog(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    work(app, move |app, db| {
        let tx = db.connection().unchecked_transaction().map_err(internal)?;
        admin(app, &tx, &h)?;
        let v = a::scenario_catalog(&tx).map_err(internal)?;
        tx.commit().map_err(internal)?;
        Ok(Json(v))
    })
    .await
}
pub(in crate::http) fn metrics(app: &App, c: &Connection) -> Result<Vec<Value>> {
    let mut v = a::alert_catalog(c, now(), false)?;
    if let Some((key, path)) = &app.cloud {
        if let Ok(vault) = crate::vault::Vault::open(key) {
            if let Ok(extra) = a::cloud_alerts(c, &vault, path, now(), None) {
                v.extend(extra)
            }
        }
    }
    Ok(v)
}
async fn alert_catalog(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    work(app, move |app, db| {
        let tx = db.connection().unchecked_transaction().map_err(internal)?;
        admin(app, &tx, &h)?;
        let v = metrics(app, &tx).map_err(internal)?;
        tx.commit().map_err(internal)?;
        Ok(Json(json!({"metrics":v})))
    })
    .await
}
fn invalid(_: impl std::fmt::Display) -> ApiError {
    ApiError(
        StatusCode::BAD_REQUEST,
        "Некорректные параметры или запись не найдена",
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioId {
    scenario_id: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Test {
    scenario_id: i64,
    button: u64,
    event: String,
    request_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AlertId {
    rule_id: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Toggle {
    rule_id: i64,
    enabled: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ack {
    event_id: Option<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Zone {
    timezone: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct Label {
    source: String,
    #[serde(default)]
    alias: String,
    #[serde(default)]
    location: String,
    #[serde(default)]
    placement: Option<super::settings::Placement>,
}
async fn mutate(
    app: Shared,
    h: HeaderMap,
    f: impl FnOnce(&Connection) -> Result<Value> + Send + 'static,
) -> ApiResult {
    work(app, move |app, db| {
        admin(app, db.connection(), &h)?;
        if !app.admin_write || !app.writes_allowed() {
            return Err(ApiError(
                StatusCode::FORBIDDEN,
                "Изменения в режиме просмотра запрещены",
            ));
        }
        let _serial = app.write_guard()?;
        let mut cache = crate::cache::Cache::open(&app.db).map_err(internal)?;
        let tx = cache
            .writer()
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(internal)?;
        admin(app, &tx, &h)?;
        let v = f(&tx).map_err(invalid)?;
        tx.commit().map_err(internal)?;
        Ok(Json(v))
    })
    .await
}
macro_rules! change {
    ($n:ident,$ty:ty,$body:ident,$expr:expr) => {
        async fn $n(State(app): State<Shared>, h: HeaderMap, Json($body): Json<$ty>) -> ApiResult {
            mutate(app, h, move |c| ($expr)(c, $body)).await
        }
    };
}
change!(scenario_save, a::Scenario, b, |c, b| a::scenario_save(c, b));
change!(queue_add, crate::event_queue::Request, b, |c, b| {
    crate::event_queue::enqueue(c, b, now())
});
change!(scenario_remove, ScenarioId, b, |c, b: ScenarioId| {
    a::scenario_remove(c, b.scenario_id)
});
change!(scenario_test, Test, b, |c, b: Test| a::simulate_once(
    c,
    b.scenario_id,
    b.button,
    &b.event,
    now(),
    b.request_id.as_deref()
));
async fn compound_save(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<a::Compound>,
) -> ApiResult {
    super::settings::mutate(app, h, true, move |app, c, _| {
        let catalog = metrics(app, c).map_err(internal)?;
        Ok(Json(a::compound_save(c, b, &catalog).map_err(invalid)?))
    })
    .await
}
change!(compound_toggle, Toggle, b, |c, b: Toggle| {
    a::compound_change(c, b.rule_id, Some(b.enabled))
});
change!(compound_remove, AlertId, b, |c, b: AlertId| {
    a::compound_change(c, b.rule_id, None)
});
async fn compound_test(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<AlertId>,
) -> ApiResult {
    super::settings::mutate(app, h, true, move |app, c, _| {
        let now = now();
        let mut values = a::alert_catalog_since(
            c,
            now,
            app.live_since.is_some(),
            app.live_since.unwrap_or(0),
        )
        .map_err(internal)?;
        if let Some((key, path)) = &app.cloud {
            if let Ok(vault) = crate::vault::Vault::open(key) {
                if let Ok(extra) = a::cloud_alerts(c, &vault, path, now, app.live_since) {
                    values.extend(extra)
                }
            }
        }
        Ok(Json(
            a::compound_test(c, b.rule_id, &values, now).map_err(invalid)?,
        ))
    })
    .await
}
async fn alert_save(State(app): State<Shared>, h: HeaderMap, Json(b): Json<a::Rule>) -> ApiResult {
    super::settings::mutate(app, h, true, move |app, c, _| {
        let catalog = metrics(app, c).map_err(internal)?;
        Ok(Json(a::alert_save(c, b, &catalog).map_err(invalid)?))
    })
    .await
}
change!(alert_toggle, Toggle, b, |c, b: Toggle| a::alert_change(
    c,
    "toggle",
    Some(b.rule_id),
    Some(b.enabled)
));
change!(alert_remove, AlertId, b, |c, b: AlertId| a::alert_change(
    c,
    "remove",
    Some(b.rule_id),
    None
));
change!(alert_ack, Ack, b, |c, b: Ack| a::alert_change(
    c, "ack", b.event_id, None
));
change!(timezone_save, Zone, b, |c, b: Zone| a::timezone_save(
    c,
    &b.timezone,
    now()
));
pub(in crate::http) fn label_write(
    app: &App,
    c: &Connection,
    u: &crate::auth::PublicAccount,
    mut b: Label,
) -> Result<Value> {
    if b.alias.chars().count() > 100
        || b.location.chars().count() > 100
        || b.source.len() > 300
        || b.alias
            .chars()
            .chain(b.location.chars())
            .any(char::is_control)
    {
        anyhow::bail!("invalid label")
    }
    if b.source.starts_with("yandex:") {
        if !mobile::source_valid(&b.source) || u.role != "admin" {
            anyhow::bail!("invalid cloud source")
        }
        let cloud = mobile::cloud(app, c, &u.username)
            .ok_or_else(|| anyhow::anyhow!("cloud unavailable"))?;
        let device = cloud["devices"]
            .as_array()
            .and_then(|a| a.iter().find(|v| v["id"] == b.source))
            .ok_or_else(|| anyhow::anyhow!("unknown cloud source"))?;
        let name = if b.alias.trim().is_empty() {
            device["original_name"].as_str().unwrap_or("")
        } else {
            b.alias.trim()
        };
        if let Some(room) = super::settings::place_cloud(c, &b.source, name, b.placement.as_ref())?
        {
            b.location = room;
        }
    } else if b.placement.is_some() || !mobile::known_local(c, &b.source)? {
        anyhow::bail!("unknown source")
    }
    if b.alias.trim().is_empty() && b.location.trim().is_empty() {
        c.execute("DELETE FROM device_labels WHERE source=?1", [&b.source])?;
    } else {
        c.execute("INSERT INTO device_labels(source,alias,location) VALUES(?1,?2,?3) ON CONFLICT(source) DO UPDATE SET alias=excluded.alias,location=excluded.location",rusqlite::params![b.source,b.alias.trim(),b.location.trim()])?;
    }
    Ok(json!({"ok":true,"source":b.source,"alias":b.alias.trim(),"location":b.location.trim()}))
}
pub(in crate::http) fn label_error(error: anyhow::Error) -> ApiError {
    match error.to_string().as_str() {
        "plan changed" => ApiError(StatusCode::CONFLICT,"План изменён. Откройте выбор помещения заново; изменения не сохранены."),
        "manual marker already exists" => ApiError(StatusCode::CONFLICT,"Устройство уже размещено вручную. Переместите его в редакторе плана."),
        "no free marker position" => ApiError(StatusCode::UNPROCESSABLE_ENTITY,"В помещении нет свободного места. Разместите устройство вручную в редакторе плана."),
        _ => invalid(error),
    }
}
async fn label_save(State(app): State<Shared>, h: HeaderMap, Json(b): Json<Label>) -> ApiResult {
    super::settings::mutate_label(app, h, move |a, c, u| {
        Ok(Json(label_write(a, c, u, b).map_err(label_error)?))
    })
    .await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SmartCode {
    user_code: String,
}
fn smart_owner(app: &App, db: &Connection, h: &HeaderMap) -> std::result::Result<String, ApiError> {
    admin(app, db, h)?;
    if app.live_since.is_some()
        || !app.admin_write
        || app.preference_lock.is_none()
        || std::env::var("TUYA_PREVIEW_SMARTLIFE").as_deref() != Ok("1")
    {
        return Err(denied());
    }
    cookie(h).ok_or_else(unauth)
}
async fn smart_start(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(body): Json<SmartCode>,
) -> ApiResult {
    work(app, move |app, db| {
        let owner = smart_owner(app, db.connection(), &h)?;
        let mut s = app
            .smartlife
            .try_lock()
            .map_err(|_| ApiError(StatusCode::CONFLICT, "Smart Life busy"))?;
        Ok(Json(s.start(&owner, body.user_code.trim()).map_err(
            |_| ApiError(StatusCode::BAD_GATEWAY, "Не удалось получить QR-код"),
        )?))
    })
    .await
}
async fn smart_finish(State(app): State<Shared>, h: HeaderMap, Json(_): Json<Empty>) -> ApiResult {
    work(app, move |app, db| {
        let owner = smart_owner(app, db.connection(), &h)?;
        let mut s = app
            .smartlife
            .try_lock()
            .map_err(|_| ApiError(StatusCode::CONFLICT, "Smart Life busy"))?;
        let Some(items) = s
            .finish(&owner)
            .map_err(|_| ApiError(StatusCode::BAD_GATEWAY, "Ошибка авторизации или импорта"))?
        else {
            return Ok(Json(json!({"state":"pending"})));
        };
        smart_owner(app, db.connection(), &h)?;
        let parent = app.db.parent().ok_or_else(|| internal("pilot directory"))?;
        let vault = crate::vault::Vault::open(&parent.join("master.key")).map_err(internal)?;
        let mut cache = crate::cache::Cache::open(&app.db).map_err(internal)?;
        let mut result =
            crate::cloud_import::apply(cache.writer(), &vault, &items).map_err(internal)?;
        result["state"] = json!("done");
        Ok(Json(result))
    })
    .await
}
async fn smart_cancel(State(app): State<Shared>, h: HeaderMap, Json(_): Json<Empty>) -> ApiResult {
    work(app, move |app, db| {
        let owner = smart_owner(app, db.connection(), &h)?;
        app.smartlife
            .try_lock()
            .map_err(|_| ApiError(StatusCode::CONFLICT, "Smart Life busy"))?
            .cancel(&owner);
        Ok(Json(json!({"ok":true})))
    })
    .await
}
async fn schedule_list(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    work(app, move |app, db| {
        let tx = db.connection().unchecked_transaction().map_err(internal)?;
        let u = principal(app, &tx, &h)?.ok_or_else(unauth)?;
        if !u.owner || u.role != "admin" {
            return Err(denied());
        }
        let mut v = crate::scheduled::listing(&tx).map_err(internal)?;
        let allowed = if app.production
            && app.admin_write
            && app.write_serial.is_some()
            && app.pilot.is_some()
        {
            crate::scheduled::allowed()
        } else {
            Default::default()
        };
        let mut targets = crate::scheduled::catalog(&tx).map_err(internal)?;
        for t in &mut targets {
            let source = t["source"].as_str().unwrap_or("");
            let allowed = allowed.contains(source)
                && app.pilot.as_ref().is_some_and(|p| {
                    p.can_switch(&tx, &u.username, source, false)
                        .unwrap_or(false)
                });
            t["physical_allowed"] = json!(allowed);
        }
        v["targets"] = json!(targets);
        v["timezone"] = json!(a::timezone(&tx).map_err(internal)?);
        v["physical_enabled"] = json!(!allowed.is_empty());
        tx.commit().map_err(internal)?;
        Ok(Json(v))
    })
    .await
}
async fn schedule_save(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<crate::scheduled::Rule>,
) -> ApiResult {
    super::settings::mutate(app, h, true, move |app, c, u| {
        if !u.owner {
            return Err(denied());
        }
        let allowed = app.production
            && app.write_serial.is_some()
            && crate::scheduled::allowed().contains(&b.target)
            && app.pilot.as_ref().is_some_and(|p| {
                p.can_switch(c, &u.username, &b.target, !b.value)
                    .unwrap_or(false)
            });
        if b.physical && !allowed {
            return Err(denied());
        }
        Ok(Json(
            crate::scheduled::save(c, b, allowed).map_err(invalid)?,
        ))
    })
    .await
}
async fn schedule_remove(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<AlertId>,
) -> ApiResult {
    super::settings::mutate(app, h, true, move |_, c, u| {
        if !u.owner {
            return Err(denied());
        }
        Ok(Json(
            crate::scheduled::remove(c, b.rule_id).map_err(invalid)?,
        ))
    })
    .await
}
pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/smartlife/start", post(smart_start))
        .route("/api/smartlife/finish", post(smart_finish))
        .route("/api/smartlife/cancel", post(smart_cancel))
        .route(
            "/api/scenario-preview",
            get(|State(app): State<Shared>, h: HeaderMap| {
                read(State(app), h, Path("scenario-preview".into()))
            }),
        )
        .route(
            "/api/alerts",
            get(|State(app): State<Shared>, h: HeaderMap| {
                read(State(app), h, Path("alerts".into()))
            }),
        )
        .route("/api/event-feed", get(event_feed))
        .route(
            "/api/event-queue",
            get(|State(app): State<Shared>, h: HeaderMap| {
                read(State(app), h, Path("event-queue".into()))
            })
            .post(queue_add),
        )
        .route(
            "/api/alerts/summary",
            get(|State(app): State<Shared>, h: HeaderMap| {
                read(State(app), h, Path("alert-summary".into()))
            }),
        )
        .route(
            "/api/cloud",
            get(|State(app): State<Shared>, h: HeaderMap| {
                read(State(app), h, Path("cloud".into()))
            }),
        )
        .route("/api/scenario-preview/catalog", get(scenario_catalog))
        .route("/api/scenario-preview/save", post(scenario_save))
        .route("/api/scenario-preview/remove", post(scenario_remove))
        .route("/api/scenario-preview/test", post(scenario_test))
        .route(
            "/api/compound-alerts",
            get(|State(app): State<Shared>, h: HeaderMap| {
                read(State(app), h, Path("compound-alerts".into()))
            }),
        )
        .route("/api/action-schedules", get(schedule_list))
        .route("/api/action-schedules/save", post(schedule_save))
        .route("/api/action-schedules/remove", post(schedule_remove))
        .route("/api/compound-alerts/save", post(compound_save))
        .route("/api/compound-alerts/toggle", post(compound_toggle))
        .route("/api/compound-alerts/remove", post(compound_remove))
        .route("/api/compound-alerts/test", post(compound_test))
        .route("/api/alerts/catalog", get(alert_catalog))
        .route("/api/alerts/save", post(alert_save))
        .route("/api/alerts/toggle", post(alert_toggle))
        .route("/api/alerts/remove", post(alert_remove))
        .route("/api/alerts/ack", post(alert_ack))
        .route("/api/timezone", post(timezone_save))
        .route("/api/device-labels", post(label_save))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::read_only_app;

    #[test]
    fn admin_requires_current_web_session_and_role() -> Result<()> {
        let c = Connection::open_in_memory()?;
        c.execute_batch("CREATE TABLE users(username TEXT PRIMARY KEY,role TEXT,enabled INTEGER,password TEXT,revision INTEGER)")?;
        let password = "web-admin-fixture";
        c.execute(
            "INSERT INTO users VALUES('member','viewer',1,?1,1)",
            [crate::auth::hash_password(password)?],
        )?;
        let mut app = read_only_app();
        let mut h = HeaderMap::new();
        assert!(matches!(
            admin(&app, &c, &h),
            Err(ApiError(StatusCode::NOT_FOUND, _))
        ));
        app.web = Some(Web {
            html: String::new(),
            csp: HeaderValue::from_static("default-src 'none'"),
            port: 443,
        });
        let login = || -> Result<HeaderValue> {
            let LoginResult::Accepted(reply) =
                app.sessions
                    .login_for(&c, "member", password, Audience::Web)?
            else {
                anyhow::bail!("fixture login rejected")
            };
            Ok(HeaderValue::from_str(&format!(
                "{}={}",
                COOKIE, reply.access_token
            ))?)
        };
        assert!(matches!(
            admin(&app, &c, &h),
            Err(ApiError(StatusCode::UNAUTHORIZED, _))
        ));
        h.insert(header::COOKIE, login()?);
        assert!(matches!(
            admin(&app, &c, &h),
            Err(ApiError(StatusCode::FORBIDDEN, _))
        ));
        c.execute("UPDATE users SET role='admin', revision=2", [])?;
        assert!(matches!(
            admin(&app, &c, &h),
            Err(ApiError(StatusCode::UNAUTHORIZED, _))
        ));
        h.insert(header::COOKIE, login()?);
        assert!(admin(&app, &c, &h).is_ok());
        c.execute("UPDATE users SET enabled=0", [])?;
        assert!(matches!(
            admin(&app, &c, &h),
            Err(ApiError(StatusCode::UNAUTHORIZED, _))
        ));
        Ok(())
    }

    #[test]
    fn invalid_label_changes_leave_existing_device_unchanged() -> Result<()> {
        let app = read_only_app();
        let c = Connection::open_in_memory()?;
        c.execute_batch(
            "CREATE TABLE devices(id TEXT PRIMARY KEY);
            CREATE TABLE device_labels(source TEXT PRIMARY KEY, alias TEXT, location TEXT);
            INSERT INTO devices VALUES('lamp');",
        )?;
        let owner = crate::auth::PublicAccount {
            username: "admin".into(),
            role: "admin".into(),
            enabled: true,
            owner: true,
        };
        let save = |source: &str, alias: &str, location: &str| {
            label_write(
                &app,
                &c,
                &owner,
                Label {
                    source: source.into(),
                    alias: alias.into(),
                    location: location.into(),
                    placement: None,
                },
            )
        };
        let source = "wifi:lamp";
        let saved = save(source, " Свет ", " Кухня ")?;
        assert_eq!(saved["alias"], "Свет");
        assert_eq!(saved["location"], "Кухня");
        assert!(save(source, "bad\nname", "").is_err());
        assert!(save(source, "", &"я".repeat(101)).is_err());
        assert!(save("wifi:unknown", "name", "").is_err());
        let stored: (String, String) = c.query_row(
            "SELECT alias,location FROM device_labels WHERE source=?1",
            [source],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(stored, ("Свет".into(), "Кухня".into()));
        save(source, " ", "")?;
        assert_eq!(
            c.query_row("SELECT count(*) FROM device_labels", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        Ok(())
    }
}
