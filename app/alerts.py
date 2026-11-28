"""Local read-only rule evaluation. No device actions or external messages."""
import math,time,logging,re
from datetime import datetime
from zoneinfo import ZoneInfo
from . import db,climate,energy,zigbee,device_labels

TZ=ZoneInfo("Europe/Kyiv")
INTERVAL=30
LOG=logging.getLogger("uvicorn.error")

def catalog(now=None):
    now=int(time.time()) if now is None else now
    out=[]
    def add(source,name,metric,label,unit,value):
        out.append(dict(source=source,name=name,metric=metric,label=label,unit=unit,value=value))
    for d in climate.sources():
        for m in d["values"]:
            key=m["metric"];label=climate.METRICS[key]["label"];unit=climate.METRICS[key]["unit"]
            age=now-m["ts"] if m["ts"] is not None and m["ts"]<=now else None
            add(d["id"],d["name"],key,label,unit,m["value"] if age is not None and age<=1800 else None)
            add(d["id"],d["name"],key+"_age","Возраст: "+label,"мин",age/60 if age is not None else None)
            add(d["id"],d["name"],key+"_unavailable","Нет свежих данных: "+label,"",float(age is None or age>1800))
    for r,p in energy.rows():
        source="wifi:"+r["id"]
        add(source,r["name"],"unavailable","Нет свежих локальных данных","",float(not p["fresh"]))
        for m in p["metrics"]:
            if m["unit"] in ("W","V","A"):
                add(source,r["name"],m["dp"],m["label"],m["unit"],m["value"] if p["fresh"] else None)
    labels=device_labels.all_labels()
    z=zigbee.inventory()
    for n in z["nodes"]:
        source="zigbee:"+n["gateway_id"]+"/"+n["cid"]
        g=next((g for g in z["gateways"] if g["id"]==n["gateway_id"]),None)
        age=now-climate.local_stamp(g["checked_at"]) if g and climate.local_stamp(g["checked_at"]) is not None else None
        valid=bool(g and g["result"]=="ok" and age is not None and 0<=age<=180)
        add(source,device_labels.named(source,n["name"] or n["cid"],labels),"unavailable","Нет подтверждённой связи через шлюз","",float(not valid or n["online"]!=1))
    return out

def listing():
    with db.connect() as c:
        rules=[dict(r) for r in c.execute("SELECT * FROM alert_rules ORDER BY id")]
        events=[dict(r) for r in c.execute("SELECT * FROM alert_events ORDER BY id DESC LIMIT 100")]
        unread=c.execute("SELECT COUNT(*) FROM alert_events WHERE acknowledged=0").fetchone()[0]
    return {"rules":rules,"events":events,"unread":unread,"interval":INTERVAL,"timezone":"Europe/Kyiv"}

def validate(name,kind,source,metric,op,threshold,hold_seconds,daily_time):
    if not name.strip() or len(name)>100:raise ValueError("Укажите название правила")
    if kind=="daily":
        if not isinstance(daily_time,str) or not re.fullmatch(r"(?:[01]\d|2[0-3]):[0-5]\d",daily_time):raise ValueError("Укажите время по Киеву")
        return (name.strip(),kind,"","","",None,0,daily_time)
    if kind!="threshold":raise ValueError("Неизвестный тип правила")
    if op not in ("gt","lt") or type(threshold) not in (int,float) or not math.isfinite(threshold) or abs(threshold)>1e9:raise ValueError("Некорректное условие")
    if type(hold_seconds) is not int or not 0<=hold_seconds<=86400:raise ValueError("Некорректная задержка")
    if not any(x["source"]==source and x["metric"]==metric for x in catalog()):raise ValueError("Показатель недоступен")
    return (name.strip(),kind,source,metric,op,threshold,hold_seconds,None)

