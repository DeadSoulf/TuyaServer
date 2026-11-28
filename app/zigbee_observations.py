"""Journal of confirmed read replies, not a push-event receiver."""
import json,time,math
from . import db,zigbee_profiles,device_labels

def is_scene(n):
    item=zigbee_profiles.PROFILES.get(n.get("product"))
    return bool(item and item[0]==n.get("category") and item[1] in ("scene2","scene3"))

def record(c,node,values,now=None):
    n=dict(node)
    if not is_scene(n):return
    if not isinstance(values,dict) or not values:return
    # Keep only bounded scalar DP values. Never infer button presses.
    safe={str(k):v for k,v in values.items() if str(k).isdigit() and len(str(k))<=8 and (v is None or type(v) in (bool,int) or type(v) is float and math.isfinite(v) or isinstance(v,str) and len(v)<=200)}
    if not safe:return
    previous=c.execute("SELECT values_json FROM zigbee_observations WHERE gateway_id=? AND cid=? ORDER BY id DESC LIMIT 1",(n["gateway_id"],n["cid"])).fetchone()
    old=json.loads(previous[0]) if previous else {}
    changes={k:{"previous":old.get(k),"current":v,"previous_known":k in old} for k,v in safe.items() if k not in old or type(old[k]) is not type(v) or old[k]!=v}
    kind="baseline" if previous is None else "changed" if changes else "unchanged"
    c.execute("INSERT INTO zigbee_observations(gateway_id,cid,ts,values_json,changes_json,kind) VALUES(?,?,?,?,?,?)",(n["gateway_id"],n["cid"],int(time.time()) if now is None else now,json.dumps(safe,allow_nan=False),json.dumps(changes,allow_nan=False),kind))
    c.execute("DELETE FROM zigbee_observations WHERE id < (SELECT MAX(id)-999 FROM zigbee_observations)")

def listing():
    labels=device_labels.all_labels()
    with db.connect() as c:
        nodes=[dict(n) for n in c.execute("SELECT n.* FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id WHERE d.category='wg2'") if is_scene(dict(n))]
        items=[]
        for n in nodes:
            key="zigbee:"+n["gateway_id"]+"/"+n["cid"]
            items.append({"gateway_id":n["gateway_id"],"cid":n["cid"],"name":device_labels.named(key,n["name"] or n["cid"],labels),"model":n["model"],"read_at":n["read_at"],"read_result":n["read_result"],"dps":json.loads(n["dps"] or "{}")})
        names={(n["gateway_id"],n["cid"]):n["name"] for n in items}
        rows=[]
        for r in c.execute("SELECT * FROM zigbee_observations ORDER BY id DESC LIMIT 100"):
            r=dict(r)
            rows.append({"id":r["id"],"ts":r["ts"],"name":names.get((r["gateway_id"],r["cid"]),"Удалённый узел"),"kind":r["kind"],"values":json.loads(r["values_json"]),"changes":json.loads(r["changes_json"])})
    return {"nodes":items,"observations":rows,"mode":"confirmed_read_only","push_events_verified":False}
