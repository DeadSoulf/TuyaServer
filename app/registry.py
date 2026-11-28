import json, re, threading, time
from . import db, auth, tuya, profiles

registry_lock=threading.RLock()
wake=threading.Event()
# Separate time-bounded cache: a normal status reply does not refresh DP6's age.
phase_lock=threading.Lock()
phase_reports={}
PHASE_TTL=30
def row(did):
    with db.connect() as c:
        r=c.execute("SELECT * FROM devices WHERE id=?",(did,)).fetchone()
    return dict(r) if r else None

def unpack(r):
    return (r["id"],r["address"],r["version"],auth.cipher().decrypt(r["local_key"]).decode())

def cached(r):
    values=json.loads(r["dps"] or "{}")
    if profiles.control_dp(r)=="16":
        values.pop("6",None)
        with phase_lock:
            sample=phase_reports.get(r.get("id"))
        if sample and r.get("connection")=="online" and type(values.get("16")) is bool and values["16"] is sample[2] and 0<=time.monotonic()-sample[0]<=PHASE_TTL:
            values["6"]=sample[1]
    return values

def phase_status(r):
    with phase_lock:
        sample=phase_reports.get(r.get("id"))
    if sample and "6" in cached(r):
        return {"age_seconds":max(0,round(time.monotonic()-sample[0],1)),"max_age_seconds":PHASE_TTL}
    return None

def refresh_phase(did,wait_seconds=1.5):
    with registry_lock:
        r=row(did)
        if not r or profiles.control_dp(r)!="16" or not r.get("local_key") or r.get("connection")!="online":
            return False
        report=tuya.read_sys_phase(*unpack(r),wait_seconds=wait_seconds)
        if report is None:return False
        raw,state=report
        if type(state) is not bool or json.loads(r["dps"] or "{}").get("16") is not state:return False
        with phase_lock:phase_reports[did]=(time.monotonic(),raw,state)
        return True

def switches(r):
    return json.loads(r["switches"] or "[]")

def mark(did,dps=None):
    with phase_lock:
        sample=phase_reports.get(did)
        if sample and (dps is None or dps.get("16") is not sample[2]):
            phase_reports.pop(did,None)
    with db.connect() as c:
        if dps is None:
            c.execute("UPDATE devices SET connection='offline',checked_at=CURRENT_TIMESTAMP WHERE id=?",(did,))
        else:
            c.execute("UPDATE devices SET connection='online',checked_at=CURRENT_TIMESTAMP,last_seen=CURRENT_TIMESTAMP,dps=? WHERE id=?",(json.dumps(dps),did))

def refresh(did):
    with registry_lock:
        r=row(did)
        if not r or not r["local_key"] or not r["address"] or r["version"] not in tuya.VERSIONS:
            raise ValueError("Не заданы IP, протокол или Local Key")
        try:
            dps=tuya.read_dps(*unpack(r))
        except Exception:
            mark(did)
            raise
        mark(did,dps)
        return dps

def refresh_manual(did):
    """Read status and, for the exact meter, explicitly request a fresh phase report."""
    with registry_lock:
        values=refresh(did)
        r=row(did)
        result={"dps":values}
        if profiles.control_dp(r)=="16":
            try:received=refresh_phase(did,wait_seconds=4)
            except Exception:received=False
            result["phase_received"]=received
            result["dps"]=cached(row(did))
        return result

def worker(stop):
    schedule={}
    next_scan=0
    gateway_schedule={}
    relay_schedule={}
    phase_schedule={}
    from . import zigbee
    fast_models={"TO-Q-SY1-JWT","TO-Q-SYS-JWT","KWS-306WF"}
    while not stop.is_set():
        with db.connect() as c:
            targets={r[0]:(1 if r[1] in fast_models else 15) for r in c.execute("SELECT id,model FROM devices WHERE local_key IS NOT NULL AND address IS NOT NULL AND version IS NOT NULL AND COALESCE(category,'')!='wg2' ORDER BY id")}
        ids=list(targets)
        for did in list(schedule):
            if did not in ids: schedule.pop(did,None)
        for did in ids:
            if stop.is_set(): return
            due,delay=schedule.get(did,(0,targets[did]))
            if time.monotonic()<due: continue
            started=time.monotonic()
            try:
                refresh(did)
                delay=targets[did]
                next_due=max(started+delay,time.monotonic()+0.05)
            except Exception:
                delay=min(300,max(15,delay*2))
                next_due=time.monotonic()+delay
            schedule[did]=(next_due,delay)
            if stop.wait(0.05): return
        with db.connect() as c:
            gateways=[r[0] for r in c.execute("SELECT id FROM devices WHERE category='wg2' AND local_key IS NOT NULL AND address IS NOT NULL AND version IS NOT NULL")]
        for did in list(gateway_schedule):
            if did not in gateways:gateway_schedule.pop(did,None)
        for did in gateways:
            if stop.is_set():return
            due,delay=gateway_schedule.get(did,(0,90))
            if time.monotonic()<due:continue
            try:
                zigbee.scan(did,log_event=False)
                delay=90
            except Exception:
                delay=min(300,delay*2)
            gateway_schedule[did]=(time.monotonic()+delay,delay)
        # Poll only the exact mains-powered relay profile. No automatic battery polling.
        with db.connect() as c:
            relays=[tuple(r) for r in c.execute("""SELECT n.gateway_id,n.cid FROM zigbee_nodes n
                JOIN devices d ON d.id=n.gateway_id WHERE d.category='wg2' AND d.local_key IS NOT NULL
                AND n.category='kg' AND n.product='LnAjU2Xj3hTvIHQ1' AND n.online=1""")]
        for key in list(relay_schedule):
            if key not in relays:relay_schedule.pop(key,None)
        for key in sorted(relays,key=lambda k:relay_schedule.get(k,(0,5))[0]):
            if stop.is_set():return
            due,delay=relay_schedule.get(key,(0,5))
            if time.monotonic()<due:continue
            started=time.monotonic()
            try:
                zigbee.read_node(*key)
                delay=5
                next_due=max(started+delay,time.monotonic()+0.05)
            except Exception:
                delay=min(300,max(15,delay*2))
                next_due=time.monotonic()+delay
            relay_schedule[key]=(next_due,delay)
            break
        # At most one targeted metering request per cycle; no rapid retries.
        with db.connect() as c:
            phase_ids=[x[0] for x in c.execute("SELECT id FROM devices WHERE category='dlq' AND product='npz3qtdolailwnw3' AND model='TO-Q-SYS-JWT' AND connection='online' AND local_key IS NOT NULL AND address IS NOT NULL")]
        for did in list(phase_schedule):
            if did not in phase_ids:
                phase_schedule.pop(did,None)
        for did in sorted(phase_ids,key=lambda k:phase_schedule.get(k,0)):
            if stop.is_set():return
            if time.monotonic()<phase_schedule.get(did,0):continue
            try:ok=refresh_phase(did)
            except Exception:ok=False
            phase_schedule[did]=time.monotonic()+(5 if ok else 10)
            break
        if time.monotonic()>=next_scan and not stop.is_set():
            next_scan=time.monotonic()+120
            with db.connect() as c:
                needs_recovery=c.execute("""SELECT 1 FROM devices WHERE connection='offline' AND local_key IS NOT NULL AND COALESCE(category,'')!='wg2' LIMIT 1""").fetchone()
            if needs_recovery:
                try: recover_addresses(tuya.discover())
                except Exception: pass
        wake.wait(0.2)
        wake.clear()

