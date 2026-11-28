"""Read-only telemetry history. Never adds overlapping meter totals."""
import time,math,logging,json
from datetime import datetime,timezone
from . import db,profiles,registry,device_labels

INTERVAL=300
MAX_GAP=900
RETENTION=400*86400
PERIODS={"day":(86400,300),"month":(30*86400,10800),"year":(365*86400,86400)}
KINDS={"three_phase_meter","metering_breaker","smart_meter"}
UNITS={"V","A","W","kWh","Hz","°C"}
log=logging.getLogger("uvicorn.error")

def rows():
    with db.connect() as c:
        data=[dict(r) for r in c.execute("SELECT id,name,model,category,product,connection,checked_at,dps FROM devices")]
    labels=device_labels.all_labels()
    for r in data:
        r["dps"]=registry.cached(r)
        p=profiles.describe(r)
        if p["kind"] in KINDS:
            r["name"]=device_labels.named("wifi:"+r["id"],r["name"],labels)
            yield r,p

def source(kind):
    return "19" if kind=="metering_breaker" else "1"

def method(kind):
    return "power_estimate" if kind=="metering_breaker" else "counter_delta"

def specs(p):
    kind=p["kind"]
    mapping=profiles.METERS if kind=="metering_breaker" else profiles.KWS_METERS if kind=="three_phase_meter" else profiles.SYS_METERS
    result={dp:{"id":dp,"label":label,"unit":unit} for dp,(label,unit,_) in mapping.items() if unit in UNITS}
    if kind=="smart_meter":
        for dp,label,unit in [("6.voltage","Напряжение","V"),("6.current","Ток","A"),("6.power","Мощность","W")]:
            result[dp]={"id":dp,"label":label,"unit":unit}
    result["usage"]={"id":"usage","label":"Расход (оценка по мощности)" if method(kind)=="power_estimate" else "Расход (разница счётчика)","unit":"kWh"}
    return result

def catalog():
    devices=[]
    with db.connect() as c:
        for r,p in rows():
            known={x[0] for x in c.execute("SELECT DISTINCT metric FROM energy_samples WHERE device_id=?",(r["id"],))}
            current={m["dp"] for m in p["metrics"]}
            metrics=[{**m,"has_data":m["id"] in known,"available_now":m["id"] in current}
                     for m in specs(p).values() if m["id"] in known or m["id"] in current or m["id"]=="usage"]
            devices.append({"id":r["id"],"name":r["name"],"model":r["model"],"kind":p["kind"],"method":method(p["kind"]),"metrics":metrics})
    return {"devices":sorted(devices,key=lambda d:(d["kind"]!="three_phase_meter",d["name"])),"interval":INTERVAL,"retention_days":400}

def finite(v):
    return type(v) in (int,float) and math.isfinite(v)

def store(c,did,kind,ts,metrics):
    valid={m["dp"]:float(m["value"]) for m in metrics if m.get("unit") in UNITS and finite(m.get("value"))}
    if not valid:return 0
    latest=c.execute("SELECT MAX(ts) FROM energy_samples WHERE device_id=?",(did,)).fetchone()[0]
    if latest is not None and ts-latest<INTERVAL-30:return 0
    dp=source(kind)
    if dp in valid:
        previous=c.execute("SELECT ts,value FROM energy_samples WHERE device_id=? AND metric=? AND ts<? ORDER BY ts DESC LIMIT 1",(did,dp,ts)).fetchone()
        if previous:
            dt=ts-previous[0];before=previous[1];after=valid[dp]
            if 0<dt<=MAX_GAP and before>=0 and after>=0:
                delta=(before+after)*dt/7200000 if method(kind)=="power_estimate" else after-before
                if delta>=0 and finite(delta):
                    c.execute("INSERT OR IGNORE INTO energy_samples(device_id,metric,ts,value,span_s) VALUES(?,?,?,?,?)",(did,"usage",ts,delta,dt))
    c.executemany("INSERT OR IGNORE INTO energy_samples(device_id,metric,ts,value) VALUES(?,?,?,?)",[(did,k,ts,v) for k,v in valid.items()])
    return len(valid)

