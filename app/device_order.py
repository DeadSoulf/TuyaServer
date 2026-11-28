"""Shared UI order only; device identifiers and telemetry remain unchanged."""
import json
from . import db,yandex_oauth

class Conflict(Exception):pass

def read(c):
    row=c.execute("SELECT keys_json,revision FROM device_order WHERE id=1").fetchone()
    return {"order":json.loads(row[0]),"revision":row[1]} if row else {"order":[],"revision":0}

def listing():
    with db.connect() as c:return read(c)

def known_keys(c):
    keys={"wifi:"+r[0] for r in c.execute("SELECT id FROM devices")}
    keys.update("zigbee:"+r[0]+"/"+r[1] for r in c.execute("SELECT gateway_id,cid FROM zigbee_nodes"))
    keys.update("yandex:"+r["id"] for r in yandex_oauth.status()["devices"])
    return keys

def save(order,revision):
    if len(order)>2000 or any(not isinstance(k,str) or not 1<=len(k)<=300 for k in order) or len(set(order))!=len(order):
        raise ValueError("Некорректный порядок устройств")
    with db.connect() as c:
        c.execute("BEGIN IMMEDIATE")
        current=read(c)
        if revision!=current["revision"]:raise Conflict("Порядок изменён в другом окне. Отмените редактирование и обновите список.")
        if order and not set(order)<=known_keys(c):raise ValueError("Список устройств изменился. Обновите страницу.")
        if order==current["order"]:return current
        revision+=1
        c.execute("INSERT INTO device_order(id,keys_json,revision) VALUES(1,?,?) ON CONFLICT(id) DO UPDATE SET keys_json=excluded.keys_json,revision=excluded.revision",(json.dumps(order),revision))
        return {"order":order,"revision":revision}
