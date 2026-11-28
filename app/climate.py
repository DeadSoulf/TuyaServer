"""Temperature/humidity history from observed values, with source timestamps."""
import math,time,logging
from datetime import datetime,timezone
from . import db,zigbee,yandex_selection,energy,yandex_oauth,device_labels

LOG=logging.getLogger("uvicorn.error")
LOCAL_INTERVAL=900
METRICS={"temperature":{"id":"temperature","label":"Температура","unit":"°C"},
         "humidity":{"id":"humidity","label":"Влажность","unit":"%"}}

def finite(v):
    return type(v) in (int,float) and math.isfinite(v)

def valid(metric,value):
    return finite(value) and ((metric=="temperature" and -100<=value<=150) or (metric=="humidity" and 0<=value<=100))

def stamp(v):
    if not finite(v) or v<=0:return None
    return int(v)

def local_stamp(v):
    try:return int(datetime.fromisoformat(v).replace(tzinfo=timezone.utc).timestamp())
    except (TypeError,ValueError,OverflowError):return None

def _sources():
    for n in zigbee.inventory()["nodes"]:
        if n["profile"]["kind"]!="climate":continue
        ms=[]
        for m in n["profile"]["metrics"]:
            k={"103":"temperature","101":"humidity"}.get(m["dp"])
            if k and valid(k,m["value"]):
                ms.append({"metric":k,"value":m["value"],"ts":local_stamp(n["read_at"]) if n["read_result"]=="ok" else None})
        yield {"id":"zigbee:"+n["gateway_id"]+"/"+n["cid"],"name":n["name"] or n["cid"],"source":"Zigbee","values":ms}
    try:a=yandex_selection.account()
    except yandex_oauth.OAuthError:return
    for n in a["devices"]:
        if not n["visible"]:continue
        ms=[]
        for v in n.get("values",[]):
            k=v.get("instance")
            if k in METRICS and v.get("type")=="devices.properties.float" and v.get("unit")=={"temperature":"unit.temperature.celsius","humidity":"unit.percent"}[k] and valid(k,v.get("value")):
                ms.append({"metric":k,"value":v["value"],"ts":stamp(v.get("last_updated"))})
        if ms or n["type"]=="devices.types.sensor.climate":
            yield {"id":"yandex:"+n["id"],"name":n["name"]+(" · "+n["room"] if n.get("room") else "")+" · "+n["id"][-6:],"source":"Яндекс","values":ms}

def sources():
    labels=device_labels.all_labels()
    for d in _sources():
        yield {**d,"name":device_labels.named(d["id"],d["name"],labels)}

def capture():
    now=int(time.time())
    data=[(d["id"],v["metric"],v["ts"],v["value"]) for d in sources() for v in d["values"] if v["ts"] is not None and now-energy.RETENTION<=v["ts"]<=now]
    with db.connect() as c:
        before=c.total_changes
        c.executemany("INSERT OR IGNORE INTO climate_samples(source_id,metric,ts,value) VALUES(?,?,?,?)",data)
        return c.total_changes-before

def catalog():
    devices=[]
    now=int(time.time())
    with db.connect() as c:
        for d in sources():
            ms=[]
            for k,m in METRICS.items():
                last=c.execute("SELECT ts,value FROM climate_samples WHERE source_id=? AND metric=? ORDER BY ts DESC LIMIT 1",(d["id"],k)).fetchone()
                current=next((v for v in d["values"] if v["metric"]==k),None)
                if current or last:
                    ms.append({**m,"has_data":bool(last),"current":current["value"] if current else None,"source_ts":current["ts"] if current else None,"age_seconds":now-current["ts"] if current and current["ts"] else None})
            devices.append({"id":d["id"],"name":d["name"],"source":d["source"],"metrics":ms})
    return {"devices":devices,"retention_days":400,"local_interval":LOCAL_INTERVAL}

def history(did,metric,period):
    if metric not in METRICS or period not in energy.PERIODS:raise ValueError("Неизвестный показатель или период")
    d=next((d for d in sources() if d["id"]==did),None)
    if not d:raise ValueError("Датчик не найден")
    duration,bucket=energy.PERIODS[period];end=int(time.time());start=end-duration
    args=(did,metric,start,end)
    where="source_id=? AND metric=? AND ts>=? AND ts<=?"
    with db.connect() as c:
        summary=dict(c.execute("SELECT COUNT(*) AS count,MIN(value) AS min,MAX(value) AS max,AVG(value) AS average,MIN(ts) AS first_ts,MAX(ts) AS last_ts FROM climate_samples WHERE "+where,args).fetchone())
        last=c.execute("SELECT value FROM climate_samples WHERE "+where+" ORDER BY ts DESC LIMIT 1",args).fetchone()
        points=[dict(x) for x in c.execute("SELECT (ts / ?) * ? AS bucket,AVG(value) AS value,COUNT(*) AS count FROM climate_samples WHERE "+where+" GROUP BY bucket ORDER BY bucket",(bucket,bucket,*args))]
    summary["last"]=last[0] if last else None
    return {"device":{"id":did,"name":d["name"]},"metric":METRICS[metric],"period":period,"start":start,"end":end,"bucket":bucket,"summary":summary,"points":points}

def worker(stop):
    due=0;prune=0
    while not stop.is_set():
        try:
            if time.monotonic()>=due:
                due=time.monotonic()+LOCAL_INTERVAL
                for n in zigbee.inventory()["nodes"]:
                    if stop.is_set():return
                    if n["profile"]["kind"]=="climate" and n["online"]==1:
                        try:zigbee.read_node(n["gateway_id"],n["cid"])
                        except Exception:pass
            capture()
            if time.monotonic()>=prune:
                with db.connect() as c:c.execute("DELETE FROM climate_samples WHERE ts<?",(int(time.time())-energy.RETENTION,))
                prune=time.monotonic()+86400
        except Exception as e:LOG.warning("Climate history error: %s",type(e).__name__)
        if stop.wait(60):return