def sample():
    captured=0
    now=int(time.time())
    prepared=[]
    for r,p in rows():
        if not p["fresh"]:continue
        try:ts=int(datetime.fromisoformat(r["checked_at"]).replace(tzinfo=timezone.utc).timestamp())
        except (ValueError,TypeError):continue
        if not 0<=now-ts<=90:continue
        metrics=p["metrics"]
        if p["kind"]=="smart_meter":
            phase=registry.phase_status({**r,"dps":json.dumps(r["dps"])})
            if not phase or phase["age_seconds"]>10:
                metrics=[m for m in metrics if not m["dp"].startswith("6.")]
        prepared.append((r["id"],p["kind"],ts,metrics))
    with db.connect() as c:
        for args in prepared:captured+=store(c,*args)
    return captured

def worker(stop):
    prune_at=0
    while not stop.is_set():
        try:
            sample()
            if time.monotonic()>=prune_at:
                with db.connect() as c:c.execute("DELETE FROM energy_samples WHERE ts<?",(int(time.time())-RETENTION,))
                prune_at=time.monotonic()+86400
        except Exception as e:log.warning("Energy collection error: %s",type(e).__name__)
        if stop.wait(INTERVAL):return

def history(did,metric,period):
    if period not in PERIODS:raise ValueError("Неизвестный период")
    device=next(((r,p) for r,p in rows() if r["id"]==did),None)
    if not device:raise ValueError("Счётчик не найден")
    r,p=device
    spec=specs(p).get(metric)
    if not spec:raise ValueError("Неизвестный показатель")
    duration,bucket=PERIODS[period];end=int(time.time());start=end-duration
    params=(did,metric,start,end,metric,start)
    where="device_id=? AND metric=? AND ts>=? AND ts<=? AND (?!='usage' OR ts-span_s>=?)"
    with db.connect() as c:
        summary=dict(c.execute("SELECT COUNT(*) AS count,MIN(value) AS min,MAX(value) AS max,AVG(value) AS average,SUM(value) AS total,COALESCE(SUM(span_s),0) AS covered_seconds,MIN(ts) AS first_ts,MAX(ts) AS last_ts FROM energy_samples WHERE "+where,params).fetchone())
        last=c.execute("SELECT value FROM energy_samples WHERE "+where+" ORDER BY ts DESC LIMIT 1",params).fetchone()
        agg="SUM" if metric=="usage" else "AVG"
        points=[dict(x) for x in c.execute("SELECT (ts / ?) * ? AS bucket,"+agg+"(value) AS value,COUNT(*) AS count FROM energy_samples WHERE "+where+" GROUP BY bucket ORDER BY bucket",(bucket,bucket,*params))]
    summary["last"]=last[0] if last else None
    if metric!="usage":summary["total"]=None
    return {"device":{"id":did,"name":r["name"],"method":method(p["kind"])},
            "metric":spec,"period":period,"start":start,"end":end,"bucket":bucket,"summary":summary,"points":points}

# Calendar consumption, separate device rows; no total of overlapping circuits.
def consumption(now=None):
    from zoneinfo import ZoneInfo
    from datetime import timedelta
    tz=ZoneInfo("Europe/Kyiv")
    end=int(time.time()) if now is None else int(now)
    local=datetime.fromtimestamp(end,tz)
    starts={"today":local.replace(hour=0,minute=0,second=0,microsecond=0),
            "month":local.replace(day=1,hour=0,minute=0,second=0,microsecond=0),
            "year":local.replace(month=1,day=1,hour=0,minute=0,second=0,microsecond=0)}
    result=[]
    with db.connect() as c:
        for r,p in rows():
            totals={}
            for k,t in starts.items():
                start=int(t.timestamp())
                # Only fully observed intervals. No invented values or allocation across boundaries.
                x=c.execute("""SELECT SUM(value),COALESCE(SUM(span_s),0),COUNT(*) FROM energy_samples
                    WHERE device_id=? AND metric='usage' AND ts>=? AND ts<=? AND ts-span_s>=?""",(r["id"],start,end,start)).fetchone()
                totals[k]={"kwh":x[0],"covered_seconds":x[1],"count":x[2],"elapsed_seconds":end-start}
            result.append({"id":r["id"],"name":r["name"],"kind":p["kind"],"method":method(p["kind"]),"periods":totals})
    return {"timezone":"Europe/Kyiv","devices":sorted(result,key=lambda d:(d["kind"]!="three_phase_meter",d["name"]))}
