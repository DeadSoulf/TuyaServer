"""Local gateway inventory and explicitly permitted manual relay control."""
import json,re,time,logging,os
log=logging.getLogger('uvicorn.error')
import tinytuya
from . import db,registry,tuya,zigbee_profiles,zigbee_observations
def valid_id(v):
    return isinstance(v,str) and bool(re.fullmatch(r"[A-Za-z0-9_:-]{1,128}",v))

def gateway(did):
    r=registry.row(did)
    if not r or r["category"]!="wg2" or not r["local_key"] or not tuya.address_ok(r["address"]):
        raise ValueError("Шлюз не настроен")
    return r

def parse_status(response):
    if not isinstance(response,dict) or response.get("reqType") not in {"subdev_online_stat_query","subdev_online_stat_report"} or not isinstance(response.get("data"),dict):
        raise RuntimeError("Нет ответа списка узлов")
    d=response["data"]
    out={}
    for key,online in (("online",1),("offline",0)):
        values=d.get(key)
        if not isinstance(values,list) or len(values)>1000 or any(not valid_id(x) for x in values):
            raise RuntimeError("Некорректный список узлов")
        for cid in values:
            if cid in out and out[cid]!=online: raise RuntimeError("Противоречивый статус узла")
            out[cid]=online
    return out

def store_scan(did,states):
    with db.connect() as c:
        c.execute("UPDATE zigbee_nodes SET online=NULL WHERE gateway_id=?",(did,))
        for cid,online in states.items():
            c.execute("""INSERT INTO zigbee_nodes(gateway_id,cid,online,seen_at) VALUES(?,?,?,CURRENT_TIMESTAMP)
            ON CONFLICT(gateway_id,cid) DO UPDATE SET online=excluded.online,seen_at=excluded.seen_at""",(did,cid,online))
        c.execute("""INSERT INTO zigbee_gateways VALUES(?,CURRENT_TIMESTAMP,'ok')
            ON CONFLICT(gateway_id) DO UPDATE SET checked_at=CURRENT_TIMESTAMP,result='ok'""",(did,))
    return {"found":len(states),"online":sum(states.values())}

def scan(did,log_event=True):
    with registry.registry_lock:
        r=gateway(did)
        states=None
        for attempt in range(2):
            try:
                with tuya.io_lock,tuya.connect_device(*registry.unpack(r)) as gw:
                    states=parse_status(gw.subdev_query())
                break
            except Exception as e:
                log.warning("Zigbee gateway scan attempt=%d exception=%s",attempt+1,type(e).__name__)
                if attempt==0:time.sleep(1)
        if states is None:
            with db.connect() as c:
                c.execute("""INSERT INTO zigbee_gateways VALUES(?,CURRENT_TIMESTAMP,'error')
                    ON CONFLICT(gateway_id) DO UPDATE SET checked_at=CURRENT_TIMESTAMP,result='error'""",(did,))
                c.execute("UPDATE zigbee_nodes SET online=NULL WHERE gateway_id=?",(did,))
            raise RuntimeError("Не получен список узлов шлюза")
        result=store_scan(did,states)
        if log_event:db.event("Шлюз Zigbee: обнаружено "+str(result["found"]))
        return result

def inventory():
    with db.connect() as c:
        gs=[dict(r) for r in c.execute("""SELECT d.id,d.name,d.model,d.address,g.checked_at,g.result
          FROM devices d LEFT JOIN zigbee_gateways g ON g.gateway_id=d.id WHERE d.category='wg2'""")]
        nodes=[dict(r) for r in c.execute("""SELECT n.* FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id
            WHERE d.category='wg2' ORDER BY COALESCE(n.name,n.cid)""")]
    for n in nodes:
        n["dps"]=json.loads(n["dps"] or "{}")
        n["profile"]=zigbee_profiles.describe(n)
        n["relay_control"]=relay_info(n)
    return {"gateways":gs,"nodes":nodes}

