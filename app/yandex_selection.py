"""Persistent opt-in visibility. Never modifies remote devices or legacy links."""
from . import db,yandex_oauth,yandex_auto

def account():
    data=yandex_oauth.status()
    with db.connect() as c:
        selected={r[0] for r in c.execute("SELECT cloud_id FROM yandex_visible")}
    return {**data,"sync":yandex_auto.status(),"devices":[{**d,"visible":d["id"] in selected} for d in data["devices"]]}

def set_visible(cloud_id,visible):
    if type(visible) is not bool:raise ValueError("Требуется логическое значение")
    data=yandex_oauth.status()
    if not data["authorized"] or not any(d["id"]==cloud_id for d in data["devices"]):
        raise ValueError("Устройство Яндекса не найдено")
    with db.connect() as c:
        if visible:c.execute("INSERT OR IGNORE INTO yandex_visible(cloud_id) VALUES(?)",(cloud_id,))
        else:c.execute("DELETE FROM yandex_visible WHERE cloud_id=?",(cloud_id,))
    return {"ok":True,"cloud_id":cloud_id,"visible":visible}
