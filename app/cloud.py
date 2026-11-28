"""One-shot, read-only Tuya Cloud import. No cloud credentials are persisted."""
import json
from . import db, auth
import tinytuya

REGIONS={"eu","eu-w","us","us-e","cn","in","sg"}

def stats():
    with db.connect() as c:
        r=c.execute("""SELECT count(*),count(local_key),count(cloud_synced),
          sum(CASE WHEN mapping IS NOT NULL AND mapping!='{}' THEN 1 ELSE 0 END),
          max(cloud_synced) FROM devices""").fetchone()
    return dict(total=r[0],keyed=r[1],synced=r[2],profiles=r[3] or 0,last_sync=r[4],mode="one-shot")

def clean_mapping(data):
    if not isinstance(data,dict): return {}
    result={}
    for dp,item in list(data.items())[:256]:
        if not str(dp).isdigit() or not isinstance(item,dict): continue
        code=item.get("code")
        kind=item.get("type")
        if not isinstance(code,str) or not isinstance(kind,str): continue
        result[str(dp)[:8]]={"code":code[:120],"type":kind[:40]}
        values=item.get("values")
        if isinstance(values,dict):
            result[str(dp)[:8]]["values"]={k:v for k,v in values.items() if k in {"min","max","step","scale","unit","range"} and isinstance(v,(str,int,float,list))}
    return result

def apply(items,mappings):
    result={"received":len(items),"matched":0,"keyed":0,"profiles":0,"unmatched":0}
    with db.connect() as c:
        for item in items:
            if not isinstance(item,dict): continue
            did=item.get("id")
            if not isinstance(did,str): continue
            old=c.execute("SELECT * FROM devices WHERE id=? AND protocol='wifi'",(did,)).fetchone()
            if not old:
                result["unmatched"]+=1
                continue
            result["matched"]+=1
            product=str(item.get("product_id") or item.get("product_name") or "")[:128]
            model=str(item.get("model") or item.get("product_name") or "")[:128]
            category=str(item.get("category") or "")[:64]
            name=str(item.get("name") or did)[:100]
            mapping=clean_mapping(mappings.get(item.get("product_id"),{}))
            key=item.get("local_key") or item.get("key")
            token=None
            changed=False
            if isinstance(key,str) and len(key.encode())==16:
                token=auth.cipher().encrypt(key.encode())
                result["keyed"]+=1
                changed=not old["local_key"] or auth.cipher().decrypt(old["local_key"]).decode()!=key
            if mapping: result["profiles"]+=1
            c.execute("""UPDATE devices SET
             name=CASE WHEN name=id THEN ? ELSE name END,
             category=COALESCE(NULLIF(?,''),category),
             product=COALESCE(NULLIF(?,''),product),
             model=COALESCE(NULLIF(?,''),model),
             mapping=COALESCE(?,mapping),
             local_key=COALESCE(?,local_key), cloud_synced=CURRENT_TIMESTAMP
             WHERE id=?""",(name,category,product,model,json.dumps(mapping) if mapping else None,token,did))
            if changed:
                c.execute("UPDATE devices SET dps=NULL,connection=NULL,checked_at=NULL,switches=NULL WHERE id=?",(did,))
    db.event(f"Tuya Cloud: совпало {result['matched']}, ключей {result['keyed']}, профилей {result['profiles']}")
    return result

def synchronize(region,access_id,access_secret,device_id):
    if region not in REGIONS: raise ValueError("Unsupported region")
    with db.connect() as c:
        ids={r[0] for r in c.execute("SELECT id FROM devices WHERE protocol='wifi'")}
    if device_id not in ids: raise ValueError("Device ID must be in local registry")
    cloud=tinytuya.Cloud(apiRegion=region,apiKey=access_id,apiSecret=access_secret,apiDeviceID=device_id)
    if not cloud.token: raise RuntimeError("Cloud authentication failed")
    data=cloud.getdevices(verbose=True)
    if not isinstance(data,dict) or data.get("success") is False or not isinstance(data.get("result"),list):
        raise RuntimeError("Cloud device list unavailable")
    items=data["result"]
    matches=[d for d in items if isinstance(d,dict) and d.get("id") in ids]
    try:
        mappings=cloud.getmappings(matches) or {}
    except Exception:
        mappings={}
    return apply(items,mappings)
