//! Simulation-only scenarios and local notification evaluation. Never sends a device command.
use anyhow::{bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
pub(crate) const INTERVAL: i64 = 30;
fn events() -> Value {
    json!({"click":"Одиночное нажатие","double_click":"Двойное нажатие","long_press":"Длительное нажатие"})
}
fn actions() -> Value {
    json!({"on":"Включить","off":"Выключить","toggle":"Переключить"})
}
pub(crate) fn scenario_catalog(c: &Connection) -> Result<Value> {
    let mut q=c.prepare("SELECT n.gateway_id,n.cid,COALESCE(NULLIF(l.alias,''),NULLIF(n.name,''),n.cid),n.category,n.product FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id LEFT JOIN device_labels l ON l.source='zigbee:'||n.gateway_id||'/'||n.cid WHERE d.category='wg2' ORDER BY n.cid")?;
    let mut rows = q.query([])?;
    let (mut sources, mut targets) = (vec![], vec![]);
    while let Some(r) = rows.next()? {
        let (g, n, name, cat, prod): (String, String, String, String, String) = (
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            r.get::<_, Option<String>>(4)?.unwrap_or_default(),
        );
        let id = format!("{g}/{n}");
        match (cat.as_str(), prod.as_str()) {
            ("wxkg", "tzvbimpq") => {
                sources.push(json!({"id":id,"name":name,"buttons":2,"verified_events":false}))
            }
            ("wxkg", "sj7jbgks") => {
                sources.push(json!({"id":id,"name":name,"buttons":3,"verified_events":false}))
            }
            ("kg", "LnAjU2Xj3hTvIHQ1") => targets.push(json!({"id":id,"name":name})),
            _ => {}
        }
    }
    Ok(
        json!({"sources":sources,"targets":targets,"events":events(),"actions":actions(),"mode":"simulation_only","request_id_supported":true,"queue_supported":true}),
    )
}
pub(crate) fn scenario_listing(c: &Connection) -> Result<Value> {
    let mut q =
        c.prepare("SELECT id,name,trigger_json,actions_json FROM scenario_drafts ORDER BY id")?;
    let mut scenarios = vec![];
    for r in q.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })? {
        let (i, n, t, a) = r?;
        scenarios.push(json!({"id":i,"name":n,"trigger":serde_json::from_str::<Value>(&t)?,"actions":serde_json::from_str::<Value>(&a)?}));
    }
    let mut q = c.prepare(
        "SELECT id,ts,scenario_id,name,result_json FROM scenario_tests ORDER BY id DESC LIMIT 100",
    )?;
    let mut tests = vec![];
    for r in q.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })? {
        let (i, t, s, n, v) = r?;
        tests.push(json!({"id":i,"ts":t,"scenario_id":s,"name":n,"result":serde_json::from_str::<Value>(&v)?}));
    }
    Ok(json!({"scenarios":scenarios,"tests":tests,"mode":"simulation_only"}))
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Trigger {
    source: String,
    button: u64,
    event: String,
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Action {
    target: String,
    action: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Scenario {
    scenario_id: Option<i64>,
    name: String,
    trigger: Trigger,
    actions: Vec<Action>,
}
fn validate_scenario(
    c: &Connection,
    name: &str,
    t: &Trigger,
    a: &[Action],
) -> Result<(Value, Vec<Value>)> {
    let cat = scenario_catalog(c)?;
    let src = cat["sources"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("invalid scenario sources"))?
        .iter()
        .find(|v| v["id"] == t.source)
        .ok_or_else(|| anyhow::anyhow!("unknown trigger"))?;
    if name.trim().is_empty()
        || name.chars().count() > 100
        || name.chars().any(char::is_control)
        || t.button < 1
        || t.button > src["buttons"].as_u64().unwrap_or(0)
        || events().get(&t.event).is_none()
        || a.is_empty()
        || a.len() > 20
    {
        bail!("invalid scenario")
    }
    let mut seen = BTreeSet::new();
    let targets = cat["targets"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("invalid scenario targets"))?;
    let labels = actions();
    let mut planned = Vec::with_capacity(a.len());
    for action in a {
        let label = labels
            .get(&action.action)
            .ok_or_else(|| anyhow::anyhow!("invalid target or action"))?;
        let target = targets
            .iter()
            .find(|v| v["id"] == action.target)
            .ok_or_else(|| anyhow::anyhow!("invalid target or action"))?;
        if !seen.insert(&action.target) {
            bail!("invalid target or action")
        }
        planned.push(json!({"name":target["name"],"label":label}));
    }
    Ok((src.clone(), planned))
}
pub(crate) fn scenario_save(c: &Connection, s: Scenario) -> Result<Value> {
    validate_scenario(c, &s.name, &s.trigger, &s.actions)?;
    let t = serde_json::to_string(&s.trigger)?;
    let a = serde_json::to_string(&s.actions)?;
    let id = if let Some(id) = s.scenario_id {
        if c.execute(
            "UPDATE scenario_drafts SET name=?2,trigger_json=?3,actions_json=?4 WHERE id=?1",
            params![id, s.name.trim(), t, a],
        )? != 1
        {
            bail!("scenario not found")
        }
        id
    } else {
        if c.query_row("SELECT count(*) FROM scenario_drafts", [], |r| {
            r.get::<_, i64>(0)
        })? >= 100
        {
            bail!("scenario limit")
        }
        c.execute(
            "INSERT INTO scenario_drafts(name,trigger_json,actions_json) VALUES(?1,?2,?3)",
            params![s.name.trim(), t, a],
        )?;
        c.last_insert_rowid()
    };
    Ok(json!({"ok":true,"id":id}))
}
pub(crate) fn scenario_remove(c: &Connection, id: i64) -> Result<Value> {
    if c.execute("DELETE FROM scenario_drafts WHERE id=?1", [id])? != 1 {
        bail!("scenario not found")
    }
    Ok(json!({"ok":true}))
}
pub(crate) fn simulate(
    c: &Connection,
    id: i64,
    button: u64,
    event: &str,
    now: i64,
) -> Result<Value> {
    let (n, t, a): (String, String, String) = c.query_row(
        "SELECT name,trigger_json,actions_json FROM scenario_drafts WHERE id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let t: Trigger = serde_json::from_str(&t)?;
    let a: Vec<Action> = serde_json::from_str(&a)?;
    let (src, mut planned) = validate_scenario(c, &n, &t, &a)?;
    if button < 1 || button > src["buttons"].as_u64().unwrap_or(0) || events().get(event).is_none()
    {
        bail!("invalid test event")
    }
    let matched = button == t.button && event == t.event;
    if !matched {
        planned.clear();
    }
    let result = json!({"mode":"simulation_only","matched":matched,"source":src["name"],"button":button,"event":events()[event],"planned":planned,"commands_sent":0});
    c.execute(
        "INSERT INTO scenario_tests(ts,scenario_id,name,result_json) VALUES(?1,?2,?3,?4)",
        params![now, id, n, serde_json::to_string(&result)?],
    )?;
    c.execute(
        "DELETE FROM scenario_tests WHERE id<(SELECT MAX(id)-999 FROM scenario_tests)",
        [],
    )?;
    Ok(result)
}
pub(crate) fn has_simulation_request(c: &Connection, key: &str) -> Result<bool> {
    let exists: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='scenario_simulation_requests' AND type='table')",
        [], |r| r.get(0),
    )?;
    if !exists { return Ok(false); }
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM scenario_simulation_requests WHERE request_id=?1)",
        [key], |r| r.get(0),
    )?)
}
/// Optional idempotency key for explicit simulation requests from either UI.
/// The caller owns the enclosing immediate transaction. A conflicting reuse is
/// rejected and the bounded ledger is never silently pruned or reused.
pub(crate) fn simulate_once(
    c: &Connection,
    id: i64,
    button: u64,
    event: &str,
    now: i64,
    request_id: Option<&str>,
) -> Result<Value> {
    let Some(key) = request_id else {
        return simulate_verified(c, id, button, event, now).map(|(result, _)| result);
    };
    if key.len() != 36
        || !key.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit() && !b.is_ascii_uppercase()
            }
        })
    {
        bail!("invalid simulation request id")
    }
    c.execute_batch("CREATE TABLE IF NOT EXISTS scenario_simulation_requests(request_id TEXT PRIMARY KEY,scenario_id INTEGER NOT NULL,button INTEGER NOT NULL,event TEXT NOT NULL,result_json TEXT NOT NULL) WITHOUT ROWID")?;
    let previous:Option<(i64,i64,String,String)>=c.query_row("SELECT scenario_id,button,event,result_json FROM scenario_simulation_requests WHERE request_id=?1",[key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
    if let Some((prior_id, prior_button, prior_event, result)) = previous {
        if (prior_id, prior_button, prior_event.as_str()) != (id, i64::try_from(button)?, event) {
            bail!("simulation request conflict")
        }
        return Ok(serde_json::from_str(&result)?);
    }
    if crate::event_queue::has_request(c, key)? {
        bail!("request id already used by queued simulation")
    }
    if c.query_row(
        "SELECT count(*) FROM scenario_simulation_requests",
        [],
        |r| r.get::<_, i64>(0),
    )? >= 10000
    {
        bail!("simulation request ledger full")
    }
    let (result, audit_id) = simulate_verified(c, id, button, event, now)?;
    let button = i64::try_from(button)?;
    let serialized = result.to_string();
    if c.execute(
        "INSERT INTO scenario_simulation_requests VALUES(?1,?2,?3,?4,?5)",
        params![key, id, button, event, serialized],
    )? != 1 {
        bail!("simulation request was not recorded");
    }
    let recorded: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM scenario_simulation_requests
         WHERE request_id=?1 AND scenario_id=?2 AND button=?3 AND event=?4 AND result_json=?5)",
        params![key, id, button, event, serialized],
        |r| r.get(0),
    )?;
    if !recorded || !simulation_audit_exists(c, audit_id, id, now, &serialized)? {
        bail!("simulation request or audit did not persist");
    }
    Ok(result)
}

