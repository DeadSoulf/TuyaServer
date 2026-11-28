"""User-defined metering tree, separate from physical device settings."""
import json,time,threading,math
from datetime import datetime
from zoneinfo import ZoneInfo
from . import db,energy

_lock=threading.RLock()

class Conflict(ValueError):pass

def meters():
    return [{"id":r["id"],"name":r["name"],"model":r["model"],"method":energy.method(p["kind"]),"kind":p["kind"]} for r,p in energy.rows()]

def read(c):
    row=c.execute("SELECT root_id,parents,revision,effective_from FROM energy_topology WHERE id=1").fetchone()
    if not row:return {"root_id":None,"parents":{},"revision":0,"effective_from":None}
    return {"root_id":row[0],"parents":json.loads(row[1]),"revision":row[2],"effective_from":row[3]}

def config():
    with db.connect() as c:s=read(c)
    return {**s,"devices":meters()}

def validate(ids,root,parents):
    if root is not None and root not in ids:raise ValueError("Основной счётчик не найден")
    if not root and parents:raise ValueError("Выберите основной ввод")
    for child,parent in parents.items():
        if child not in ids or parent not in ids:raise ValueError("Счётчик не найден")
        if child==root:raise ValueError("Ввод не может иметь родителя")
        if child==parent:raise ValueError("Нельзя подключить счётчик к самому себе")
    for child in parents:
        seen=set();current=child
        while current!=root:
            if current in seen:raise ValueError("Циклическая связь счётчиков")
            seen.add(current)
            if current not in parents:raise ValueError("Каждая подключённая ветвь должна доходить до основного ввода")
            current=parents[current]

def save(root,parents,revision):
    with _lock:
        known={m["id"] for m in meters()}
        validate(known,root,parents)
        with db.connect() as c:
            c.execute("BEGIN IMMEDIATE")
            old=read(c)
            if revision!=old["revision"]:raise Conflict("Схема изменена. Обновите страницу.")
            if root==old["root_id"] and parents==old["parents"]:return config()
            c.execute("""INSERT INTO energy_topology(id,root_id,parents,revision,effective_from)
                         VALUES(1,?,?,?,?) ON CONFLICT(id) DO UPDATE SET root_id=excluded.root_id,
                         parents=excluded.parents,revision=excluded.revision,effective_from=excluded.effective_from""",
                      (root,json.dumps(parents,sort_keys=True),revision+1,int(time.time())))
    return config()

def common_balance(series):
    """Integrate only the shared observed time. Partial intervals are prorated estimates."""
    if not series or any(not s for s in series):return None
    pos=[0]*len(series);totals=[0.0]*len(series);seconds=0
    while all(pos[i]<len(s) for i,s in enumerate(series)):
        rows=[s[pos[i]] for i,s in enumerate(series)]
        start=max(r[0] for r in rows);end=min(r[1] for r in rows)
        if end>start:
            dt=end-start;seconds+=dt
            for i,(a,b,v) in enumerate(rows):totals[i]+=v*dt/(b-a)
        for i,r in enumerate(rows):
            if r[1]==end:pos[i]+=1
    if not seconds:return None
    return {"covered_seconds":seconds,"parent_kwh":totals[0],"children_kwh":sum(totals[1:]),"remaining_kwh":totals[0]-sum(totals[1:])}

def balance(period="today",now=None):
    if period not in ("today","month","year"):raise ValueError("Неизвестный период")
    s=config();root=s["root_id"];parents=s["parents"];ids={d["id"] for d in s["devices"]}
    end=int(time.time()) if now is None else int(now)
    dt=datetime.fromtimestamp(end,ZoneInfo("Europe/Kyiv"))
    first=dt.replace(hour=0,minute=0,second=0,microsecond=0)
    if period=="month":first=first.replace(day=1)
    if period=="year":first=first.replace(month=1,day=1)
    start=max(int(first.timestamp()),s["effective_from"] or end)
    try:validate(ids,root,parents)
    except ValueError:
        return {"revision":s["revision"],"period":period,"start":start,"end":end,"valid":False,"rows":[]}
    children={}
    for child,parent in parents.items():children.setdefault(parent,[]).append(child)
    data={}
    if children and start<end:
        with db.connect() as c:
            for did in set(parents)|set(children):
                data[did]=[(int(r[0]-r[1]),int(r[0]),float(r[2])) for r in c.execute(
                    """SELECT ts,span_s,value FROM energy_samples WHERE device_id=? AND metric='usage'
                       AND ts>=? AND ts<=? AND ts-span_s>=? AND span_s>0 ORDER BY ts""",(did,start,end,start))
                    if math.isfinite(r[2]) and r[2]>=0]
    return {"revision":s["revision"],"period":period,"start":start,"end":end,"valid":True,
            "rows":[{"id":parent,"children":kids,"balance":common_balance([data.get(k,[]) for k in [parent,*kids]])} for parent,kids in children.items()]}
