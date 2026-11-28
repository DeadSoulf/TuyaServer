"""Manual outdoor cumulative readings; independent from metering topology."""
import math,time
from datetime import datetime
from . import db,energy_topology,energy,time_settings


def parse_ts(value,tz=None):
    tz=tz or time_settings.zone()
    try:
        d=datetime.strptime(value,"%Y-%m-%dT%H:%M")
        candidates={int(d.replace(tzinfo=tz,fold=f).timestamp()) for f in (0,1)}
        candidates={t for t in candidates if datetime.fromtimestamp(t,tz).replace(tzinfo=None)==d}
        if len(candidates)!=1:raise ValueError
        ts=candidates.pop()
        if ts<=0 or ts>time.time():raise ValueError
        return ts
    except (ValueError,TypeError,OverflowError):
        raise ValueError("Укажите действительную дату и время не в будущем (без неоднозначного перевода часов)") from None

PHASES={"A":("phase_a","102"),"B":("phase_b","104"),"C":("phase_c","105")}

def save(local_time,phase_a,phase_b,phase_c,note="",reading_id=None,timezone=None):
    values=(phase_a,phase_b,phase_c)
    if any(type(v) not in (int,float) or not math.isfinite(v) or not 0<=v<=1e12 for v in values):
        raise ValueError("Введите корректное накопительное показание каждой фазы")
    values=tuple(round(v,3) for v in values)
    kwh=round(sum(values),3)
    with db.connect() as c:
        c.execute("BEGIN IMMEDIATE")
        tz=time_settings.zone(c)
        if timezone is not None and timezone!=tz.key:raise ValueError("Часовой пояс изменился. Обновите форму и проверьте время.")
        ts=parse_ts(local_time,tz)
        topology=energy_topology.read(c)
        if reading_id is None:
            root=topology["root_id"]
            if not root:raise ValueError("Сначала выберите основной ввод в схеме потребления")
        else:
            old=c.execute("SELECT root_id FROM outdoor_readings WHERE id=?",(reading_id,)).fetchone()
            if not old:raise ValueError("Контрольное показание не найдено")
            root=old[0]
        exclude=reading_id or -1
        if c.execute("SELECT 1 FROM outdoor_readings WHERE ts=? AND id!=?",(ts,exclude)).fetchone():
            raise ValueError("Показание на это время уже существует. Используйте изменение записи.")
        for label,field,value in [("сумма","kwh",kwh)]+[(label,field,v) for (label,(field,_)),v in zip(PHASES.items(),values)]:
            prev=c.execute("SELECT "+field+" FROM outdoor_readings WHERE ts<? AND id!=? AND "+field+" IS NOT NULL ORDER BY ts DESC LIMIT 1",(ts,exclude)).fetchone()
            after=c.execute("SELECT "+field+" FROM outdoor_readings WHERE ts>? AND id!=? AND "+field+" IS NOT NULL ORDER BY ts LIMIT 1",(ts,exclude)).fetchone()
            if prev and value<prev[0] or after and value>after[0]:
                raise ValueError("Накопительное показание не может уменьшаться: "+label)
        if reading_id is None:
            c.execute("INSERT INTO outdoor_readings(ts,kwh,root_id,note,created_at,phase_a,phase_b,phase_c) VALUES(?,?,?,?,?,?,?,?)",(ts,kwh,root,note.strip(),int(time.time()),*values))
        else:
            c.execute("UPDATE outdoor_readings SET ts=?,kwh=?,note=?,phase_a=?,phase_b=?,phase_c=? WHERE id=?",(ts,kwh,note.strip(),*values,reading_id))
    return {"ok":True}

def phase_intervals(c,did,metric,start,end):
    previous=None
    for ts,val in c.execute("SELECT ts,value FROM energy_samples WHERE device_id=? AND metric=? AND ts>=? AND ts<=? ORDER BY ts",(did,metric,start-energy.MAX_GAP,end+energy.MAX_GAP)):
        if previous is not None:
            last,before=previous
            if 0<ts-last<=energy.MAX_GAP and math.isfinite(val) and math.isfinite(before) and val>=before>=0:
                yield ts,ts-last,val-before
        previous=(ts,val)

def compare(c,a,b,field="kwh",metric=None):
    duration=b["ts"]-a["ts"]
    outdoor=round(b[field]-a[field],3) if a.get(field) is not None and b.get(field) is not None else None
    result={"start":a["ts"],"end":b["ts"],"outdoor_kwh":outdoor,"internal_kwh":None,"difference_kwh":None,"difference_percent":None,"covered_seconds":0,"duration_seconds":duration,"status":"no_data","estimated":False}
    if a["root_id"]!=b["root_id"]:
        result["status"]="root_changed";return result
    if outdoor is None:
        result["status"]="missing_phase";return result
    if duration<=0 or outdoor<0:
        result["status"]="invalid";return result
    total=0.;covered=0;cursor=a["ts"];estimated=False
    intervals=phase_intervals(c,b["root_id"],metric,a["ts"],b["ts"]) if metric else c.execute("""SELECT ts,span_s,value FROM energy_samples WHERE device_id=? AND metric='usage'
                            AND ts>? AND ts-span_s<? AND span_s>0 AND ts<=? ORDER BY ts""",(b["root_id"],a["ts"],b["ts"],b["ts"]+900))
    for row in intervals:
        end,span,val=row
        if not math.isfinite(val) or val<0:continue
        start=end-span
        lo=max(start,a["ts"],cursor);hi=min(end,b["ts"])
        if hi<=lo:continue
        total+=val*(hi-lo)/span;covered+=hi-lo;cursor=hi
        if hi-lo!=span:estimated=True
    result.update(covered_seconds=covered,internal_kwh=round(total,6) if covered else None,estimated=estimated)
    if not covered:return result
    if covered!=duration:
        result["status"]="partial";return result
    result["status"]="complete"
    result["difference_kwh"]=round(outdoor-total,6)
    result["difference_percent"]=round((outdoor-total)/outdoor*100,3) if outdoor else None
    return result

def listing():
    tz=time_settings.zone()
    topology=energy_topology.config()
    meters={d["id"]:d for d in topology["devices"]}
    with db.connect() as c:
        rows=[dict(r) for r in c.execute("SELECT * FROM outdoor_readings ORDER BY ts DESC LIMIT 101")]
        for i,r in enumerate(rows[:100]):
            r["root_name"]=meters.get(r["root_id"],{}).get("name","Недоступный ввод")
            r["local_time"]=datetime.fromtimestamp(r["ts"],tz).strftime("%Y-%m-%dT%H:%M")
            r["comparison"]=compare(c,rows[i+1],r) if i+1<len(rows) else None
            r["phase_comparison"]={label:compare(c,rows[i+1],r,field,metric) for label,(field,metric) in PHASES.items()} if i+1<len(rows) and meters.get(r["root_id"],{}).get("kind")=="three_phase_meter" else {}
            if r["comparison"] and meters.get(r["root_id"],{}).get("method")=="power_estimate":r["comparison"]["estimated"]=True
    return {"root_id":topology["root_id"],"root_name":meters.get(topology["root_id"],{}).get("name"),"timezone":tz.key,"local_now":datetime.now(tz).strftime("%Y-%m-%dT%H:%M"),"readings":rows[:100],"has_more":len(rows)>100}