def save(rule_id,name,kind,source,metric,op,threshold,hold_seconds,daily_time,enabled):
    values=validate(name,kind,source,metric,op,threshold,hold_seconds,daily_time)
    with db.connect() as c:
        c.execute("BEGIN IMMEDIATE")
        if rule_id is None:
            if c.execute("SELECT COUNT(*) FROM alert_rules").fetchone()[0]>=100:raise ValueError("Не более 100 правил")
            c.execute("INSERT INTO alert_rules(name,kind,source,metric,op,threshold,hold_seconds,daily_time,enabled) VALUES(?,?,?,?,?,?,?,?,?)",(*values,int(enabled)))
        else:
            if c.execute("UPDATE alert_rules SET name=?,kind=?,source=?,metric=?,op=?,threshold=?,hold_seconds=?,daily_time=?,enabled=?,pending_at=NULL,active=0,last_day=NULL,state='waiting',last_value=NULL,evaluated_at=NULL WHERE id=?",(*values,int(enabled),rule_id)).rowcount!=1:raise ValueError("Правило не найдено")
    return {"ok":True}

def toggle(rule_id,enabled):
    with db.connect() as c:
        if c.execute("UPDATE alert_rules SET enabled=?,pending_at=NULL,active=0,state='waiting' WHERE id=?",(int(enabled),rule_id)).rowcount!=1:raise ValueError("Правило не найдено")
    return {"ok":True}

def remove(rule_id):
    with db.connect() as c:
        if c.execute("DELETE FROM alert_rules WHERE id=?",(rule_id,)).rowcount!=1:raise ValueError("Правило не найдено")
    return {"ok":True}

def acknowledge(event_id):
    with db.connect() as c:
        if event_id is None:c.execute("UPDATE alert_events SET acknowledged=1 WHERE acknowledged=0")
        else:c.execute("UPDATE alert_events SET acknowledged=1 WHERE id=?",(event_id,))
    return {"ok":True}

def emit(c,r,now,kind,message):
    c.execute("INSERT INTO alert_events(rule_id,ts,kind,message) VALUES(?,?,?,?)",(r["id"],now,kind,r["name"]+": "+message))

def evaluate(now=None,values=None):
    now=int(time.time()) if now is None else now
    current=values if values is not None else {(m["source"],m["metric"]):m for m in catalog(now)}
    local=datetime.fromtimestamp(now,TZ);day=local.date().isoformat();clock=local.strftime("%H:%M")
    with db.connect() as c:
        c.execute("BEGIN IMMEDIATE")
        for row in c.execute("SELECT * FROM alert_rules WHERE enabled=1").fetchall():
            r=dict(row);pending=r["pending_at"];active=r["active"];last_day=r["last_day"];value=None
            if r["kind"]=="daily":
                # Only the scheduled minute or a 2-minute grace period; no catch-up after long downtime.
                h,m=map(int,r["daily_time"].split(":"));delta=local.hour*60+local.minute-h*60-m
                if 0<=delta<=2 and last_day!=day:
                    emit(c,r,now,"daily","Напоминание по расписанию "+r["daily_time"])
                    last_day=day
                state="scheduled"
            else:
                item=current.get((r["source"],r["metric"]));value=item["value"] if item else None
                if value is None or not math.isfinite(value):
                    state="unknown";pending=None
                else:
                    hit=value>r["threshold"] if r["op"]=="gt" else value<r["threshold"]
                    label=item.get("label","");unit=item.get("unit","")
                    message=f"{item.get('name','')} · {label}: {value:.3g} {unit}"
                    if hit:
                        if not active:
                            if pending is None or r["evaluated_at"] is None or now-r["evaluated_at"]>INTERVAL*3 or now<pending:pending=now
                            if now-pending>=r["hold_seconds"]:
                                emit(c,r,now,"alert",message);active=1;pending=None
                        state="active" if active else "pending"
                    else:
                        if active:emit(c,r,now,"recovery","Возврат в норму · "+message)
                        active=0;pending=None;state="normal"
            c.execute("UPDATE alert_rules SET pending_at=?,active=?,last_day=?,state=?,last_value=?,evaluated_at=? WHERE id=?",(pending,active,last_day,state,value,now,r["id"]))
        # Bound journal, while keeping the most recent 2000 events.
        c.execute("DELETE FROM alert_events WHERE id < (SELECT MAX(id)-1999 FROM alert_events)")

def worker(stop):
    while not stop.is_set():
        try:evaluate()
        except Exception as e:LOG.warning("Alert evaluation error: %s",type(e).__name__)
        if stop.wait(INTERVAL):return
