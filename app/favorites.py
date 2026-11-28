"""Per-account favorites. Owner retains the legacy favorites table."""
from . import db, device_labels

def read(c,username):
    rows=c.execute("SELECT source FROM device_favorites ORDER BY source") if username=="admin" else c.execute("SELECT source FROM user_favorites WHERE username=? ORDER BY source",(username,))
    return {"sources":[r[0] for r in rows]}

def listing(username="admin"):
    with db.connect() as c:return read(c,username)

def save(source,enabled,username="admin"):
    if type(enabled) is not bool or not isinstance(source,str) or not 1<=len(source)<=300:raise ValueError("Некорректное избранное")
    if enabled and not device_labels.exists(source):raise ValueError("Устройство не найдено")
    with db.connect() as c:
        c.execute("BEGIN IMMEDIATE")
        if username=="admin":
            if enabled:c.execute("INSERT OR IGNORE INTO device_favorites(source) VALUES(?)",(source,))
            else:c.execute("DELETE FROM device_favorites WHERE source=?",(source,))
        elif enabled:c.execute("INSERT OR IGNORE INTO user_favorites(username,source) VALUES(?,?)",(username,source))
        else:c.execute("DELETE FROM user_favorites WHERE username=? AND source=?",(username,source))
        return read(c,username)
