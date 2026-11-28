"""Local display metadata independent of provider inventory and telemetry IDs."""
from . import db

def all_labels():
    with db.connect() as c:
        return {r["source"]:{"alias":r["alias"],"location":r["location"]} for r in c.execute("SELECT * FROM device_labels")}

def decorate(row,source,labels,default_name=None,default_location=""):
    meta=labels.get(source,{})
    alias=meta.get("alias","")
    location=meta.get("location","")
    return {**row,"source_key":source,"local_alias":alias,"local_location":location,
            "display_name":alias or default_name or row.get("name") or "",
            "display_location":location or default_location or ""}

def named(source,original,labels):
    return labels.get(source,{}).get("alias") or original

def exists(source):
    from . import yandex_oauth
    if source.startswith("wifi:"):
        with db.connect() as c:return bool(c.execute("SELECT 1 FROM devices WHERE id=?",(source[5:],)).fetchone())
    if source.startswith("zigbee:"):
        parts=source[7:].split("/")
        if len(parts)!=2:return False
        with db.connect() as c:return bool(c.execute("SELECT 1 FROM zigbee_nodes WHERE gateway_id=? AND cid=?",parts).fetchone())
    if source.startswith("yandex:"):
        return any(d["id"]==source[7:] for d in yandex_oauth.status()["devices"])
    return False

def save(source,alias,location):
    alias=alias.strip();location=location.strip()
    if len(alias)>100 or len(location)>100 or any(ord(ch)<32 or ord(ch)==127 for ch in alias+location):raise ValueError("Некорректное название или расположение")
    if not exists(source):raise ValueError("Устройство не найдено")
    with db.connect() as c:
        if not alias and not location:c.execute("DELETE FROM device_labels WHERE source=?",(source,))
        else:c.execute("INSERT INTO device_labels(source,alias,location) VALUES(?,?,?) ON CONFLICT(source) DO UPDATE SET alias=excluded.alias,location=excluded.location",(source,alias,location))
    return {"ok":True,"source":source,"alias":alias,"location":location}
