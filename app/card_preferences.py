"""Per-device display preferences only; never modifies telemetry."""
import json,re
from . import db,device_labels

class Conflict(Exception):pass

def listing():
    with db.connect() as c:
        return {"cards":{r["source"]:{"hidden":json.loads(r["hidden_json"]) if r["hidden_json"] is not None else None,"revision":r["revision"]} for r in c.execute("SELECT * FROM card_preferences")}}

def save(source,hidden,revision):
    if not device_labels.exists(source):raise ValueError("Устройство не найдено")
    if hidden is not None:
        if len(hidden)>500 or len(set(hidden))!=len(hidden) or any(not re.fullmatch(r"(?:dp:[0-9]+(?:\.[a-zA-Z0-9_]+)?|cloud:[a-zA-Z0-9_.:-]+|relay|raw|count|detail:[0-9]+)",k) or len(k)>160 for k in hidden):
            raise ValueError("Некорректный список параметров")
        hidden=sorted(hidden)
    with db.connect() as c:
        c.execute("BEGIN IMMEDIATE")
        row=c.execute("SELECT hidden_json,revision FROM card_preferences WHERE source=?",(source,)).fetchone()
        current=row["revision"] if row else 0
        old=json.loads(row["hidden_json"]) if row and row["hidden_json"] is not None else None
        if current!=revision:raise Conflict("Настройки изменились в другом окне. Откройте карточку заново.")
        if old!=hidden:
            current+=1
            c.execute("INSERT INTO card_preferences(source,hidden_json,revision) VALUES(?,?,?) ON CONFLICT(source) DO UPDATE SET hidden_json=excluded.hidden_json,revision=excluded.revision",(source,json.dumps(hidden) if hidden is not None else None,current))
    return {"source":source,"hidden":hidden,"revision":current}
