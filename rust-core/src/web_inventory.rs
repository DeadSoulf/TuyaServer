//! Conservative browser-compatible projections, with no secret/raw unknown DP output.
use super::{internal, ApiError};
use crate::access::Policy;
use rusqlite::Connection;
use serde_json::{json, Value};
type Result<T> = std::result::Result<T, ApiError>;
/// Invalid server projections must not be interpreted as empty inventories.
pub(super) fn rows(value: &Value) -> Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| internal("invalid inventory"))
}
fn object(raw: Option<String>) -> Value {
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}
fn decorate(v: &mut Value, source: &str, alias: String, location: String, default: String) {
    v["source_key"] = json!(source);
    v["local_alias"] = json!(alias);
    v["local_location"] = json!(location);
    v["display_name"] = json!(if alias.is_empty() { default } else { alias });
    v["display_location"] = json!(location);
}
pub(super) fn wifi_profile(
    category: &str,
    model: &str,
    product: &str,
    dp: &Value,
) -> (Value, Value, Option<&'static str>) {
    let exact=crate::device_drivers::wifi(category,model,product);
    let candidate=if exact.is_none(){crate::device_drivers::wifi_candidate(category,model,product)}else{None};
    let profile_model=candidate.map(|d|d.model).unwrap_or(model);
    let profile_category=candidate.filter(|d|category.is_empty()).map(|d|d.category).unwrap_or(category);
    let (kind, spec, relay, summary): (&str, &[(&str, &str, &str, f64)], Option<&str>, &[&str]) =
        match (profile_category, profile_model, product) {
            (_, "TO-Q-SY1-JWT", "jdj6ccklup7btq3a") => (
                "metering_breaker",
                &[
                    ("18", "Ток", "A", 1000.),
                    ("19", "Мощность", "W", 10.),
                    ("20", "Напряжение", "V", 10.),
                ],
                Some("1"),
                &["18", "19", "20"],
            ),
            (_, "TO-Q-SYS-JWT", "npz3qtdolailwnw3") => (
                "smart_meter",
                &[
                    ("1", "Всего энергии", "kWh", 100.),
                    ("32", "Частота", "Hz", 100.),
                    ("131", "Температура корпуса", "°C", 10.),
                    ("50", "Коэффициент мощности", "", 100.),
                ],
                Some("16"),
                &["1", "32", "131"],
            ),
            (_, "KWS-306WF", "rw34oa0bvgg3arsh") => (
                "three_phase_meter",
                &[
                    ("135", "Общая мощность", "W", 1.),
                    ("1", "Всего энергии", "kWh", 100.),
                    ("107", "Частота", "Hz", 1.),
                    ("125", "Напряжение A", "V", 100.),
                    ("126", "Ток A", "A", 1000.),
                    ("127", "Мощность A", "W", 1.),
                    ("128", "Напряжение B", "V", 100.),
                    ("129", "Ток B", "A", 1000.),
                    ("130", "Мощность B", "W", 1.),
                    ("131", "Напряжение C", "V", 100.),
                    ("132", "Ток C", "A", 1000.),
                    ("133", "Мощность C", "W", 1.),
                    ("101", "Коэффициент мощности", "", 100.),
                    ("102", "Энергия A", "kWh", 100.),
                    ("104", "Энергия B", "kWh", 100.),
                    ("105", "Энергия C", "kWh", 100.),
                ],
                Some("16"),
                &["135", "1", "107"],
            ),
            ("wg2", _, _) => ("gateway", &[], None, &[]),
            ("ckmkzq", "CKM-T", "mm4hdd42e4kd6oh3") => ("gate_candidate", &[], None, &[]),
            _ => ("unknown", &[], None, &[]),
        };
    let mut metrics = vec![];
    let mut public = json!({});
    let mut labels = json!({});
    for (id, label, unit, scale) in spec {
        if let Some(raw) = dp
            .get(id)
            .and_then(Value::as_i64)
            .filter(|v| *v >= 0 || kind == "smart_meter" && matches!(*id, "131" | "50"))
        {
            metrics.push(json!({"dp":id,"label":label,"unit":unit,"value":(raw as f64/scale*1000.).round()/1000.}));
            public[*id] = json!(raw);
            labels[*id] = json!(label);
        }
    }
    let relay_state = relay.and_then(|k| dp.get(k)).and_then(Value::as_bool);
    if let (Some(k), Some(v)) = (relay, relay_state) {
        public[k] = json!(v)
    }
    let control = crate::device_drivers::wifi_relay(category,model,product);
    let summary_metrics: Vec<_> = metrics
        .iter()
        .filter(|m| m["dp"].as_str().is_some_and(|k| summary.contains(&k)))
        .cloned()
        .collect();
    let profile = json!({"matched":!spec.is_empty(),"kind":kind,"fresh":false,"metrics":metrics,"summary_metrics":summary_metrics,"relay":relay_state,"source":null,"labels":labels,"note":"Снимок базы. Не является текущим состоянием оборудования.","control_profile":control.is_some(),"provisional":kind=="gate_candidate","details":[], "reference_sources":[],"driver":crate::device_drivers::descriptor(exact.or(candidate),candidate.is_some())});
    (profile, public, control)
}
fn wifi_profile_with_hint(category:&str,model:&str,product:&str,hint:Option<&str>,dp:&Value)->(Value,Value,Option<&'static str>){
    // Never override authoritative or conflicting identity. No hint is ever
    // passed to authorization; the incomplete model forces read-only mapping.
    if category.is_empty()&&model.is_empty()&&product.is_empty(){
        if let Some(h)=hint.filter(|h|crate::device_drivers::wifi_candidate("","",h).is_some()){
            let(mut profile,public,_)=wifi_profile("","",h,dp);
            profile["driver"]["identity_source"]=json!("passive_udp_hint");
            return (profile,public,None)
        }
    }
    wifi_profile(category,model,product,dp)
}
pub(in crate::http) fn wifi(c: &Connection, p: &Policy) -> Result<Value> {
    let hint=if crate::driver_hints::exists(c).map_err(internal)?{"(SELECT h.product FROM device_driver_hints h WHERE h.device_id=d.id AND h.address=d.address AND h.version=d.version)"}else{"NULL"};
    let sql=format!("SELECT d.id,d.name,d.version,d.last_seen,d.category,d.product,d.model,d.cloud_synced,d.dps,d.connection,d.checked_at,d.local_key IS NOT NULL,g.checked_at,g.result,COALESCE(l.alias,''),COALESCE(l.location,''),{hint} FROM devices d LEFT JOIN zigbee_gateways g ON g.gateway_id=d.id LEFT JOIN device_labels l ON l.source='wifi:'||d.id ORDER BY d.name");
    let mut q=c.prepare(&sql).map_err(internal)?;
    let mut rows = q.query([]).map_err(internal)?;
    let mut out = vec![];
    while let Some(r) = rows.next().map_err(internal)? {
        let id: String = r.get(0).map_err(internal)?;
        let source = format!("wifi:{id}");
        if !p.can_view(&source) {
            continue;
        }
        let name: String = r.get(1).map_err(internal)?;
        let cat: Option<String> = r.get(4).map_err(internal)?;
        let product: Option<String> = r.get(5).map_err(internal)?;
        let model: Option<String> = r.get(6).map_err(internal)?;
        let raw = object(r.get(8).map_err(internal)?);
        let hint:Option<String>=r.get(16).map_err(internal)?;
        let (profile, dp, control) = wifi_profile_with_hint(
            cat.as_deref().unwrap_or(""),
            model.as_deref().unwrap_or(""),
            product.as_deref().unwrap_or(""),
            hint.as_deref(),
            &raw,
        );
        let gateway = if cat.as_deref() == Some("wg2") {
            json!({"checked_at":r.get::<_,Option<String>>(12).map_err(internal)?,"result":r.get::<_,Option<String>>(13).map_err(internal)?})
        } else {
            Value::Null
        };
        let mut v = json!({"id":id,"name":name,"version":r.get::<_,Option<String>>(2).map_err(internal)?,"last_seen":r.get::<_,Option<String>>(3).map_err(internal)?,"category":cat,"product":product,"model":model,"cloud_synced":r.get::<_,Option<String>>(7).map_err(internal)?,"dps":dp,"connection":r.get::<_,Option<String>>(9).map_err(internal)?,"checked_at":r.get::<_,Option<String>>(10).map_err(internal)?,"has_key":r.get::<_,bool>(11).map_err(internal)?,"gateway_status":gateway,"mapping":{},"switches":[],"profile":profile,"pilot":{"eligible":control.is_some(),"permitted":false,"mode":"allowlist","dp":control}});
        // No addresses, encrypted keys, raw DP, or factory settings in the preview, even for admins.
        decorate(
            &mut v,
            &source,
            r.get(14).map_err(internal)?,
            r.get(15).map_err(internal)?,
            name,
        );
        out.push(v);
    }
    Ok(json!(out))
}
pub(super) fn zig_profile(category: &str, product: &str, dp: &Value) -> (Value, Value, bool) {
    let driver=crate::device_drivers::zigbee(category,product);
    let (kind,title)=driver.map(|d|(d.kind,d.title)).unwrap_or(("unknown","Неизвестный профиль"));
    let mut metrics = vec![];
    let mut public = json!({});
    if kind == "relay" {
        if let Some(b) = dp.get("1").and_then(Value::as_bool) {
            public["1"] = json!(b);
            metrics.push(json!({"dp":"1","label":"Реле (DP1)","value":if b{"Включено"}else{"Выключено"},"unit":""}));
        }
    }
    if kind == "climate" {
        for (id, label, unit, lo, hi) in [
            ("103", "Температура", "°C", -20, 60),
            ("101", "Влажность", "%", 0, 100),
            ("102", "Заряд батареи", "%", 0, 100),
        ] {
            if let Some(v) = dp
                .get(id)
                .and_then(Value::as_i64)
                .filter(|v| (lo..=hi).contains(v))
            {
                public[id] = json!(v);
                metrics.push(json!({"dp":id,"label":label,"unit":unit,"value":v}));
            }
        }
    }
    (
        json!({"kind":kind,"title":title,"metrics":metrics,"unmapped":[],"expected":[],"fresh":false,"note":"Снимок базы; состояние тревог не подтверждено","source":"","control":false,"details":[],"labels":{},"driver":crate::device_drivers::descriptor(driver,false)}),
        public,
        kind == "relay",
    )
}
pub(in crate::http) fn zigbee(c: &Connection, p: &Policy) -> Result<Value> {
    let mut gateways = vec![];
    let mut nodes = vec![];
    let mut q=c.prepare("SELECT d.id,d.name,d.model,g.checked_at,g.result,COALESCE(l.alias,''),COALESCE(l.location,'') FROM devices d LEFT JOIN zigbee_gateways g ON g.gateway_id=d.id LEFT JOIN device_labels l ON l.source='wifi:'||d.id WHERE d.category='wg2'").map_err(internal)?;
    let mut rows = q.query([]).map_err(internal)?;
    while let Some(r) = rows.next().map_err(internal)? {
        let id: String = r.get(0).map_err(internal)?;
        let source = format!("wifi:{id}");
        if !p.can_view(&source) {
            continue;
        }
        let name: String = r.get(1).map_err(internal)?;
        let mut v = json!({"id":id,"name":name,"model":r.get::<_,Option<String>>(2).map_err(internal)?,"checked_at":r.get::<_,Option<String>>(3).map_err(internal)?,"result":r.get::<_,Option<String>>(4).map_err(internal)?});
        decorate(
            &mut v,
            &source,
            r.get(5).map_err(internal)?,
            r.get(6).map_err(internal)?,
            name,
        );
        gateways.push(v);
    }
    let mut q=c.prepare("SELECT n.gateway_id,n.cid,n.name,n.model,n.category,n.product,n.online,n.seen_at,n.dps,n.read_at,n.read_result,g.checked_at,g.result,COALESCE(l.alias,''),COALESCE(l.location,''),COALESCE(length(d.local_key),0)>0 FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id LEFT JOIN zigbee_gateways g ON g.gateway_id=d.id LEFT JOIN device_labels l ON l.source='zigbee:'||n.gateway_id||'/'||n.cid WHERE d.category='wg2' ORDER BY COALESCE(n.name,n.cid)").map_err(internal)?;
    let mut rows = q.query([]).map_err(internal)?;
    while let Some(r) = rows.next().map_err(internal)? {
        let gw: String = r.get(0).map_err(internal)?;
        let cid: String = r.get(1).map_err(internal)?;
        let source = format!("zigbee:{gw}/{cid}");
        if !p.can_view(&source) {
            continue;
        }
        let name: Option<String> = r.get(2).map_err(internal)?;
        let cat: Option<String> = r.get(4).map_err(internal)?;
        let product: Option<String> = r.get(5).map_err(internal)?;
        let (profile, dp, relay) = zig_profile(
            cat.as_deref().unwrap_or(""),
            product.as_deref().unwrap_or(""),
            &object(r.get(8).map_err(internal)?),
        );
        let mut v = json!({"gateway_id":gw,"cid":cid,"name":name,"model":r.get::<_,Option<String>>(3).map_err(internal)?,"category":cat,"product":product,"online":r.get::<_,Option<i64>>(6).map_err(internal)?,"seen_at":r.get::<_,Option<String>>(7).map_err(internal)?,"dps":dp,"read_at":r.get::<_,Option<String>>(9).map_err(internal)?,"read_result":r.get::<_,Option<String>>(10).map_err(internal)?,"gateway_status":{"checked_at":r.get::<_,Option<String>>(11).map_err(internal)?,"result":r.get::<_,Option<String>>(12).map_err(internal)?},"profile":profile,"gateway_has_key":r.get::<_,bool>(15).map_err(internal)?,"relay_control":{"eligible":relay,"permitted":false,"dp":if relay{Some("1")}else{None}}});
        let default = name
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Узел {cid}"));
        decorate(
            &mut v,
            &source,
            r.get(13).map_err(internal)?,
            r.get(14).map_err(internal)?,
            default,
        );
        nodes.push(v);
    }
    Ok(json!({"gateways":gateways,"nodes":nodes}))
}

