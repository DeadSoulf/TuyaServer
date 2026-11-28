"""Single-device opt-in for manual relay testing; disabled by default."""
import os
from . import profiles

def permitted_id():
    if os.getenv("TUYA_ENABLE_CONTROL")!="1": return None
    return os.getenv("TUYA_PILOT_DEVICE_ID") or None

def eligible(r):
    return bool(r and profiles.matched(r) and r.get("address") and r.get("version") in {"3.4","3.5"} and (r.get("has_key") or r.get("local_key")))

def allowed(r):
    return bool(eligible(r) and r["id"]==permitted_id())

def describe(r):
    return {"eligible":eligible(r),"permitted":allowed(r),"mode":"single_device","dp":"1" if eligible(r) else None}
