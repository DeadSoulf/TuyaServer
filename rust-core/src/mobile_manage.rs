//! Mobile metadata/notification writes. Same validators as web, distinct bearer audience.
//! No physical commands or physical schedule changes.
use super::*;
use crate::automation as a;
use crate::http::web::{administration as admin, settings as w};
fn denied() -> ApiError {
    ApiError(StatusCode::FORBIDDEN, "Недостаточно прав")
}
fn invalid(_: impl std::fmt::Display) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, "Некорректные параметры")
}
async fn read(
    app: Shared,
    h: HeaderMap,
    admin_only: bool,
    f: impl FnOnce(&App, &Connection, &PublicAccount) -> ApiResult + Send + 'static,
) -> ApiResult {
    let t = token(&h)?;
    work(app, move |app, db| {
        let tx = db.connection().unchecked_transaction().map_err(internal)?;
        let u = principal(app, &tx, &t)?;
        if admin_only && u.role != "admin" {
            return Err(denied());
        }
        let result = f(app, &tx, &u)?;
        tx.commit().map_err(internal)?;
        Ok(result)
    })
    .await
}
async fn mutate(
    app: Shared,
    h: HeaderMap,
    admin_only: bool,
    f: impl FnOnce(&App, &Connection, &PublicAccount) -> ApiResult + Send + 'static,
) -> ApiResult {
    mutate_with_guard(app, h, admin_only, 0, f).await
}
async fn mutate_with_guard(
    app: Shared,
    h: HeaderMap,
    admin_only: bool,
    guard_kind: u8,
    f: impl FnOnce(&App, &Connection, &PublicAccount) -> ApiResult + Send + 'static,
) -> ApiResult {
    post_header(&h)?;
    let t = token(&h)?;
    work(app, move |app, db| {
        let u = principal(app, db.connection(), &t)?;
        if admin_only && u.role != "admin" || !app.admin_write || !app.writes_allowed() {
            return Err(denied());
        }
        let _guard = match guard_kind {
            1 => app.camera_write_guard()?,
            2 => app.label_write_guard()?,
            _ => app.write_guard()?,
        };
        let mut cache = crate::cache::Cache::open(&app.db).map_err(internal)?;
        let tx = cache
            .writer()
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(internal)?;
        let u = principal(app, &tx, &t)?;
        if admin_only && u.role != "admin" {
            return Err(denied());
        }
        let result = f(app, &tx, &u)?;
        tx.commit().map_err(internal)?;
        Ok(result)
    })
    .await
}
async fn cameras_probe(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<web::cameras::streams::Probe>,
) -> ApiResult {
    post_header(&h)?;
    let t = token(&h)?;
    work(app, move |a, db| {
        web::cameras::streams::probe_in(a, b, || {
            Ok(principal(a, db.connection(), &t)?.role == "admin")
        })
    })
    .await
}
async fn cameras_verify_streams(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<web::cameras::verify::VerifyStreams>,
) -> ApiResult {
    post_header(&h)?;
    let t = token(&h)?;
    let before = t.clone();
    let _ = work(app.clone(), move |a, db| {
        if !a.production || principal(a, db.connection(), &before)?.role != "admin" {
            return Err(denied());
        }
        Ok(Json(json!(true)))
    })
    .await?;
    let permit = web::cameras::VERIFY_STREAMS.try_acquire().map_err(|_| {
        ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "Проверка видеопотоков уже выполняется",
        )
    })?;
    let result = tokio::task::spawn_blocking(move || {
        let db = Storage::open(&app.db).map_err(internal)?;
        let c = db.connection();
        web::cameras::verify::verify_streams_in(&app, c, b, || {
            Ok(principal(&app, c, &t)?.role == "admin")
        })
    })
    .await
    .map_err(internal)?;
    drop(permit);
    result
}
async fn cameras_list(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    read(app, h, false, web::cameras::read_in).await
}
async fn cameras_save(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<web::cameras::Save>,
) -> ApiResult {
    post_header(&h)?;
    let t = token(&h)?;
    web::cameras::mutate_and_sync(
        app,
        move |a, c| principal(a, c, &t),
        move |a, c, u| web::cameras::save_in(a, c, u, b),
    )
    .await
}
async fn cameras_archive(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<web::cameras::Change>,
) -> ApiResult {
    post_header(&h)?;
    let t = token(&h)?;
    web::cameras::mutate_and_sync(
        app,
        move |a, c| principal(a, c, &t),
        move |a, c, u| web::cameras::archive_in(a, c, u, b),
    )
    .await
}
async fn cameras_apply(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<web::cameras::Change>,
) -> ApiResult {
    post_header(&h)?;
    let t = token(&h)?;
    work(app, move |a, db| {
        let c = db.connection();
        web::cameras::apply_in(a, c, b, || Ok(principal(a, c, &t)?.role == "admin"))
    })
    .await
}
async fn cameras_restart(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(_): Json<crate::http::Empty>,
) -> ApiResult {
    post_header(&h)?;
    let t = token(&h)?;
    work(app, move |a, db| {
        web::cameras::restart_in(a, db.connection(), || {
            Ok(principal(a, db.connection(), &t)?.role == "admin")
        })
    })
    .await
}
async fn order(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    read(app, h, false, |_, c, u| w::order_read(c, u)).await
}
async fn prefs(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    read(app, h, false, w::personal_read).await
}
async fn event_queue(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    read(app, h, true, |_, c, _| {
        Ok(Json(crate::event_queue::listing(c).map_err(internal)?))
    })
    .await
}
async fn event_feed(
    State(app): State<Shared>,
    h: HeaderMap,
    Query(cursor): Query<crate::event_feed::Cursor>,
) -> ApiResult {
    read(app, h, true, move |_, c, _| {
        if !cursor.valid() {
            return Err(ApiError(StatusCode::BAD_REQUEST, "Некорректный курсор"));
        }
        Ok(Json(crate::event_feed::feed(c, &cursor).map_err(internal)?))
    })
    .await
}
async fn scan(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(_): Json<crate::http::Empty>,
) -> ApiResult {
    post_header(&h)?;
    let t = token(&h)?;
    work(app, move |app, db| {
        let u = principal(app, db.connection(), &t)?;
        if !web::registry::scan_allowed(
            app.production,
            app.admin_write,
            &u.role,
            app.preference_lock.is_some() && app.live_since.is_none(),
            std::env::var("TUYA_PREVIEW_PASSIVE_SCAN").as_deref() == Ok("1"),
        ) {
            return Err(denied());
        }
        let rows = crate::discovery::scan(&web::registry::scan_networks()?)
            .map_err(|_| ApiError(StatusCode::CONFLICT, "UDP-поиск занят или недоступен"))?;
        if principal(app, db.connection(), &t)? != u {
            return Err(denied());
        }
        let rows = web::registry::annotate_local(db.connection(), rows, false).map_err(internal)?;
        web::registry::remember_scan(app,&rows)?;
        Ok(Json(json!({"devices":rows,"verified":false})))
    })
    .await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GatewayRefresh {
    gateway_id: String,
}
async fn zigbee_refresh(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<GatewayRefresh>,
) -> ApiResult {
    post_header(&h)?;
    let t = token(&h)?;
    work(app, move |app, db| {
        let c = db.connection();
        let u = principal(app, c, &t)?;
        if u.role != "admin" {
            return Err(denied());
        }
        web::diagnostics::refresh_gateway(app, c, &b.gateway_id, || Ok(principal(app, c, &t)? == u))
    })
    .await
}
async fn esphome_discover(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(_): Json<crate::http::Empty>,
) -> ApiResult {
    post_header(&h)?;
    let t = token(&h)?;
    work(app, move |app, db| {
        let u = principal(app, db.connection(), &t)?;
        if !app.production || u.role != "admin" {
            return Err(denied());
        }
        let result = web::esphome::mobile_discover(db.connection())?;
        if principal(app, db.connection(), &t)? != u {
            return Err(denied());
        }
        Ok(result)
    })
    .await
}
async fn esphome_add(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<web::esphome::NativeAdd>,
) -> ApiResult {
    post_header(&h)?;
    let t = token(&h)?;
    work(app, move |app, db| {
        let u = principal(app, db.connection(), &t)?;
        if !app.production || u.role != "admin" {
            return Err(denied());
        }
        web::esphome::register_native(app, b, |c| Ok(principal(app, c, &t)? == u))
    })
    .await
}
async fn alert_summary(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    read(app, h, true, |_, c, _| {
        Ok(Json(a::alert_summary(c).map_err(internal)?))
    })
    .await
}
async fn catalog(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    read(app,h,true,|app,c,u|Ok(Json(json!({"metrics":admin::metrics(app,c).map_err(internal)?,"scenarios":a::scenario_catalog(c).map_err(internal)?,"schedule_targets":if u.owner{crate::scheduled::catalog(c).map_err(internal)?}else{vec![]}})))).await
}
macro_rules! change {
    ($name:ident,$ty:ty,$is_admin:expr,$f:expr) => {
        async fn $name(State(app): State<Shared>, h: HeaderMap, Json(b): Json<$ty>) -> ApiResult {
            mutate(app, h, $is_admin, move |app, c, u| ($f)(app, c, u, b)).await
        }
    };
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Id {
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
change!(device_add, web::registry::Device, true, |app, c, _, b| {
    web::registry::save_device(app, c, b, true)
});
change!(order_save, w::Order, true, w::order_write);
async fn prefs_save(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<w::PersonalSave>,
) -> ApiResult {
    mutate_with_guard(app, h, false, 1, move |a, c, u| {
        w::personal_write(a, c, u, b)
    })
    .await
}
change!(site_move, w::SiteMove, true, w::site_move);
change!(site_save, w::SiteSave, true, w::site_write);
change!(site_remove, w::SiteDelete, true, |_, c, _, b| {
    w::site_delete(c, b)
});
async fn label(State(app): State<Shared>, h: HeaderMap, Json(b): Json<admin::Label>) -> ApiResult {
    mutate_with_guard(app, h, true, 2, move |a, c, u| {
        Ok(Json(admin::label_write(a, c, u, b).map_err(admin::label_error)?))
    })
    .await
}
change!(alert_save, a::Rule, true, |app, c, _, b| Ok(Json(
    a::alert_save(c, b, &admin::metrics(app, c).map_err(internal)?).map_err(invalid)?
)));
change!(alert_toggle, Toggle, true, |_, c, _, b: Toggle| Ok(Json(
    a::alert_change(c, "toggle", Some(b.rule_id), Some(b.enabled)).map_err(invalid)?
)));
change!(alert_remove, Id, true, |_, c, _, b: Id| Ok(Json(
    a::alert_change(c, "remove", Some(b.rule_id), None).map_err(invalid)?
)));
change!(alert_ack, Ack, true, |_, c, _, b: Ack| Ok(Json(
    a::alert_change(c, "ack", b.event_id, None).map_err(invalid)?
)));
change!(compound_save, a::Compound, true, |app, c, _, b| Ok(Json(
    a::compound_save(c, b, &admin::metrics(app, c).map_err(internal)?).map_err(invalid)?
)));
change!(compound_toggle, Toggle, true, |_, c, _, b: Toggle| Ok(
    Json(a::compound_change(c, b.rule_id, Some(b.enabled)).map_err(invalid)?)
));
change!(compound_remove, Id, true, |_, c, _, b: Id| Ok(Json(
    a::compound_change(c, b.rule_id, None).map_err(invalid)?
)));
change!(scenario_save, a::Scenario, true, |_, c, _, b| Ok(Json(
    a::scenario_save(c, b).map_err(invalid)?
)));
change!(
    scenario_remove,
    ScenarioId,
    true,
    |_, c, _, b: ScenarioId| Ok(Json(a::scenario_remove(c, b.scenario_id).map_err(invalid)?))
);
change!(
    queue_add,
    crate::event_queue::Request,
    true,
    |_, c, _, b| Ok(Json(
        crate::event_queue::enqueue(c, b, jiff::Timestamp::now().as_second()).map_err(invalid)?
    ))
);
change!(scenario_test, Test, true, |_, c, _, b: Test| Ok(Json(
    a::simulate_once(
        c,
        b.scenario_id,
        b.button,
        &b.event,
        jiff::Timestamp::now().as_second(),
        b.request_id.as_deref()
    )
    .map_err(invalid)?
)));
fn schedule_safe(c: &Connection, id: Option<i64>) -> std::result::Result<(), ApiError> {
    if let Some(id) = id {
        let v = crate::scheduled::listing(c).map_err(internal)?;
        if !v["rules"]
            .as_array()
            .is_some_and(|a| a.iter().any(|r| r["id"] == id && r["physical"] == false))
        {
            return Err(denied());
        }
    }
    Ok(())
}
change!(
    schedule_save,
    crate::scheduled::Rule,
    true,
    |_, c, u: &PublicAccount, b: crate::scheduled::Rule| {
        if !u.owner || b.physical {
            return Err(denied());
        }
        schedule_safe(c, b.id)?;
        Ok(Json(crate::scheduled::save(c, b, false).map_err(invalid)?))
    }
);
change!(
    schedule_remove,
    Id,
    true,
    |_, c, u: &PublicAccount, b: Id| {
        if !u.owner {
            return Err(denied());
        }
        schedule_safe(c, Some(b.rule_id))?;
        Ok(Json(
            crate::scheduled::remove(c, b.rule_id).map_err(invalid)?,
        ))
    }
);
pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route(
            "/api/v1/cameras/verify-streams",
            post(cameras_verify_streams),
        )
        .route("/api/v1/cameras/probe", post(cameras_probe))
        .route("/api/v1/cameras", get(cameras_list).post(cameras_save))
        .route("/api/v1/cameras/archive", post(cameras_archive))
        .route("/api/v1/cameras/apply", post(cameras_apply))
        .route("/api/v1/cameras/restart-frigate", post(cameras_restart))
        .route("/api/v1/device-order", get(order).post(order_save))
        .route("/api/v1/personal-preferences", get(prefs).post(prefs_save))
        .route("/api/v1/site-plans/move", post(site_move))
        .route(
            "/api/v1/site-plans/save",
            post(site_save).layer(axum::extract::DefaultBodyLimit::max(256 * 1024)),
        )
        .route("/api/v1/site-plans/remove", post(site_remove))
        .route("/api/v1/device-label", post(label))
        .route("/api/v1/automation/catalog", get(catalog))
        .route("/api/v1/alerts/summary", get(alert_summary))
        .route("/api/v1/devices/scan", post(scan))
        .route("/api/v1/edge/discovery", post(web::edge::inventory::mobile))
        .route("/api/v1/devices/add", post(device_add))
        .route("/api/v1/event-feed", get(event_feed))
        .route("/api/v1/event-queue", get(event_queue).post(queue_add))
        .route("/api/v1/zigbee/refresh", post(zigbee_refresh))
        .route("/api/v1/esphome/discover", post(esphome_discover))
        .route("/api/v1/esphome/add", post(esphome_add))
        .route("/api/v1/alerts/save", post(alert_save))
        .route("/api/v1/alerts/toggle", post(alert_toggle))
        .route("/api/v1/alerts/remove", post(alert_remove))
        .route("/api/v1/alerts/ack", post(alert_ack))
        .route("/api/v1/compound-alerts/save", post(compound_save))
        .route("/api/v1/compound-alerts/toggle", post(compound_toggle))
        .route("/api/v1/compound-alerts/remove", post(compound_remove))
        .route("/api/v1/scenario-preview/save", post(scenario_save))
        .route("/api/v1/scenario-preview/remove", post(scenario_remove))
        .route("/api/v1/scenario-preview/test", post(scenario_test))
        .route("/api/v1/action-schedules/save", post(schedule_save))
        .route("/api/v1/action-schedules/remove", post(schedule_remove))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mobile_mutation_checks_request_marker_then_bearer() {
        let app = Arc::new(crate::http::tests::read_only_app());
        let mut headers = HeaderMap::new();
        for (marker, status) in [
            (None, StatusCode::FORBIDDEN),
            (Some("0"), StatusCode::FORBIDDEN),
            (Some("1"), StatusCode::UNAUTHORIZED),
        ] {
            if let Some(value) = marker {
                headers.insert("x-tuya-request", HeaderValue::from_static(value));
            }
            let result = mutate(app.clone(), headers.clone(), true, |_, _, _| {
                panic!("unauthenticated mutation ran")
            })
            .await;
            assert!(matches!(result,Err(ApiError(code,_)) if code==status));
        }
    }

    #[test]
    fn mobile_schedule_edits_rely_on_persisted_physical_flag() -> Result<()> {
        let db = Connection::open_in_memory()?;
        assert!(schedule_safe(&db, None).is_ok());
        assert!(matches!(
            schedule_safe(&db, Some(1)),
            Err(ApiError(StatusCode::FORBIDDEN, _))
        ));
        db.execute_batch(r#"CREATE TABLE obsidian_schedules(id INTEGER PRIMARY KEY,definition TEXT,enabled INTEGER,physical INTEGER,revision INTEGER,last_day TEXT,last_ts INTEGER);
            CREATE TABLE obsidian_schedule_runs(id INTEGER PRIMARY KEY,rule_id INTEGER,ts INTEGER,name TEXT,status TEXT,physical INTEGER);
            INSERT INTO obsidian_schedules VALUES(1,'{"physical":false}',0,1,1,NULL,NULL),(2,'{}',1,0,1,NULL,NULL);"#)?;
        assert!(matches!(
            schedule_safe(&db, Some(1)),
            Err(ApiError(StatusCode::FORBIDDEN, _))
        ));
        assert!(schedule_safe(&db, Some(2)).is_ok());
        db.execute(
            "UPDATE obsidian_schedules SET definition='invalid' WHERE id=2",
            [],
        )?;
        assert!(matches!(
            schedule_safe(&db, Some(2)),
            Err(ApiError(StatusCode::INTERNAL_SERVER_ERROR, _))
        ));
        Ok(())
    }
}