/// The Web/mobile entry points already hold the immediate transaction.
/// Do not return a successful simulation when an audit write was suppressed.
fn simulate_verified(
    c: &Connection,
    id: i64,
    button: u64,
    event: &str,
    now: i64,
) -> Result<(Value, i64)> {
    let previous: i64 = c.query_row("SELECT COALESCE(MAX(id),0) FROM scenario_tests", [], |r| r.get(0))?;
    let result = simulate(c, id, button, event, now)?;
    let audit_id = c.last_insert_rowid();
    if audit_id <= previous || !simulation_audit_exists(c, audit_id, id, now, &result.to_string())? {
        bail!("simulation audit was not recorded");
    }
    Ok((result, audit_id))
}

fn simulation_audit_exists(c: &Connection, audit_id: i64, id: i64, now: i64, result: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM scenario_tests
         WHERE id=?1 AND scenario_id=?2 AND ts=?3 AND result_json=?4)",
        params![audit_id, id, now, result],
        |r| r.get(0),
    )?)
}
pub(crate) fn timezone(c: &Connection) -> Result<String> {
    Ok(
        c.query_row("SELECT name FROM system_timezone WHERE id=1", [], |r| {
            r.get(0)
        })
        .optional()?
        .unwrap_or_else(|| "UTC".into()),
    )
}
pub(crate) fn timezone_save(c: &Connection, zone: &str, now: i64) -> Result<Value> {
    if zone.len() > 128
        || !(zone == "UTC"
            || zone.contains('/') && !zone.starts_with("posix/") && !zone.starts_with("right/"))
    {
        bail!("invalid timezone")
    }
    let old = timezone(c)?;
    let ts = jiff::Timestamp::from_second(now)?;
    let day = |z: &str| -> Result<String> {
        Ok(ts
            .to_zoned_datetime(jiff::tz::TimeZone::get(z)?)
            .date()
            .to_string())
    };
    let a = day(&old)?;
    let b = day(zone)?;
    c.execute(
        "UPDATE alert_rules SET last_day=max(last_day,?1) WHERE kind='daily' AND last_day=?2",
        params![b, a],
    )?;
    c.execute(
        "INSERT INTO system_timezone VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET name=excluded.name",
        [zone],
    )?;
    Ok(json!({"timezone":zone}))
}
/// Fixed query of typed table columns; no credentials or raw DP included.
fn rows(c: &Connection, sql: &str) -> Result<Vec<Value>> {
    let mut q = c.prepare(sql)?;
    let cols = q.column_names().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut result = vec![];
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let mut obj = serde_json::Map::new();
        for (i, k) in cols.iter().enumerate() {
            use rusqlite::types::ValueRef;
            let v = match r.get_ref(i)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(n) => json!(n),
                ValueRef::Real(n) => json!(n),
                ValueRef::Text(t) => json!(std::str::from_utf8(t)?),
                ValueRef::Blob(_) => bail!("unexpected blob"),
            };
            obj.insert(k.clone(), v);
        }
        result.push(Value::Object(obj));
    }
    Ok(result)
}
/// Small shared read-only summary. Missing/stale data is never a normal state.
pub(crate) fn alert_summary(c: &Connection) -> Result<Value> {
    let (rules,active,unknown):(i64,i64,i64)=c.query_row("SELECT count(*),COALESCE(sum(state='active'),0),COALESCE(sum(state IN ('unknown','waiting','pending')),0) FROM alert_rules WHERE enabled=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    let (unread, latest): (i64, i64) = c.query_row(
        "SELECT count(*),coalesce(max(id),0) FROM alert_events WHERE acknowledged=0",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (cr, ca, cu): (i64, i64, i64) = if compound_exists(c)? {
        c.query_row("SELECT count(*),COALESCE(sum(state='active'),0),COALESCE(sum(state IN ('unknown','waiting','pending')),0) FROM compound_alert_rules WHERE enabled=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?
    } else {
        (0, 0, 0)
    };
    Ok(
        json!({"enabled_rules":rules+cr,"active_rules":active+ca,"unknown_or_pending":unknown+cu,"unread":unread,"latest_unread_id":latest,"smoke_water_verified":false}),
    )
}
pub(crate) fn alert_listing(c: &Connection) -> Result<Value> {
    Ok(
        json!({"rules":rows(c,"SELECT * FROM alert_rules ORDER BY id")?,"events":rows(c,"SELECT * FROM alert_events ORDER BY id DESC LIMIT 100")?,"unread":c.query_row("SELECT count(*) FROM alert_events WHERE acknowledged=0",[],|r|r.get::<_,i64>(0))?,"interval":INTERVAL,"timezone":timezone(c)?}),
    )
}
/// Local known meter/climate values only. Snapshot preview cannot claim live freshness.
pub(crate) fn alert_catalog(c: &Connection, now: i64, live: bool) -> Result<Vec<Value>> {
    alert_catalog_since(c, now, live, 0)
}
pub(crate) fn alert_catalog_since(
    c: &Connection,
    now: i64,
    live: bool,
    since: i64,
) -> Result<Vec<Value>> {
    let mut out = vec![];
    let mut add = |source: &str,
                   name: &str,
                   metric: &str,
                   label: &str,
                   unit: &str,
                   value: Option<f64>| {
        out.push(json!({"source":source,"name":name,"metric":metric,"label":label,"unit":unit,"value":if live{value}else{None}}))
    };
    let mut q=c.prepare("SELECT id,name,COALESCE(model,''),COALESCE(product,''),dps,connection='online' AND unixepoch(checked_at) BETWEEN max(?2,?1-90) AND ?1 FROM devices")?;
    let mut r = q.query([now, since])?;
    while let Some(row) = r.next()? {
        let (id, name, model, product, raw, fresh): (
            String,
            String,
            String,
            String,
            Option<String>,
            Option<bool>,
        ) = (
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
        );
        let spec: &[(&str, &str, &str, f64)] = match (model.as_str(), product.as_str()) {
            ("TO-Q-SY1-JWT", "jdj6ccklup7btq3a") => &[
                ("18", "Ток", "A", 1000.),
                ("19", "Мощность", "W", 10.),
                ("20", "Напряжение", "V", 10.),
            ],
            ("KWS-306WF", "rw34oa0bvgg3arsh") => &[
                ("135", "Мощность", "W", 1.),
                ("125", "Напряжение A", "V", 100.),
                ("126", "Ток A", "A", 1000.),
                ("127", "Мощность A", "W", 1.),
                ("128", "Напряжение B", "V", 100.),
                ("129", "Ток B", "A", 1000.),
                ("130", "Мощность B", "W", 1.),
                ("131", "Напряжение C", "V", 100.),
                ("132", "Ток C", "A", 1000.),
                ("133", "Мощность C", "W", 1.),
            ],
            ("TO-Q-SYS-JWT", "npz3qtdolailwnw3") => &[],
            _ => continue,
        };
        let source = format!("wifi:{id}");
        let fresh = fresh == Some(true);
        add(
            &source,
            &name,
            "unavailable",
            "Нет свежих локальных данных",
            "",
            Some(if fresh { 0. } else { 1. }),
        );
        let dp = raw
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .unwrap_or(Value::Null);
        for &(k, label, unit, scale) in spec {
            add(
                &source,
                &name,
                k,
                label,
                unit,
                if fresh {
                    dp[k].as_i64().filter(|n| *n >= 0).map(|n| n as f64 / scale)
                } else {
                    None
                },
            )
        }
    }
    let mut q=c.prepare("SELECT d.id,d.name,COALESCE(g.result='ok' AND unixepoch(g.checked_at) BETWEEN max(?2,?1-180) AND ?1,0) FROM devices d LEFT JOIN zigbee_gateways g ON g.gateway_id=d.id WHERE d.category='wg2'")?;
    let mut r = q.query([now, since])?;
    while let Some(row) = r.next()? {
        let (id, name, ok): (String, String, bool) = (row.get(0)?, row.get(1)?, row.get(2)?);
        add(
            &format!("wifi:{id}"),
            &name,
            "unavailable",
            "Нет свежего подтверждения шлюза",
            "",
            Some(if ok { 0. } else { 1. }),
        );
    }
    let mut q=c.prepare("SELECT n.gateway_id,n.cid,COALESCE(n.name,n.cid),n.category,n.product,n.online=1 AND g.result='ok' AND unixepoch(g.checked_at) BETWEEN max(?2,?1-180) AND ?1,n.dps,CASE WHEN n.read_result='ok' THEN unixepoch(n.read_at) END FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id LEFT JOIN zigbee_gateways g ON g.gateway_id=d.id WHERE d.category='wg2'")?;
    let mut r = q.query([now, since])?;
    while let Some(row) = r.next()? {
        let (g, n, name, cat, prod, online, raw, stamp): (
            String,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<bool>,
            Option<String>,
            Option<i64>,
        ) = (
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
            row.get(6)?,
            row.get(7)?,
        );
        let source = format!("zigbee:{g}/{n}");
        add(
            &source,
            &name,
            "unavailable",
            "Нет подтверждённой связи через шлюз",
            "",
            Some(if online == Some(true) { 0. } else { 1. }),
        );
        if cat.as_deref() != Some("wsdcg") || prod.as_deref() != Some("vtA4pDd6PLUZzXgZ") {
            continue;
        }
        let dp = raw
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .unwrap_or(Value::Null);
        let age = stamp.filter(|t| *t <= now && *t >= since).map(|t| now - t);
        for (key, metric, label, unit, lo, hi) in [
            ("103", "temperature", "Температура", "°C", -20, 60),
            ("101", "humidity", "Влажность", "%", 0, 100),
        ] {
            let v = dp[key].as_i64().filter(|x| (lo..=hi).contains(x));
            let valid = online == Some(true)
                && age.is_some_and(|a| a <= crate::poll::CLIMATE_FRESH_SECONDS)
                && v.is_some();
            add(
                &source,
                &name,
                metric,
                label,
                unit,
                if valid { v.map(|n| n as f64) } else { None },
            );
            add(
                &source,
                &name,
                &format!("{metric}_age"),
                "Возраст данных",
                "мин",
                age.map(|a| a as f64 / 60.),
            );
            add(
                &source,
                &name,
                &format!("{metric}_unavailable"),
                "Нет свежих данных",
                "",
                Some(if valid { 0. } else { 1. }),
            );
        }
    }
    out.extend(camera_catalog(c)?);
    out.extend(crate::esphome_store::alerts(c, now, live, since)?);
    Ok(out)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rule {
    rule_id: Option<i64>,
    name: String,
    kind: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    metric: String,
    #[serde(default)]
    op: String,
    threshold: Option<f64>,
    #[serde(default)]
    hold_seconds: i64,
    daily_time: Option<String>,
    enabled: bool,
}
fn minute(t: &str) -> Option<i64> {
    let b = t.as_bytes();
    if b.len() != 5 || b[2] != b':' || ![b[0], b[1], b[3], b[4]].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let h = t[..2].parse::<i64>().ok()?;
    let m = t[3..].parse::<i64>().ok()?;
    if h < 24 && m < 60 {
        Some(h * 60 + m)
    } else {
        None
    }
}
pub(crate) fn alert_save(c: &Connection, mut r: Rule, catalog: &[Value]) -> Result<Value> {
    if r.name.trim().is_empty()
        || r.name.chars().count() > 100
        || r.name.chars().any(char::is_control)
    {
        bail!("invalid rule name")
    }
    if r.kind == "daily" {
        if r.daily_time.as_deref().and_then(minute).is_none() {
            bail!("invalid time")
        }
        r.source.clear();
        r.metric.clear();
        r.op.clear();
        r.threshold = None;
        r.hold_seconds = 0;
    } else if r.kind == "threshold" {
        if !matches!(r.op.as_str(), "gt" | "lt")
            || !r.threshold.is_some_and(|v| v.is_finite() && v.abs() <= 1e9)
            || !(0..=86400).contains(&r.hold_seconds)
            || !catalog
                .iter()
                .any(|v| v["source"] == r.source && v["metric"] == r.metric)
        {
            bail!("invalid threshold")
        }
        r.daily_time = None;
    } else {
        bail!("invalid rule kind")
    }
    let values = params![
        r.name.trim(),
        r.kind,
        r.source,
        r.metric,
        r.op,
        r.threshold,
        r.hold_seconds,
        r.daily_time,
        r.enabled,
        r.rule_id
    ];
    if r.rule_id.is_some() {
        if c.execute("UPDATE alert_rules SET name=?1,kind=?2,source=?3,metric=?4,op=?5,threshold=?6,hold_seconds=?7,daily_time=?8,enabled=?9,pending_at=NULL,active=0,last_day=NULL,state='waiting',last_value=NULL,evaluated_at=NULL WHERE id=?10",values)?!=1{bail!("rule not found")}
    } else {
        if c.query_row("SELECT count(*) FROM alert_rules", [], |r| {
            r.get::<_, i64>(0)
        })? >= 100
        {
            bail!("rule limit")
        }
        c.execute("INSERT INTO alert_rules(name,kind,source,metric,op,threshold,hold_seconds,daily_time,enabled) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",params![r.name.trim(),r.kind,r.source,r.metric,r.op,r.threshold,r.hold_seconds,r.daily_time,r.enabled])?;
    }
    Ok(json!({"ok":true}))
}
pub(crate) fn alert_change(
    c: &Connection,
    op: &str,
    id: Option<i64>,
    enabled: Option<bool>,
) -> Result<Value> {
    let n=match op{
        "toggle"=>c.execute("UPDATE alert_rules SET enabled=?2,pending_at=NULL,active=0,state='waiting' WHERE id=?1",params![id,enabled.ok_or_else(||anyhow::anyhow!("missing enabled"))?])?,
        "remove"=>c.execute("DELETE FROM alert_rules WHERE id=?1",[id])?,
        "ack"=>if let Some(id)=id{c.execute("UPDATE alert_events SET acknowledged=1 WHERE id=?1",[id])?}else{c.execute("UPDATE alert_events SET acknowledged=1 WHERE acknowledged=0",[])?},
        _=>bail!("invalid operation")
    };
    if op != "ack" && n != 1 {
        bail!("rule not found")
    }
    Ok(json!({"ok":true}))
}
pub(crate) fn evaluate(c: &Connection, now: i64, values: &[Value]) -> Result<usize> {
    let tz = jiff::tz::TimeZone::get(&timezone(c)?)?;
    let z = jiff::Timestamp::from_second(now)?.to_zoned_datetime(tz);
    let day = z.date().to_string();
    let mins = z.hour() as i64 * 60 + z.minute() as i64;
    let current: BTreeMap<_, _> = values
        .iter()
        .filter_map(|v| Some(((v["source"].as_str()?, v["metric"].as_str()?), v)))
        .collect();
    let mut count = 0;
    for r in rows(c, "SELECT * FROM alert_rules WHERE enabled=1")? {
        let id = r["id"]
            .as_i64()
            .ok_or_else(|| anyhow::anyhow!("invalid rule ID"))?;
        let name = r["name"].as_str().unwrap_or("");
        let mut pending = r["pending_at"].as_i64();
        let mut active = r["active"] == 1;
        let mut last_day = r["last_day"].as_str().map(str::to_owned);
        let mut value = None;
        let mut emit = |kind: &str, msg: &str| -> Result<()> {
            count += c.execute(
                "INSERT INTO alert_events(rule_id,ts,kind,message) VALUES(?1,?2,?3,?4)",
                params![id, now, kind, format!("{name}: {msg}")],
            )?;
            Ok(())
        };
        let state = if r["kind"] == "daily" {
            if let Some(at) = r["daily_time"].as_str().and_then(minute) {
                if (0..=2).contains(&(mins - at))
                    && last_day.as_deref().is_none_or(|d| d < day.as_str())
                {
                    emit("daily", "Напоминание по расписанию")?;
                    last_day = Some(day.clone());
                }
            }
            "scheduled"
        } else if r["kind"] == "threshold" {
            let key = (
                r["source"].as_str().unwrap_or(""),
                r["metric"].as_str().unwrap_or(""),
            );
            value = current
                .get(&key)
                .and_then(|x| x["value"].as_f64())
                .filter(|v| v.is_finite());
            let threshold = r["threshold"].as_f64().filter(|v| v.is_finite());
            if let (Some(v), Some(t)) = (value, threshold) {
                let hit = match r["op"].as_str() {
                    Some("gt") => v > t,
                    Some("lt") => v < t,
                    _ => continue,
                };
                if hit {
                    if !active {
                        if pending.is_none_or(|p| p > now)
                            || r["evaluated_at"]
                                .as_i64()
                                .is_none_or(|t| t > now || now.saturating_sub(t) > 90)
                        {
                            pending = Some(now)
                        }
                        if now.saturating_sub(pending.unwrap_or(now))
                            >= r["hold_seconds"].as_i64().unwrap_or(i64::MAX)
                        {
                            emit("alert", &format!("Показатель: {v}"))?;
                            active = true;
                            pending = None
                        }
                    }
                    if active {
                        "active"
                    } else {
                        "pending"
                    }
                } else {
                    if active {
                        emit("recovery", &format!("Возврат в норму: {v}"))?
                    }
                    active = false;
                    pending = None;
                    "normal"
                }
            } else {
                pending = None;
                "unknown"
            }
        } else {
            continue;
        };
        c.execute("UPDATE alert_rules SET pending_at=?2,active=?3,last_day=?4,state=?5,last_value=?6,evaluated_at=?7 WHERE id=?1",params![id,pending,active,last_day,state,value,now])?;
    }
    c.execute(
        "DELETE FROM alert_events WHERE id<(SELECT MAX(id)-1999 FROM alert_events)",
        [],
    )?;
    Ok(count)
}
pub(crate) fn cloud_alerts(
    c: &Connection,
    vault: &crate::vault::Vault,
    path: &std::path::Path,
    now: i64,
    since: Option<i64>,
) -> Result<Vec<Value>> {
    let data = vault.read_json(path)?;
    let synced = data["checked_at"]
        .as_str()
        .and_then(|s| s.parse::<jiff::Timestamp>().ok())
        .map(|t| t.as_second());
    let live =
        since.is_some_and(|start| synced.is_some_and(|t| t >= start && t <= now && now - t <= 300));
    let mut out = vec![];
    for d in crate::cloud_cache::climate_catalog(c, vault, path, "admin")? {
        for m in d["metrics"].as_array().into_iter().flatten() {
            let id = m["id"].as_str().unwrap_or("");
            let age = m["source_ts"]
                .as_i64()
                .filter(|t| *t > 0 && *t <= now)
                .map(|t| now - t);
            let fresh = live
                && age.is_some_and(|a| a <= 1800)
                && m["current"].as_f64().is_some_and(f64::is_finite);
            for (metric, label, unit, value) in [
                (
                    id.to_owned(),
                    m["label"].clone(),
                    m["unit"].clone(),
                    if fresh {
                        m["current"].clone()
                    } else {
                        Value::Null
                    },
                ),
                (
                    format!("{id}_age"),
                    json!("Возраст данных"),
                    json!("мин"),
                    if live {
                        json!(age.map(|a| a as f64 / 60.))
                    } else {
                        Value::Null
                    },
                ),
                (
                    format!("{id}_unavailable"),
                    json!("Нет свежих данных"),
                    json!(""),
                    if since.is_some() {
                        json!(if fresh { 0. } else { 1. })
                    } else {
                        Value::Null
                    },
                ),
            ] {
                out.push(json!({"source":d["id"],"name":d["name"],"metric":metric,"label":label,"unit":unit,"value":value}));
            }
        }
    }
    Ok(out)
}

/* Compound notification rules. No transport, control permissions or commands. */
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Clause {
    source: String,
    metric: String,
    op: String,
    threshold: f64,
    hysteresis: f64,
}
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Compound {
    rule_id: Option<i64>,
    name: String,
    logic: String,
    conditions: Vec<Clause>,
    hold_seconds: i64,
    enabled: bool,
}
fn compound_exists(c: &Connection) -> Result<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compound_alert_rules')",[],|r|r.get(0))?)
}
fn compound_schema(c: &Connection) -> Result<()> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS compound_alert_rules(id INTEGER PRIMARY KEY AUTOINCREMENT,name TEXT NOT NULL,definition TEXT NOT NULL,enabled INTEGER NOT NULL,pending_at INTEGER,active INTEGER NOT NULL DEFAULT 0,state TEXT NOT NULL DEFAULT 'waiting',evaluated_at INTEGER); CREATE TABLE IF NOT EXISTS compound_alert_events(id INTEGER PRIMARY KEY AUTOINCREMENT,rule_id INTEGER NOT NULL,ts INTEGER NOT NULL,name TEXT NOT NULL,kind TEXT NOT NULL,message TEXT NOT NULL)")?;
    Ok(())
}
fn compound_valid(r: &Compound, catalog: &[Value]) -> bool {
    let mut seen = BTreeSet::new();
    !r.name.trim().is_empty()
        && r.name.chars().count() <= 100
        && !r.name.chars().any(char::is_control)
        && matches!(r.logic.as_str(), "and" | "or")
        && (1..=8).contains(&r.conditions.len())
        && (0..=86400).contains(&r.hold_seconds)
        && r.conditions.iter().all(|q| {
            matches!(q.op.as_str(), "gt" | "lt")
                && q.threshold.is_finite()
                && q.threshold.abs() <= 1e9
                && q.hysteresis.is_finite()
                && (0. ..=1e9).contains(&q.hysteresis)
                && seen.insert((&q.source, &q.metric))
                && catalog
                    .iter()
                    .any(|v| v["source"] == q.source && v["metric"] == q.metric)
        })
}
pub(crate) fn compound_listing(c: &Connection) -> Result<Value> {
    if !compound_exists(c)? {
        return Ok(json!({"rules":[],"events":[],"mode":"notification_only"}));
    }
    let mut rules = vec![];
    for mut r in rows(c, "SELECT * FROM compound_alert_rules ORDER BY id")? {
        let definition: Compound = serde_json::from_str(r["definition"].as_str().unwrap_or(""))?;
        r.as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("invalid rule row"))?
            .remove("definition");
        r["logic"] = json!(definition.logic);
        r["conditions"] = json!(definition.conditions);
        r["hold_seconds"] = json!(definition.hold_seconds);
        rules.push(r);
    }
    Ok(
        json!({"rules":rules,"events":rows(c,"SELECT * FROM compound_alert_events ORDER BY id DESC LIMIT 100")?,"mode":"notification_only"}),
    )
}
pub(crate) fn compound_save(c: &Connection, r: Compound, catalog: &[Value]) -> Result<Value> {
    if !compound_valid(&r, catalog) {
        bail!("invalid compound rule")
    }
    compound_schema(c)?;
    let definition = serde_json::to_string(&r)?;
    let id = if let Some(id) = r.rule_id {
        if c.execute("UPDATE compound_alert_rules SET name=?2,definition=?3,enabled=?4,pending_at=NULL,active=0,state='waiting',evaluated_at=NULL WHERE id=?1",params![id,r.name.trim(),definition,r.enabled])?!=1{bail!("unknown rule")}
        id
    } else {
        if c.query_row("SELECT count(*) FROM compound_alert_rules", [], |row| {
            row.get::<_, i64>(0)
        })? >= 100
        {
            bail!("rule limit")
        }
        c.execute(
            "INSERT INTO compound_alert_rules(name,definition,enabled) VALUES(?1,?2,?3)",
            params![r.name.trim(), definition, r.enabled],
        )?;
        c.last_insert_rowid()
    };
    Ok(json!({"id":id,"ok":true}))
}
pub(crate) fn compound_change(c: &Connection, id: i64, enabled: Option<bool>) -> Result<Value> {
    if !compound_exists(c)? {
        bail!("unknown rule")
    }
    let n = if let Some(v) = enabled {
        c.execute("UPDATE compound_alert_rules SET enabled=?2,pending_at=NULL,active=0,state='waiting',evaluated_at=NULL WHERE id=?1",params![id,v])?
    } else {
        c.execute("DELETE FROM compound_alert_rules WHERE id=?1", [id])?
    };
    if n != 1 {
        bail!("unknown rule")
    }
    Ok(json!({"ok":true}))
}
// Conservative three-valued logic: unknown never by itself activates a rule.
// Hysteresis applies only while the complete rule is active.
fn compound_hit(r: &Compound, active: bool, values: &[Value]) -> Option<bool> {
    if r.conditions.is_empty() || !matches!(r.logic.as_str(), "and" | "or") {
        return None;
    }
    let mut unknown = false;
    for q in &r.conditions {
        let v = values
            .iter()
            .find(|x| x["source"] == q.source && x["metric"] == q.metric)
            .and_then(|x| x["value"].as_f64())
            .filter(|v| v.is_finite());
        let Some(v) = v else {
            unknown = true;
            continue;
        };
        let h = if active { q.hysteresis } else { 0. };
        let hit = match q.op.as_str() {
            "gt" => v > q.threshold - h,
            "lt" => v < q.threshold + h,
            _ => return None,
        };
        if r.logic == "and" && !hit {
            return Some(false);
        }
        if r.logic == "or" && hit {
            return Some(true);
        }
    }
    if unknown {
        None
    } else {
        Some(r.logic == "and")
    }
}
pub(crate) fn compound_test(c: &Connection, id: i64, values: &[Value], now: i64) -> Result<Value> {
    if !compound_exists(c)? {
        bail!("unknown rule")
    }
    let (name, raw): (String, String) = c.query_row(
        "SELECT name,definition FROM compound_alert_rules WHERE id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let r: Compound = serde_json::from_str(&raw)?;
    let hit = compound_hit(&r, false, values);
    let state = match hit {
        Some(true) => "matched",
        Some(false) => "not_matched",
        None => "unknown",
    };
    c.execute("INSERT INTO compound_alert_events(rule_id,ts,name,kind,message) VALUES(?1,?2,?3,'test',?4)",params![id,now,name,state])?;
    compound_prune(c)?;
    Ok(json!({"state":state,"matched":hit,"commands_sent":0}))
}
fn compound_prune(c: &Connection) -> Result<()> {
    c.execute("DELETE FROM compound_alert_events WHERE id<(SELECT max(id)-1999 FROM compound_alert_events)",[])?;
    Ok(())
}
pub(crate) fn compound_evaluate(c: &Connection, now: i64, values: &[Value]) -> Result<usize> {
    if !compound_exists(c)? {
        return Ok(0);
    }
    let mut count = 0;
    for r in rows(
        c,
        "SELECT * FROM compound_alert_rules WHERE enabled=1 ORDER BY id",
    )? {
        let id = r["id"]
            .as_i64()
            .ok_or_else(|| anyhow::anyhow!("invalid id"))?;
        let rule: Compound = serde_json::from_str(r["definition"].as_str().unwrap_or(""))?;
        let name = r["name"].as_str().unwrap_or("");
        let mut active = r["active"] == 1;
        let mut pending = r["pending_at"].as_i64();
        if r["evaluated_at"]
            .as_i64()
            .is_none_or(|t| t > now || now.saturating_sub(t) > 90)
        {
            pending = None;
        }
        let state = match compound_hit(&rule, active, values) {
            Some(true) => {
                if !active {
                    if pending.is_none_or(|t| t > now) {
                        pending = Some(now)
                    }
                    if now.saturating_sub(pending.unwrap_or(now)) >= rule.hold_seconds {
                        count+=c.execute("INSERT INTO compound_alert_events(rule_id,ts,name,kind,message) VALUES(?1,?2,?3,'alert','Условия выполнены')",params![id,now,name])?;
                        active = true;
                        pending = None;
                    }
                }
                if active {
                    "active"
                } else {
                    "pending"
                }
            }
            Some(false) => {
                if active {
                    count+=c.execute("INSERT INTO compound_alert_events(rule_id,ts,name,kind,message) VALUES(?1,?2,?3,'recovery','Условия больше не выполнены')",params![id,now,name])?;
                }
                active = false;
                pending = None;
                "normal"
            }
            None => {
                pending = None;
                "unknown"
            }
        };
        c.execute("UPDATE compound_alert_rules SET pending_at=?2,active=?3,state=?4,evaluated_at=?5 WHERE id=?1",params![id,pending,active,state,now])?;
    }
    compound_prune(c)?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_device_emulator_buttons_alerts_and_replays() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("schema22.sql")).unwrap();
        c.execute("INSERT INTO devices(id,name,protocol,category) VALUES('fixture','emulated hub','3.5','wg2')",[]).unwrap();
        for (cid, cat, prod) in [
            ("two", "wxkg", "tzvbimpq"),
            ("three", "wxkg", "sj7jbgks"),
            ("relay", "kg", "LnAjU2Xj3hTvIHQ1"),
            ("water", "sj", "rzeSU2h9uoklxEwq"),
            ("smoke", "ywbj", "up3pngle"),
        ] {
            c.execute("INSERT INTO zigbee_nodes(gateway_id,cid,name,category,product) VALUES('fixture',?1,?1,?2,?3)",params![cid,cat,prod]).unwrap();
        }
        let mut sequence = 0;
        let mut total = 0;
        for (cid, buttons) in [("two", 2), ("three", 3)] {
            for button in 1..=buttons {
                for event in ["click", "double_click", "long_press"] {
                    let id=scenario_save(&c,serde_json::from_value(json!({"scenario_id":null,"name":"emulator","trigger":{"source":format!("fixture/{cid}"),"button":button,"event":event},"actions":[{"target":"fixture/relay","action":"on"}]})).unwrap()).unwrap()["id"].as_i64().unwrap();
                    sequence += 1;
                    let key = format!("00000000-0000-4000-8000-{sequence:012x}");
                    let result = simulate_once(&c, id, button, event, 1000, Some(&key)).unwrap();
                    assert_eq!(result["matched"], true);
                    assert_eq!(result["commands_sent"], 0);
                    assert_eq!(
                        simulate_once(&c, id, button, event, 1001, Some(&key)).unwrap(),
                        result
                    );
                    assert!(simulate_once(&c, id, button, "invalid", 1002, Some(&key)).is_err());
                    total += 1;
                }
            }
        }
        assert_eq!(total, 15);
        assert_eq!(
            c.query_row("SELECT count(*) FROM scenario_tests", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            15
        );
        // Only this in-memory emulator defines synthetic alarm values; the
        // production catalog still has no smoke/water alarm mapping.
        let real = alert_catalog_since(&c, 1000, true, 0).unwrap();
        assert!(!real.iter().any(|m| m["metric"] == "fixture_alarm"));
        for source in ["fixture:smoke", "fixture:water"] {
            let samples =
                |v: Option<f64>| vec![json!({"source":source,"metric":"fixture_alarm","value":v})];
            let rule:Rule=serde_json::from_value(json!({"rule_id":null,"name":source,"kind":"threshold","source":source,"metric":"fixture_alarm","op":"gt","threshold":0.5,"hold_seconds":0,"daily_time":null,"enabled":true})).unwrap();
            alert_save(&c, rule, &samples(None)).unwrap();
            assert_eq!(evaluate(&c, 1000, &samples(Some(0.))).unwrap(), 0);
            assert_eq!(evaluate(&c, 1030, &samples(Some(1.))).unwrap(), 1);
            assert_eq!(evaluate(&c, 1060, &samples(Some(1.))).unwrap(), 0);
            assert_eq!(evaluate(&c, 1090, &samples(None)).unwrap(), 0);
            assert_eq!(evaluate(&c, 1120, &samples(Some(1.))).unwrap(), 0);
            assert_eq!(evaluate(&c, 1150, &samples(Some(0.))).unwrap(), 1);
        }
        assert_eq!(
            c.query_row("SELECT count(*) FROM alert_events", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            4
        );
    }
    #[test]
    fn simulation_requires_persisted_audit_and_idempotency_record() {
        let mut c=Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("schema22.sql")).unwrap();
        c.execute("INSERT INTO devices(id,name,protocol,category) VALUES('fixture','hub','3.5','wg2')",[]).unwrap();
        c.execute("INSERT INTO zigbee_nodes(gateway_id,cid,name,category,product) VALUES('fixture','remote','remote','wxkg','tzvbimpq'),('fixture','relay','relay','kg','LnAjU2Xj3hTvIHQ1')",[]).unwrap();
        let id=scenario_save(&c,serde_json::from_value(json!({"scenario_id":null,"name":"fixture","trigger":{"source":"fixture/remote","button":1,"event":"click"},"actions":[{"target":"fixture/relay","action":"on"}]})).unwrap()).unwrap()["id"].as_i64().unwrap();
        let key="00000000-0000-4000-8000-000000000001";
        let next="00000000-0000-4000-8000-000000000002";
        let original=simulate_once(&c,id,1,"click",100,Some(key)).unwrap();
        for trigger in [
            "CREATE TRIGGER broken BEFORE INSERT ON scenario_tests BEGIN SELECT RAISE(IGNORE); END",
            "CREATE TRIGGER broken BEFORE INSERT ON scenario_simulation_requests BEGIN SELECT RAISE(IGNORE); END",
            "CREATE TRIGGER broken AFTER INSERT ON scenario_simulation_requests BEGIN UPDATE scenario_simulation_requests SET result_json='{}' WHERE request_id=NEW.request_id; END",
            "CREATE TRIGGER broken AFTER INSERT ON scenario_simulation_requests BEGIN DELETE FROM scenario_tests WHERE id=(SELECT MAX(id) FROM scenario_tests); END"
        ] {
            c.execute_batch(trigger).unwrap();
            {
                let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
                assert!(simulate_once(&tx,id,1,"click",100,Some(next)).is_err());
                tx.rollback().unwrap();
            }
            assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),1);
            assert_eq!(c.query_row("SELECT count(*) FROM scenario_simulation_requests",[],|r|r.get::<_,i64>(0)).unwrap(),1);
            assert_eq!(simulate_once(&c,id,1,"click",101,Some(key)).unwrap(),original);
            c.execute_batch("DROP TRIGGER broken").unwrap();
        }
        c.execute_batch("CREATE TRIGGER broken BEFORE INSERT ON scenario_tests BEGIN SELECT RAISE(IGNORE); END").unwrap();
        assert!(simulate_once(&c,id,1,"click",100,None).is_err());
        c.execute_batch("DROP TRIGGER broken").unwrap();
        assert_eq!(simulate_once(&c,id,1,"click",100,Some(next)).unwrap()["commands_sent"],0);
        assert_eq!(c.query_row("SELECT count(*) FROM scenario_tests",[],|r|r.get::<_,i64>(0)).unwrap(),2);
    }

    #[test]
    fn compound_logic_hold_hysteresis_and_unknown() {
        let c = Connection::open_in_memory().unwrap();
        let clause = |metric: &str| Clause {
            source: "wifi:m".into(),
            metric: metric.into(),
            op: "gt".into(),
            threshold: 10.,
            hysteresis: 2.,
        };
        let values = |a: Option<f64>, b: Option<f64>| {
            vec![
                json!({"source":"wifi:m","metric":"a","value":a}),
                json!({"source":"wifi:m","metric":"b","value":b}),
            ]
        };
        let mut rule = Compound {
            rule_id: None,
            name: "Test".into(),
            logic: "and".into(),
            conditions: vec![clause("a"), clause("b")],
            hold_seconds: 60,
            enabled: true,
        };
        assert!(compound_valid(&rule, &values(None, None)));
        assert_eq!(compound_hit(&rule, false, &values(Some(12.), None)), None);
        assert_eq!(
            compound_hit(&rule, false, &values(Some(8.), None)),
            Some(false)
        );
        rule.logic = "or".into();
        assert_eq!(
            compound_hit(&rule, false, &values(Some(12.), None)),
            Some(true)
        );
        assert_eq!(compound_hit(&rule, false, &values(Some(8.), None)), None);
        rule.logic = "and".into();
        assert_eq!(compound_listing(&c).unwrap()["rules"], json!([]));
        let id = compound_save(&c, rule, &values(None, None)).unwrap()["id"]
            .as_i64()
            .unwrap();
        assert_eq!(
            compound_evaluate(&c, 100, &values(Some(12.), Some(12.))).unwrap(),
            0
        );
        assert_eq!(
            compound_evaluate(&c, 130, &values(Some(12.), None)).unwrap(),
            0
        );
        assert_eq!(
            compound_evaluate(&c, 160, &values(Some(12.), Some(12.))).unwrap(),
            0
        );
        assert_eq!(
            compound_evaluate(&c, 190, &values(Some(12.), Some(12.))).unwrap(),
            0
        );
        assert_eq!(
            compound_evaluate(&c, 220, &values(Some(12.), Some(12.))).unwrap(),
            1
        );
        assert_eq!(
            compound_evaluate(&c, 250, &values(Some(9.), Some(9.))).unwrap(),
            0
        );
        assert_eq!(
            compound_evaluate(&c, 280, &values(Some(8.), Some(9.))).unwrap(),
            1
        );
        assert_eq!(
            compound_test(&c, id, &values(None, None), 290).unwrap()["commands_sent"],
            0
        );
        assert_eq!(
            compound_listing(&c).unwrap()["events"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        compound_change(&c, id, Some(false)).unwrap();
        assert_eq!(
            compound_evaluate(&c, 320, &values(Some(12.), Some(12.))).unwrap(),
            0
        );
        compound_change(&c, id, None).unwrap();
        assert_eq!(compound_listing(&c).unwrap()["rules"], json!([]));
    }

    #[test]
    fn climate_alerts_expire_at_same_boundary_as_ui() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("schema22.sql")).unwrap();
        c.execute(
            "INSERT INTO devices(id,name,protocol,category) VALUES('g','hub','3.4','wg2')",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO zigbee_gateways VALUES('g',datetime(9990,'unixepoch'),'ok')",
            [],
        )
        .unwrap();
        c.execute("INSERT INTO zigbee_nodes(gateway_id,cid,name,category,product,online,read_at,read_result,dps) VALUES('g','n','climate','wsdcg','vtA4pDd6PLUZzXgZ',1,datetime(9040,'unixepoch'),'ok',?1)",[r#"{"103":23,"101":45}"#]).unwrap();
        let v = alert_catalog_since(&c, 10000, true, 9000).unwrap();
        let value = |m: &str| v.iter().find(|x| x["metric"] == m).unwrap()["value"].clone();
        assert_eq!(value("temperature"), 23.0);
        assert_eq!(value("temperature_unavailable"), 0.0);
        let v = alert_catalog_since(&c, 10001, true, 9000).unwrap();
        let value = |m: &str| v.iter().find(|x| x["metric"] == m).unwrap()["value"].clone();
        assert!(value("temperature").is_null());
        assert_eq!(value("temperature_unavailable"), 1.0);
        let v = alert_catalog_since(&c, 10000, true, 9500).unwrap();
        assert!(v.iter().find(|x| x["metric"] == "temperature").unwrap()["value"].is_null());
    }
    #[test]
    fn rules_hold_unknown_recovery_and_daily_dedupe() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE system_timezone(id INTEGER PRIMARY KEY,name TEXT); CREATE TABLE alert_rules(id INTEGER PRIMARY KEY,name TEXT,kind TEXT,source TEXT,metric TEXT,op TEXT,threshold REAL,hold_seconds INTEGER,daily_time TEXT,enabled INTEGER,pending_at INTEGER,active INTEGER DEFAULT 0,last_day TEXT,state TEXT,last_value REAL,evaluated_at INTEGER); CREATE TABLE alert_events(id INTEGER PRIMARY KEY,rule_id INTEGER,ts INTEGER,kind TEXT,message TEXT,acknowledged INTEGER DEFAULT 0); INSERT INTO alert_rules VALUES(1,'test','threshold','x','temp','gt',20,30,NULL,1,NULL,0,NULL,'waiting',NULL,NULL); INSERT INTO alert_rules VALUES(2,'daily','daily','','','',NULL,0,'00:00',1,NULL,0,NULL,'waiting',NULL,NULL);").unwrap();
        let high = [json!({"source":"x","metric":"temp","value":21})];
        assert_eq!(evaluate(&c, 0, &high).unwrap(), 1);
        assert_eq!(evaluate(&c, 30, &high).unwrap(), 1);
        assert_eq!(evaluate(&c, 60, &[]).unwrap(), 0);
        assert_eq!(evaluate(&c, 90, &high).unwrap(), 0);
        assert_eq!(
            evaluate(&c, 120, &[json!({"source":"x","metric":"temp","value":19})]).unwrap(),
            1
        );
        assert_eq!(evaluate(&c, 86400, &[]).unwrap(), 1);
        assert_eq!(evaluate(&c, 86430, &[]).unwrap(), 0);
        assert_eq!(evaluate(&c, 0, &[]).unwrap(), 0); // clock rollback cannot replay daily reminder
    }
}

