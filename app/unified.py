"""Confirmed links, not destructive merges. Local records remain canonical."""
import unicodedata
from . import db,zigbee,yandex_oauth,registry

def normalize(s):
    return " ".join(unicodedata.normalize("NFKC",s or "").casefold().split())

def inventory():
    with db.connect() as c:
        local=[dict(r) for r in c.execute("SELECT id,name,model,category FROM devices")]
        links=[dict(r) for r in c.execute("SELECT * FROM device_links ORDER BY confirmed_at")]
    nodes=zigbee.inventory()["nodes"]
    cloud=yandex_oauth.status()
    targets=[{"kind":"local","id":r["id"],"gateway_id":"","name":r["name"],"model":r["model"] or ""} for r in local]
    targets += [{"kind":"zigbee","id":r["cid"],"gateway_id":r["gateway_id"],"name":r["name"] or r["cid"],"model":r["model"] or ""} for r in nodes]
    targets += [{"kind":"yandex","id":r["id"],"gateway_id":"","name":r["name"],"model":r["type"],"room":r.get("room","")} for r in cloud["devices"]]
    keys={(r["kind"],r["id"],r["gateway_id"]) for r in targets}
    cloud_ids={r["id"] for r in cloud["devices"]}
    active=[r for r in links if r["cloud_id"] in cloud_ids and (r["target_kind"],r["target_id"],r["gateway_id"]) in keys]
    linked={r["cloud_id"] for r in active}
    candidates=[]
    for r in cloud["devices"]:
        if r["id"] in linked:continue
        n=normalize(r["name"])
        matches=[t for t in targets if n and n==normalize(t["name"]) and not (t["kind"]=="yandex" and (t["id"]==r["id"] or t["id"] in linked))]
        if matches:candidates.append({"cloud_id":r["id"],"targets":matches})
    return {"cloud":cloud,"targets":targets,"links":active,"inactive_links":len(links)-len(active),"candidates":candidates}

def link(cloud_id,kind,target_id,gateway_id=""):
    with registry.registry_lock:
        data=inventory()
        if not any(d["id"]==cloud_id for d in data["cloud"]["devices"]):raise ValueError("Запись Яндекса не найдена")
        if not any((t["kind"],t["id"],t["gateway_id"])==(kind,target_id,gateway_id) for t in data["targets"]):raise ValueError("Устройство назначения не найдено")
        with db.connect() as c:
            if c.execute("SELECT 1 FROM device_links WHERE cloud_id=?",(cloud_id,)).fetchone():raise ValueError("Сначала разъедините существующую связь")
            if kind=="yandex":
                if cloud_id==target_id:raise ValueError("Нельзя объединить запись с собой")
                if c.execute("SELECT 1 FROM device_links WHERE cloud_id=?",(target_id,)).fetchone():raise ValueError("Выберите основную запись, не дочернюю")
            if c.execute("SELECT 1 FROM device_links WHERE target_kind='yandex' AND target_id=?",(cloud_id,)).fetchone():raise ValueError("Сначала разъедините записи, привязанные к этому устройству")
            c.execute("INSERT INTO device_links(cloud_id,target_kind,target_id,gateway_id) VALUES(?,?,?,?)",(cloud_id,kind,target_id,gateway_id))
        db.event("Подтверждено объединение записей оборудования")
    return {"ok":True}

def unlink(cloud_id):
    with registry.registry_lock,db.connect() as c:
        result=c.execute("DELETE FROM device_links WHERE cloud_id=?",(cloud_id,))
        if not result.rowcount:raise ValueError("Связь не найдена")
    db.event("Отменено объединение записей оборудования")
    return {"ok":True}