def recover_addresses(items):
    """Only update addresses for offline authenticated protocol 3.4/3.5 devices after a successful read."""
    changed=0
    for item in items:
        did=item.get("id","")
        addr=item.get("address","")
        ver=item.get("version","")
        if not tuya.address_ok(addr) or ver not in {"3.4","3.5"}: continue
        with registry_lock:
            r=row(did)
            if not r or r["connection"]!="offline" or not r["local_key"] or r["category"]=="wg2":
                continue
            if addr==r["address"] or r["version"]!=ver:
                continue
            try:
                dps=tuya.read_dps(did,addr,ver,auth.cipher().decrypt(r["local_key"]).decode())
                if not dps: continue
            except Exception:
                continue
            with db.connect() as c:
                c.execute("UPDATE devices SET address=? WHERE id=?",(addr,did))
            mark(did,dps)
            db.event("Восстановлен локальный адрес: "+did)
            changed+=1
    return changed

def discovery_merge(items):
    added=0
    with registry_lock, db.connect() as c:
        for d in items:
            did=d.get("id","")
            if not re.fullmatch(r"[A-Za-z0-9_-]{1,128}",did) or not tuya.address_ok(d.get("address","")): continue
            ver=d.get("version")
            if ver not in tuya.VERSIONS: ver=None
            prior=c.execute("SELECT id FROM devices WHERE id=?",(did,)).fetchone()
            if not prior:
                c.execute("INSERT INTO devices(id,name,protocol,address,version,product) VALUES (?,?,'wifi',?,?,?)",(did,did,d["address"],ver,d.get("product","")[:128]))
                added+=1
            else:
                # Do not silently change an already configured device's address or protocol.
                c.execute("UPDATE devices SET product=COALESCE(NULLIF(product,''),?),address=COALESCE(address,?),version=COALESCE(version,?) WHERE id=?",(d.get("product","")[:128],d["address"],ver,did))
    wake.set()
    return added

def import_keys(items):
    imported=0
    skipped=0
    with registry_lock,db.connect() as c:
        for d in items:
            if not isinstance(d,dict): skipped+=1;continue
            did=d.get("id")
            key=d.get("key") or d.get("local_key")
            if not isinstance(did,str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,128}",did) or not isinstance(key,str) or len(key.encode())!=16:
                skipped+=1;continue
            old=c.execute("SELECT * FROM devices WHERE id=?",(did,)).fetchone()
            # Ignore remote addresses, and never assume a protocol.
            address=d.get("ip")
            if not isinstance(address,str) or not tuya.address_ok(address): address=None
            version=str(d.get("version") or "")
            if version not in tuya.VERSIONS: version=None
            name=str(d.get("name") or did)[:100]
            category=str(d.get("category") or "")[:64]
            product=str(d.get("product_name") or d.get("product_id") or "")[:128]
            token=auth.cipher().encrypt(key.encode())
            c.execute("""INSERT INTO devices(id,name,protocol,address,version,local_key,category,product)
            VALUES (?,?,'wifi',?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET
            name=CASE WHEN devices.name=devices.id THEN excluded.name ELSE devices.name END,
            local_key=excluded.local_key, address=COALESCE(devices.address,excluded.address),
            version=COALESCE(devices.version,excluded.version), category=COALESCE(NULLIF(excluded.category,''),devices.category),
            product=COALESCE(NULLIF(excluded.product,''),devices.product),
            dps=NULL,connection=NULL,checked_at=NULL,switches=NULL""",(did,name,address,version,token,category,product))
            imported+=1
    wake.set()
    db.event(f"Импорт ключей: {imported}, пропущено: {skipped}")
    return {"imported":imported,"skipped":skipped}