fn camera_catalog(c: &Connection) -> Result<Vec<Value>> {
    if !c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='camera_registry')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(vec![]);
    }
    let mut q=c.prepare("SELECT id,name FROM camera_registry WHERE archived=0 AND enabled=1 AND revision=saved_revision AND revision>0 ORDER BY id LIMIT 128")?;
    let mut out = vec![];
    for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (id, name) = row?;
        for (metric, label, unit) in [
            ("fps", "Частота кадров", "FPS"),
            ("no_frames", "Нет кадров", ""),
        ] {
            out.push(json!({"source":format!("camera:{id}"),"name":name,"metric":metric,"label":label,"unit":unit,"value":null}));
        }
    }
    Ok(out)
}

pub(crate) fn apply_camera_stats(values: &mut [Value], stats: &[Value]) {
    for item in values {
        let Some(id) = item["source"]
            .as_str()
            .and_then(|s| s.strip_prefix("camera:"))
        else {
            continue;
        };
        let fps = stats
            .iter()
            .find(|r| r["id"] == id)
            .and_then(|r| r["fps"].as_f64())
            .filter(|f| f.is_finite() && (0.0..=1000.0).contains(f));
        item["value"] = match (item["metric"].as_str(), fps) {
            (Some("fps"), Some(f)) => json!(f),
            (Some("no_frames"), Some(f)) => json!(if f == 0.0 { 1.0 } else { 0.0 }),
            _ => Value::Null,
        };
    }
}

