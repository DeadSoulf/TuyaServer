//! Meter topology, common-coverage balance and manual cumulative readings.
use super::settings::{bad, conflict, mutate};
use super::*;
use rusqlite::params;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Topology {
    root_id: Option<String>,
    parents: BTreeMap<String, String>,
    revision: i64,
}
fn config(c: &Connection, p: &Policy) -> std::result::Result<Value, ApiError> {
    let row: Option<(Option<String>, String, i64, i64)> = c
        .query_row(
            "SELECT root_id,parents,revision,effective_from FROM energy_topology WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(internal)?;
    let (root, raw, rev, stamp) = match row {
        Some((a, b, c, d)) => (a, b, c, Some(d)),
        None => (None, "{}".into(), 0, None),
    };
    let parents: BTreeMap<String, String> = serde_json::from_str(&raw).map_err(internal)?;
    let mut meters = inventory::rows(&inventory::energy(c, p)?["devices"])?.to_vec();
    for m in &mut meters {
        m.as_object_mut()
            .ok_or_else(|| internal("invalid meter"))?
            .remove("metrics");
    }
    Ok(
        json!({"root_id":root,"parents":parents,"revision":rev,"effective_from":stamp,"devices":meters}),
    )
}
fn valid(ids: &BTreeSet<&str>, root: Option<&str>, parents: &BTreeMap<String, String>) -> bool {
    if root.is_some_and(|r| !ids.contains(r))
        || root.is_none() && !parents.is_empty()
        || parents.len() > 200
    {
        return false;
    }
    for (child, parent) in parents {
        if !ids.contains(child.as_str())
            || !ids.contains(parent.as_str())
            || Some(child.as_str()) == root
        {
            return false;
        }
        let mut seen = BTreeSet::new();
        let mut n = child.as_str();
        while Some(n) != root {
            if !seen.insert(n) {
                return false;
            }
            let Some(p) = parents.get(n) else {
                return false;
            };
            n = p;
        }
    }
    true
}
fn admin_read(
    app: Shared,
    h: HeaderMap,
    f: impl FnOnce(&Connection, &Policy) -> ApiResult + Send + 'static,
) -> impl std::future::Future<Output = ApiResult> {
    work(app, move |app, db| {
        let tx = db.connection().unchecked_transaction().map_err(internal)?;
        let u = principal(app, &tx, &h)?.ok_or_else(unauth)?;
        if u.role != "admin" {
            return Err(denied());
        }
        let p = Policy::load(&tx, &u.username).map_err(internal)?;
        let v = f(&tx, &p)?;
        tx.commit().map_err(internal)?;
        Ok(v)
    })
}
async fn topology(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    admin_read(app, h, |c, p| Ok(Json(config(c, p)?))).await
}
async fn topology_save(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<Topology>,
) -> ApiResult {
    mutate(app,h,true,move|_,c,u|{
        let p=Policy::load(c,&u.username).map_err(internal)?;let old=config(c,&p)?;
        let ids=inventory::rows(&old["devices"])?.iter().filter_map(|v|v["id"].as_str()).collect();
        if !valid(&ids,b.root_id.as_deref(),&b.parents)||b.revision<0{return Err(bad())}
        if old["revision"]!=b.revision{return Err(conflict())}
        if old["root_id"]!=json!(b.root_id)||old["parents"]!=json!(b.parents){
            let rev=b.revision.checked_add(1).ok_or_else(bad)?;
            c.execute("INSERT INTO energy_topology(id,root_id,parents,revision,effective_from) VALUES(1,?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET root_id=excluded.root_id,parents=excluded.parents,revision=excluded.revision,effective_from=excluded.effective_from",params![b.root_id,serde_json::to_string(&b.parents).map_err(internal)?,rev,jiff::Timestamp::now().as_second()]).map_err(internal)?;
        }
        Ok(Json(config(c,&p)?))
    }).await
}
type Interval = (i64, i64, f64);
fn series(c: &Connection, id: &str, start: i64, end: i64) -> Result<Vec<Interval>> {
    let mut q=c.prepare("SELECT ts-span_s,ts,value FROM energy_samples WHERE device_id=?1 AND metric='usage' AND ts>=?2 AND ts<=?3 AND ts-span_s>=?2 AND span_s>0 ORDER BY ts")?;
    let rows = q.query_map(params![id, start, end], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, f64>(2)?,
        ))
    })?;
    let mut out = vec![];
    let mut cursor = start;
    for row in rows {
        let (a, b, v) = row?;
        if a < cursor || b <= a || !v.is_finite() || v < 0. {
            continue;
        }
        out.push((a, b, v));
        cursor = b;
    }
    Ok(out)
}
fn common(s: &[Vec<Interval>]) -> Value {
    if s.is_empty() || s.iter().any(Vec::is_empty) {
        return Value::Null;
    }
    let mut pos = vec![0; s.len()];
    let mut sum = vec![0.; s.len()];
    let mut seconds = 0i64;
    while pos.iter().zip(s).all(|(i, v)| *i < v.len()) {
        let rows: Vec<_> = s.iter().zip(&pos).map(|(v, i)| v[*i]).collect();
        let a = rows.iter().map(|r| r.0).max().unwrap();
        let b = rows.iter().map(|r| r.1).min().unwrap();
        if b > a {
            seconds += b - a;
            for (i, r) in rows.iter().enumerate() {
                sum[i] += r.2 * (b - a) as f64 / (r.1 - r.0) as f64;
            }
        }
        for (i, r) in rows.iter().enumerate() {
            if r.1 == b {
                pos[i] += 1
            }
        }
    }
    if seconds == 0 || sum.iter().any(|v| !v.is_finite()) {
        return Value::Null;
    }
    let children: f64 = sum[1..].iter().sum();
    json!({"covered_seconds":seconds,"parent_kwh":sum[0],"children_kwh":children,"remaining_kwh":sum[0]-children})
}
#[derive(Deserialize)]
struct Period {
    period: Option<String>,
}
async fn balance(State(app): State<Shared>, h: HeaderMap, Query(q): Query<Period>) -> ApiResult {
    admin_read(app,h,move|c,p|{
        let period=q.period.as_deref().unwrap_or("today");let idx=match period{"today"=>0,"month"=>1,"year"=>2,_=>return Err(bad())};
        let end=jiff::Timestamp::now().as_second();let zone=crate::automation::timezone(c).map_err(internal)?;
        let s=config(c,p)?;let start=mobile::boundaries(&zone,end).map_err(internal)?[idx].max(s["effective_from"].as_i64().unwrap_or(end));
        let parents:BTreeMap<String,String>=serde_json::from_value(s["parents"].clone()).map_err(internal)?;
        let ids=inventory::rows(&s["devices"])?.iter().filter_map(|v|v["id"].as_str()).collect();
        let good=valid(&ids,s["root_id"].as_str(),&parents);
        let mut rows=vec![];
        if good{
            let mut kids:BTreeMap<&str,Vec<&str>>=BTreeMap::new();
            for (child,parent) in &parents{kids.entry(parent).or_default().push(child)}
            for (parent,children)in kids{
                let mut data=vec![];
                for id in std::iter::once(parent).chain(children.iter().copied()){data.push(series(c,id,start,end).map_err(internal)?)}
                rows.push(json!({"id":parent,"children":children,"balance":common(&data)}));
            }
        }
        Ok(Json(json!({"revision":s["revision"],"period":period,"start":start,"end":end,"valid":good,"rows":rows})))
    }).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Outdoor {
    local_time: String,
    timezone: Option<String>,
    phase_a: f64,
    phase_b: f64,
    phase_c: f64,
    #[serde(default)]
    note: String,
    reading_id: Option<i64>,
}
fn local_stamp(t: &str, zone: &str, now: i64) -> Result<i64> {
    if t.len() != 16 || t.as_bytes()[10] != b'T' {
        anyhow::bail!("invalid local time")
    }
    let civil: jiff::civil::DateTime = t.parse()?;
    let tz = jiff::tz::TimeZone::get(zone)?;
    let ts = tz
        .to_ambiguous_zoned_datetime(civil)
        .unambiguous()?
        .timestamp()
        .as_second();
    if ts <= 0 || ts > now {
        anyhow::bail!("future or invalid time")
    }
    Ok(ts)
}
async fn outdoor_save(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(b): Json<Outdoor>,
) -> ApiResult {
    mutate(app,h,true,move|_,c,u|{
        let now=jiff::Timestamp::now().as_second();let zone=crate::automation::timezone(c).map_err(internal)?;
        if b.timezone.as_deref().is_some_and(|z|z!=zone)||b.note.chars().count()>200||b.note.chars().any(char::is_control)||b.reading_id.is_some_and(|n|n<=0){return Err(bad())}
        let mut v=[b.phase_a,b.phase_b,b.phase_c];
        if v.iter().any(|x|!x.is_finite()||!(0. ..=1e12).contains(x)){return Err(bad())}
        for x in &mut v{*x=(*x*1000.).round()/1000.}
        let total=(v.iter().sum::<f64>()*1000.).round()/1000.;
        let ts=local_stamp(&b.local_time,&zone,now).map_err(|_|bad())?;
        let exclude=b.reading_id.unwrap_or(-1);
        let root=if let Some(id)=b.reading_id{
            c.query_row("SELECT root_id FROM outdoor_readings WHERE id=?1",[id],|r|r.get::<_,String>(0)).optional().map_err(internal)?.ok_or_else(bad)?
        }else{
            let p=Policy::load(c,&u.username).map_err(internal)?;let s=config(c,&p)?;
            let meters=inventory::rows(&s["devices"])?;
            s["root_id"].as_str().filter(|id|meters.iter().any(|d|d["id"]==*id)).ok_or_else(bad)?.to_owned()
        };
        if c.query_row("SELECT EXISTS(SELECT 1 FROM outdoor_readings WHERE ts=?1 AND id!=?2)",params![ts,exclude],|r|r.get::<_,bool>(0)).map_err(internal)?{return Err(conflict())}
        for (field,x) in ["kwh","phase_a","phase_b","phase_c"].into_iter().zip([total,v[0],v[1],v[2]]){
            let prev:Option<f64>=c.query_row(&format!("SELECT {field} FROM outdoor_readings WHERE ts<?1 AND id!=?2 AND {field} IS NOT NULL ORDER BY ts DESC LIMIT 1"),params![ts,exclude],|r|r.get(0)).optional().map_err(internal)?;
            let after:Option<f64>=c.query_row(&format!("SELECT {field} FROM outdoor_readings WHERE ts>?1 AND id!=?2 AND {field} IS NOT NULL ORDER BY ts LIMIT 1"),params![ts,exclude],|r|r.get(0)).optional().map_err(internal)?;
            if prev.is_some_and(|p|x<p)||after.is_some_and(|p|x>p){return Err(bad())}
        }
        if b.reading_id.is_some(){c.execute("UPDATE outdoor_readings SET ts=?1,kwh=?2,note=?3,phase_a=?4,phase_b=?5,phase_c=?6 WHERE id=?7",params![ts,total,b.note.trim(),v[0],v[1],v[2],exclude]).map_err(internal)?;}
        else{c.execute("INSERT INTO outdoor_readings(ts,kwh,root_id,note,created_at,phase_a,phase_b,phase_c) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",params![ts,total,root,b.note.trim(),now,v[0],v[1],v[2]]).map_err(internal)?;}
        Ok(Json(json!({"ok":true})))
    }).await
}
fn reading_time(row: &Value) -> Result<i64> {
    row["ts"]
        .as_i64()
        .ok_or_else(|| anyhow::anyhow!("invalid reading timestamp"))
}
fn compare(
    c: &Connection,
    a: &Value,
    b: &Value,
    field: &str,
    metric: Option<&str>,
) -> Result<Value> {
    let start = reading_time(a)?;
    let end = reading_time(b)?;
    let duration = end
        .checked_sub(start)
        .ok_or_else(|| anyhow::anyhow!("reading interval overflow"))?;
    let outdoor = a[field]
        .as_f64()
        .zip(b[field].as_f64())
        .map(|(a, b)| ((b - a) * 1000.).round() / 1000.);
    let mut r = json!({"start":start,"end":end,"outdoor_kwh":outdoor,"internal_kwh":null,"difference_kwh":null,"difference_percent":null,"covered_seconds":0,"duration_seconds":duration,"status":"no_data","estimated":false});
    if a["root_id"] != b["root_id"] {
        r["status"] = json!("root_changed");
        return Ok(r);
    }
    let Some(outdoor) = outdoor else {
        r["status"] = json!("missing_phase");
        return Ok(r);
    };
    if duration <= 0 || outdoor < 0. {
        r["status"] = json!("invalid");
        return Ok(r);
    }
    let id = b["root_id"].as_str().unwrap_or("");
    let mut data = vec![];
    if let Some(m) = metric {
        let mut q=c.prepare("SELECT ts,value FROM energy_samples WHERE device_id=?1 AND metric=?2 AND ts>=?3 AND ts<=?4 ORDER BY ts")?;
        let mut prior: Option<(i64, f64)> = None;
        for row in q.query_map(
            params![id, m, start.saturating_sub(900), end.saturating_add(900)],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)),
        )? {
            let (t, v) = row?;
            if let Some((s, w)) = prior {
                if (1..=900).contains(&t.saturating_sub(s))
                    && v.is_finite()
                    && w.is_finite()
                    && v >= w
                    && w >= 0.
                {
                    data.push((s, t, v - w));
                }
            }
            prior = Some((t, v));
        }
    } else {
        let mut q=c.prepare("SELECT ts-span_s,ts,value FROM energy_samples WHERE device_id=?1 AND metric='usage' AND ts>?2 AND ts-span_s<?3 AND span_s>0 AND ts<=?3+900 ORDER BY ts")?;
        for row in q.query_map(params![id, start, end], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })? {
            data.push(row?);
        }
    }
    let (mut total, mut covered, mut cursor, mut estimated) = (0., 0i64, start, false);
    for (a, b, v) in data {
        if !v.is_finite() || v < 0. || b <= a {
            continue;
        }
        let lo = a.max(start).max(cursor);
        let hi = b.min(end);
        if hi <= lo {
            continue;
        }
        let span = b
            .checked_sub(a)
            .ok_or_else(|| anyhow::anyhow!("sample interval overflow"))?;
        total += v * (hi - lo) as f64 / span as f64;
        covered += hi - lo;
        cursor = hi;
        estimated |= hi - lo != span;
    }
    r["covered_seconds"] = json!(covered);
    r["estimated"] = json!(estimated);
    if covered > 0 && total.is_finite() {
        r["internal_kwh"] = json!((total * 1e6).round() / 1e6);
        r["status"] = json!(if covered == duration {
            "complete"
        } else {
            "partial"
        });
        if covered == duration {
            r["difference_kwh"] = json!(((outdoor - total) * 1e6).round() / 1e6);
            if outdoor > 0. {
                r["difference_percent"] =
                    json!(((outdoor - total) / outdoor * 100000.).round() / 1000.);
            }
        }
    }
    Ok(r)
}
async fn outdoor(State(app): State<Shared>, h: HeaderMap) -> ApiResult {
    admin_read(app,h,|c,p|{
        let s=config(c,p)?;let zone=crate::automation::timezone(c).map_err(internal)?;let tz=jiff::tz::TimeZone::get(&zone).map_err(internal)?;
        let fmt=|ts:i64|->Result<String>{let dt=jiff::Timestamp::from_second(ts)?.to_zoned_datetime(tz.clone());Ok(format!("{:04}-{:02}-{:02}T{:02}:{:02}",dt.year(),dt.month(),dt.day(),dt.hour(),dt.minute()))};
        let meters=inventory::rows(&s["devices"])?;
        let mut q=c.prepare("SELECT id,ts,kwh,root_id,note,created_at,phase_a,phase_b,phase_c FROM outdoor_readings ORDER BY ts DESC LIMIT 101").map_err(internal)?;
        let rows=q.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"ts":r.get::<_,i64>(1)?,"kwh":r.get::<_,f64>(2)?,"root_id":r.get::<_,String>(3)?,"note":r.get::<_,String>(4)?,"created_at":r.get::<_,i64>(5)?,"phase_a":r.get::<_,Option<f64>>(6)?,"phase_b":r.get::<_,Option<f64>>(7)?,"phase_c":r.get::<_,Option<f64>>(8)?}))).map_err(internal)?.collect::<rusqlite::Result<Vec<_>>>().map_err(internal)?;
        let mut out=vec![];
        for (i,b)in rows.iter().take(100).enumerate(){
            let mut b=b.clone();let meter=meters.iter().find(|m|m["id"]==b["root_id"]);b["root_name"]=json!(meter.and_then(|m|m["name"].as_str()).unwrap_or("Недоступный ввод"));b["local_time"]=json!(fmt(reading_time(&b).map_err(internal)?).map_err(internal)?);
            let mut phases=json!({});if let Some(a)=rows.get(i+1){b["comparison"]=compare(c,a,&b,"kwh",None).map_err(internal)?;
                if meter.is_some_and(|m|m["method"]=="power_estimate"){b["comparison"]["estimated"]=json!(true)}
                if meter.is_some_and(|m|m["kind"]=="three_phase_meter"){for (label,field,m)in [("A","phase_a","102"),("B","phase_b","104"),("C","phase_c","105")]{phases[label]=compare(c,a,&b,field,Some(m)).map_err(internal)?}}
            }else{b["comparison"]=Value::Null}
            b["phase_comparison"]=phases;out.push(b);
        }
        let root_name=meters.iter().find(|m|m["id"]==s["root_id"]).map(|m|m["name"].clone());
        Ok(Json(json!({"root_id":s["root_id"],"root_name":root_name,"timezone":zone,"local_now":fmt(jiff::Timestamp::now().as_second()).map_err(internal)?,"readings":out,"has_more":rows.len()>100})))
    }).await
}
pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/energy/topology", get(topology).post(topology_save))
        .route("/api/energy/balance", get(balance))
        .route("/api/energy/outdoor", get(outdoor).post(outdoor_save))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_readings_and_inventory_are_not_empty_data() -> Result<()> {
        let db = Connection::open_in_memory()?;
        for pair in [
            (json!({}), json!({"ts":1})),
            (json!({"ts":1}), json!({"ts":"2"})),
            (json!({"ts":i64::MIN}), json!({"ts":i64::MAX})),
        ] {
            assert!(compare(&db, &pair.0, &pair.1, "kwh", None).is_err());
        }
        assert!(inventory::rows(&Value::Null).is_err());
        assert!(inventory::rows(&json!([])).is_ok());
        Ok(())
    }
    #[test]
    fn tree_and_shared_time() {
        let ids = BTreeSet::from(["a", "b", "c"]);
        let mut p = BTreeMap::from([("b".into(), "a".into()), ("c".into(), "b".into())]);
        assert!(valid(&ids, Some("a"), &p));
        p.insert("b".into(), "c".into());
        assert!(!valid(&ids, Some("a"), &p));
        let v = common(&[vec![(0, 100, 10.)], vec![(25, 75, 2.)]]);
        assert_eq!(v["covered_seconds"], 50);
        assert_eq!(v["remaining_kwh"], 3.);
        assert!(common(&[vec![(0, 100, 10.)], vec![(101, 200, 2.)]]).is_null());
        assert!(local_stamp("2026-10-25T03:30", "Europe/Kyiv", i64::MAX).is_err());
        assert!(local_stamp("2026-03-29T03:30", "Europe/Kyiv", i64::MAX).is_err());
    }
}
