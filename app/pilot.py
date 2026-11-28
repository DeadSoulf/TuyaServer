"""Explicit Wi-Fi relay allowlist; disabled by default."""
import os,re
from . import profiles

def permitted_ids():
    if os.getenv("TUYA_ENABLE_CONTROL")!="1":
        return set()
    return {v.strip() for v in os.getenv("TUYA_WIFI_RELAY_ALLOWLIST","").split(",")
            if re.fullmatch(r"[A-Za-z0-9_-]{1,128}",v.strip())}

def eligible(r):
    return bool(r and profiles.control_dp(r) and r.get("address") and r.get("version") in {"3.4","3.5"} and (r.get("has_key") or r.get("local_key")))

def allowed(r):
    return bool(eligible(r) and r["id"] in permitted_ids())

def describe(r):
    return {"eligible":eligible(r),"permitted":allowed(r),"mode":"allowlist","dp":profiles.control_dp(r) if eligible(r) else None}