def match_cloud(items):
    matched=0
    unmatched=0
    with db.connect() as c:
        known=[dict(r) for r in c.execute("""SELECT n.gateway_id,n.cid FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id
          WHERE d.category='wg2' AND n.online IS NOT NULL""")]
        for d in items:
            if d.get("sub") is not True or not valid_id(d.get("id")):continue
            candidates={d.get(k) for k in ("node_id","cid","uuid") if valid_id(d.get(k))}
            parent=d.get("gateway_id") or d.get("parent_id")
            matches=[r for r in known if r["cid"] in candidates and (not parent or parent==r["gateway_id"])]
            if len(matches)!=1:
                unmatched+=1
                continue
            r=matches[0]
            existing=c.execute("SELECT cloud_id FROM zigbee_nodes WHERE gateway_id=? AND cid=?",(r["gateway_id"],r["cid"])).fetchone()
            if existing[0] and existing[0]!=d["id"]:
                unmatched+=1
                continue
            if c.execute("SELECT 1 FROM zigbee_nodes WHERE cloud_id=? AND (gateway_id!=? OR cid!=?)",(d["id"],r["gateway_id"],r["cid"])).fetchone():
                unmatched+=1
                continue
            c.execute("""UPDATE zigbee_nodes SET cloud_id=?,name=?,model=?,category=?,product=? WHERE gateway_id=? AND cid=?""",
                (d["id"],str(d.get("name") or "")[:100],str(d.get("model") or d.get("product_name") or "")[:128],str(d.get("category") or "")[:64],str(d.get("product_id") or "")[:128],r["gateway_id"],r["cid"]))
            matched+=1
    return {"zigbee_matched":matched,"zigbee_unmatched":unmatched}

def read_node(did,cid):
    if not valid_id(cid): raise ValueError("Некорректный CID")
    with registry.registry_lock:
        r=gateway(did)
        with db.connect() as c:
            node=c.execute("SELECT * FROM zigbee_nodes WHERE gateway_id=? AND cid=?",(did,cid)).fetchone()
        if not node: raise ValueError("Узел не найден")
        try:
            with tuya.io_lock,tuya.connect_device(*registry.unpack(r)) as gw:
                gw.set_socketPersistent(True)
                child=tinytuya.Device(node["cloud_id"] or cid,cid=cid,parent=gw)
                response=child.status()
                if not isinstance(response,dict) or not isinstance(response.get("dps"),dict) or not response["dps"]:
                    raise RuntimeError("Нет DP")
                # A child reply must explicitly identify the requested node.
                if response.get("cid")!=cid and response.get("device") is not child:
                    raise RuntimeError("Ответ не идентифицирован")
                values=response["dps"]
            with db.connect() as c:
                c.execute("UPDATE zigbee_nodes SET dps=?,read_at=CURRENT_TIMESTAMP,read_result='ok' WHERE gateway_id=? AND cid=?",(json.dumps(values),did,cid))
                zigbee_observations.record(c,node,values)
            return {"dps":values}
        except Exception:
            with db.connect() as c:
                c.execute("UPDATE zigbee_nodes SET read_result='no_reply' WHERE gateway_id=? AND cid=?",(did,cid))
            raise RuntimeError("Нет подтверждённого ответа DP дочернего узла") from None

# Explicit server-side allowlist of gateway/CID pairs; no wildcard or default access.

def relay_allowlist():
    if os.getenv("TUYA_ENABLE_ZIGBEE_CONTROL") != "1":
        return set()
    entries = set()
    for entry in os.getenv("TUYA_ZIGBEE_RELAY_ALLOWLIST", "").split(","):
        pair = entry.strip().split("/")
        if len(pair) == 2 and all(valid_id(x) for x in pair):
            entries.add(tuple(pair))
    return entries

def relay_eligible(n):
    return n.get("category") == "kg" and n.get("product") == "LnAjU2Xj3hTvIHQ1"

def relay_info(n):
    key = (n["gateway_id"], n["cid"])
    eligible = relay_eligible(n)
    permitted = eligible and key in relay_allowlist()
    return {"eligible":eligible, "permitted":permitted, "dp":"1" if eligible else None}

def _relay_node(did, cid):
    if not valid_id(did) or not valid_id(cid):
        raise ValueError("Некорректный идентификатор узла")
    with db.connect() as c:
        n = c.execute("SELECT * FROM zigbee_nodes WHERE gateway_id=? AND cid=?", (did,cid)).fetchone()
    if n is None:
        raise ValueError("Узел не найден")
    return dict(n)

def _relay_allowed(did, cid):
    n = _relay_node(did, cid)
    if not relay_info(n)["permitted"]:
        raise PermissionError("Узел отсутствует в списке разрешённых реле")
    return n

