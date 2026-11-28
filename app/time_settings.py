"""Shared calendar preference. Stored timestamps and OS clock remain UTC."""
from datetime import datetime
from zoneinfo import ZoneInfo, available_timezones
import time
from . import db

def options():
    return sorted(z for z in available_timezones() if z=="UTC" or "/" in z and not z.startswith(("posix/","right/")))

def name(c=None):
    if c is None:
        with db.connect() as conn:return name(conn)
    row=c.execute("SELECT name FROM system_timezone WHERE id=1").fetchone()
    return row[0] if row else "UTC"

def zone(c=None):
    return ZoneInfo(name(c))

def save(value):
    if value not in options():raise ValueError("Выберите допустимый часовой пояс")
    with db.connect() as c:
        c.execute("BEGIN IMMEDIATE")
        previous=name(c)
        if previous!=value:
            now=time.time()
            old_day=datetime.fromtimestamp(now,ZoneInfo(previous)).date().isoformat()
            new_day=datetime.fromtimestamp(now,ZoneInfo(value)).date().isoformat()
            # Do not repeat reminders already emitted on the old local day.
            c.execute("UPDATE alert_rules SET last_day=? WHERE kind='daily' AND last_day=?",(new_day,old_day))
            c.execute("INSERT INTO system_timezone VALUES(1,?) ON CONFLICT(id) DO UPDATE SET name=excluded.name",(value,))
        return {"timezone":value}
