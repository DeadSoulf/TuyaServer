"""Shared admin favorites; display metadata, never physical commands."""
from . import db, device_labels

def read(c):
    return {"sources":[r[0] for r in c.execute("SELECT source FROM device_favorites ORDER BY source")]}

def listing():
    with db.connect() as c:return read(c)

def save(source,enabled):
    if type(enabled) is not bool or not isinstance(source,str) or not 1<=len(source)<=300:
        raise ValueError("Некорректное избранное")
    if enabled and not device_labels.exists(source):
        raise ValueError("Устройство не найдено")
    with db.connect() as c:
        c.execute("BEGIN IMMEDIATE")
        if enabled:
            c.execute("INSERT OR IGNORE INTO device_favorites(source) VALUES(?)",(source,))
        else:
            c.execute("DELETE FROM device_favorites WHERE source=?",(source,))
        return read(c)