def _relay_values(child, cid):
    response = child.status()
    if not isinstance(response, dict) or not isinstance(response.get("dps"), dict):
        raise RuntimeError("Нет ответа DP реле")
    if response.get("cid") != cid and response.get("device") is not child:
        raise RuntimeError("Ответ не идентифицирован")
    values = response["dps"]
    if type(values.get("1")) is not bool:
        raise RuntimeError("DP1 не подтверждён как логическое состояние")
    return values

def relay_switch(did, cid, expected, value):
    key = (did,cid)
    with registry.registry_lock:
        n = _relay_allowed(did,cid)
        if type(expected) is not bool or type(value) is not bool or expected is value:
            raise ValueError("Некорректная команда")
        r = gateway(did)
        db.event("Запрошена ручная команда Zigbee DP1: "+did+"/"+cid)
        try:
            with tuya.io_lock, tuya.connect_device(*registry.unpack(r)) as gw:
                gw.set_socketPersistent(True)
                child = tinytuya.Device(n["cloud_id"] or cid,cid=cid,parent=gw,send_retry_limit=0)
                before = _relay_values(child,cid)
                if before["1"] is not expected:
                    with db.connect() as c:
                        c.execute("UPDATE zigbee_nodes SET dps=?,read_at=CURRENT_TIMESTAMP,read_result='ok' WHERE gateway_id=? AND cid=?",(json.dumps(before),did,cid))
                    raise tuya.StateChanged("Состояние изменилось; команда не отправлена")
                if key not in relay_allowlist():
                    raise PermissionError("Управление этим реле не разрешено")
                child.set_value(1,value)
                after = _relay_values(child,cid)
                if after["1"] is not value:
                    raise RuntimeError("Команда не подтверждена")
            with db.connect() as c:
                c.execute("UPDATE zigbee_nodes SET dps=?,read_at=CURRENT_TIMESTAMP,read_result='ok' WHERE gateway_id=? AND cid=?",(json.dumps(after),did,cid))
            db.event("Подтверждена ручная команда Zigbee DP1: "+did+"/"+cid)
            return {"dps":after}
        except (tuya.StateChanged, PermissionError):
            raise
        except Exception:
            with db.connect() as c:
                c.execute("UPDATE zigbee_nodes SET read_result='no_reply' WHERE gateway_id=? AND cid=?",(did,cid))
            db.event("Команда Zigbee не подтверждена: "+did+"/"+cid)
            raise RuntimeError("Команда не подтверждена. Проверьте фактическое состояние.") from None

def capture_scene_reports(did):
    """User-started, bounded gateway listen. No DP writes or scene execution."""
    if not valid_id(did):
        raise ValueError("Некорректный шлюз")
    if not registry.registry_lock.acquire(timeout=2):
        raise RuntimeError("Шлюз занят. Повторите диагностику.")
    reports=[]
    try:
        r=gateway(did)
        with db.connect() as c:
            nodes=[dict(n) for n in c.execute("SELECT * FROM zigbee_nodes WHERE gateway_id=?",(did,))]
        known={n["cid"]:n for n in nodes if zigbee_observations.is_scene(n)}
        if not known:
            raise ValueError("У шлюза нет распознанных сценических выключателей")
        with tuya.io_lock,tuya.connect_device(*registry.unpack(r)) as gw:
            gw.set_socketPersistent(True)
            result=gw.heartbeat(nowait=True)
            if isinstance(result,dict) and ("Error" in result or "Err" in result):
                raise RuntimeError("Не удалось подключиться к шлюзу")
            gw.set_socketTimeout(0.7)
            deadline=time.monotonic()+12
            while time.monotonic()<deadline and len(reports)<100:
                payload=gw.receive()
                if isinstance(payload,dict) and ("Error" in payload or "Err" in payload):
                    raise RuntimeError("Приём сообщений шлюза прерван")
                parsed=zigbee_observations.report_values(payload,known)
                if parsed:
                    cid,values=parsed
                    stamp=int(time.time())
                    with db.connect() as c:
                        zigbee_observations.record_report(c,did,cid,values,stamp)
                    reports.append({"cid":cid,"name":known[cid]["name"] or cid,"ts":stamp,"values":values})
                elif payload is None:
                    time.sleep(0.02)
        return {"reports":reports,"duration_seconds":12,"mode":"diagnostic_only"}
    finally:
        registry.registry_lock.release()