pub(in crate::http) fn energy(c: &Connection, p: &Policy) -> Result<Value> {
    let inventory = wifi(c, p)?;
    let mut devices = vec![];
    for d in rows(&inventory)? {
        let kind = d["profile"]["kind"].as_str().unwrap_or("");
        let keys: &[&str] = match kind {
            "metering_breaker" => &["18", "19", "20", "usage"],
            "smart_meter" => &[
                "1",
                "32",
                "131",
                "6.voltage",
                "6.current",
                "6.power",
                "usage",
            ],
            "three_phase_meter" => &[
                "135", "1", "107", "125", "126", "127", "128", "129", "130", "131", "132", "133",
                "102", "104", "105", "usage",
            ],
            _ => continue,
        };
        let id = d["id"].as_str().unwrap_or("");
        let mut metrics = vec![];
        for &k in keys {
            let known: bool = c
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM energy_samples WHERE device_id=?1 AND metric=?2)",
                    [id, k],
                    |r| r.get(0),
                )
                .map_err(internal)?;
            let current = d["profile"]["metrics"]
                .as_array()
                .is_some_and(|m| m.iter().any(|x| x["dp"] == k));
            if known || current || k == "usage" {
                let Some((label, unit)) = crate::history::energy_spec(kind, k) else {
                    continue;
                };
                metrics.push(json!({"id":k,"label":label,"unit":unit,"has_data":known,"available_now":false}));
            }
        }
        devices.push(json!({"id":id,"name":d["display_name"],"model":d["model"],"kind":kind,"method":if kind=="metering_breaker"{"power_estimate"}else{"counter_delta"},"metrics":metrics}));
    }
    devices.sort_by(|a, b| {
        (a["kind"] != "three_phase_meter", a["name"].as_str())
            .cmp(&(b["kind"] != "three_phase_meter", b["name"].as_str()))
    });
    Ok(json!({"devices":devices,"interval":300,"retention_days":400}))
}
pub(in crate::http) fn climate(c: &Connection, p: &Policy) -> Result<Value> {
    use rusqlite::OptionalExtension;
    let inventory = zigbee(c, p)?;
    let mut devices = vec![];
    for d in rows(&inventory["nodes"])? {
        if d["profile"]["kind"] != "climate" {
            continue;
        }
        let source = d["source_key"].as_str().unwrap_or("");
        let mut metrics = vec![];
        for (dp, id, label, unit) in [
            ("103", "temperature", "Температура", "°C"),
            ("101", "humidity", "Влажность", "%"),
        ] {
            let last:Option<(i64,f64)>=c.query_row("SELECT ts,value FROM climate_samples WHERE source_id=?1 AND metric=?2 ORDER BY ts DESC LIMIT 1",[source,id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(internal)?;
            // A backup is not a live controller; report no current value, even if cached DP exists.
            if last.is_some() || d["dps"].get(dp).is_some() {
                metrics.push(json!({"id":id,"label":label,"unit":unit,"has_data":last.is_some(),"current":null,"source_ts":null,"age_seconds":null}));
            }
        }
        devices.push(
            json!({"id":source,"name":d["display_name"],"source":"Zigbee","metrics":metrics}),
        );
    }
    Ok(json!({"devices":devices,"retention_days":400,"local_interval":900}))
}

#[cfg(test)]
mod installed_profile_tests {
    use super::*;
    #[test]
    fn incomplete_model_selects_read_only_candidate() {
        let (p,public,write)=wifi_profile("dlq","","jdj6ccklup7btq3a",&json!({"1":true,"18":1000,"999":"private"}));
        assert_eq!(p["driver"]["match"],"product_hint");
        assert_eq!(p["driver"]["control_eligible"],false);
        assert_eq!(p["metrics"][0]["value"],1.0);
        assert!(public["1"]==true&&public.get("999").is_none());
        assert_eq!(write,None);
    }
    #[test]
    fn registered_udp_hint_stays_read_only_and_never_replaces_metadata(){
        let raw=json!({"1":true,"18":1000,"999":"private"});
        let (p,v,write)=wifi_profile_with_hint("","","",Some("jdj6ccklup7btq3a"),&raw);
        assert_eq!(p["driver"]["identity_source"],"passive_udp_hint");
        assert_eq!(p["driver"]["control_eligible"],false);
        assert_eq!(p["driver"]["match"],"product_hint");
        assert_eq!(write,None);assert!(v.get("999").is_none());
        let(p,_,w)=wifi_profile_with_hint("dlq","TO-Q-SYS-JWT","npz3qtdolailwnw3",Some("jdj6ccklup7btq3a"),&raw);
        assert_eq!(p["driver"]["id"],"tuya.sys");assert_eq!(w,Some("16"));
        let(p,_,w)=wifi_profile_with_hint("dlq","","other",Some("jdj6ccklup7btq3a"),&raw);
        assert_eq!(p["driver"]["match"],"unknown");assert_eq!(w,None);
    }
    #[test]
    fn known_installation_models_keep_control_and_unknown_dp_bounded() {
        for (category, model, product, kind, control) in [
            (
                "dlq",
                "TO-Q-SY1-JWT",
                "jdj6ccklup7btq3a",
                "metering_breaker",
                Some("1"),
            ),
            (
                "dlq",
                "TO-Q-SYS-JWT",
                "npz3qtdolailwnw3",
                "smart_meter",
                Some("16"),
            ),
            (
                "zndb",
                "KWS-306WF",
                "rw34oa0bvgg3arsh",
                "three_phase_meter",
                None,
            ),
            ("wg2", "CYGW-ZG1", "ypzcsm4o0j7vbjz4", "gateway", None),
            (
                "ckmkzq",
                "CKM-T",
                "mm4hdd42e4kd6oh3",
                "gate_candidate",
                None,
            ),
        ] {
            let (p, public, write) = wifi_profile(
                category,
                model,
                product,
                &json!({"1":true,"16":true,"999":"private"}),
            );
            assert_eq!(p["kind"], kind);
            assert_eq!(write, control);
            assert!(public.get("999").is_none());
        }
        for (category, product, kind, control) in [
            ("kg", "LnAjU2Xj3hTvIHQ1", "relay", true),
            ("wsdcg", "vtA4pDd6PLUZzXgZ", "climate", false),
            ("sj", "rzeSU2h9uoklxEwq", "water", false),
            ("ywbj", "up3pngle", "smoke", false),
            ("wxkg", "tzvbimpq", "scene2", false),
            ("wxkg", "sj7jbgks", "scene3", false),
        ] {
            let (p, public, write) = zig_profile(
                category,
                product,
                &json!({"1":true,"101":true,"102":false,"103":23,"15":0,"999":"private"}),
            );
            assert_eq!(p["kind"], kind);
            assert_eq!(write, control);
            assert!(public.get("999").is_none());
            if matches!(kind, "water" | "smoke") {
                assert_eq!(public, json!({}));
                assert_eq!(p["metrics"], json!([]));
                assert_eq!(p["fresh"], false);
            }
        }
    }
}