#[test]
fn camera_alerts_only_applied_and_known() {
    let c = Connection::open_in_memory().unwrap();
    assert!(camera_catalog(&c).unwrap().is_empty());
    c.execute_batch("CREATE TABLE camera_registry(id,name,archived,enabled,revision,saved_revision);
        INSERT INTO camera_registry VALUES ('a','Entrance',0,1,2,2),('b','Pending',0,1,2,1),('c','Archived',1,1,1,1),('d','Off',0,0,1,1)").unwrap();
    let mut v = camera_catalog(&c).unwrap();
    assert_eq!(v.len(), 2);
    assert_eq!(v[0]["source"], "camera:a");
    for (fps, expected) in [
        (json!(0), json!(1.0)),
        (json!(5), json!(0.0)),
        (json!(-1), Value::Null),
        (Value::Null, Value::Null),
    ] {
        apply_camera_stats(
            &mut v,
            &[json!({"id":"b","fps":9}), json!({"id":"a","fps":fps})],
        );
        assert_eq!(v[1]["value"], expected);
    }
    apply_camera_stats(&mut v, &[]);
    assert!(v.iter().all(|x| x["value"].is_null()));
    c.execute_batch(include_str!("schema22.sql")).unwrap();
    let rule:Rule=serde_json::from_value(json!({"name":"Entrance","kind":"threshold","source":"camera:a","metric":"no_frames","op":"gt","threshold":0.5,"enabled":true})).unwrap();
    alert_save(&c, rule, &v).unwrap();
    for (time, fps, count) in [
        (1000, 0, 1),
        (1030, 0, 0),
        (1060, -1, 0),
        (1090, 0, 0),
        (1120, 5, 1),
    ] {
        apply_camera_stats(&mut v, &[json!({"id":"a","fps":fps})]);
        assert_eq!(evaluate(&c, time, &v).unwrap(), count);
    }
}
