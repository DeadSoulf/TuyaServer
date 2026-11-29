from contextlib import asynccontextmanager
from importlib.metadata import version
from typing import Annotated
from fastapi import FastAPI, Request, Response, HTTPException, Depends
from fastapi.responses import HTMLResponse
from pydantic import BaseModel, Field
from . import db, auth, tuya, registry, cloud, smartlife, profiles, pilot, zigbee, yandex, yandex_oauth, unified, yandex_selection, yandex_auto, energy, climate, energy_topology, outdoor_meter, alerts, scenario_preview, device_labels, zigbee_observations, device_order, card_preferences
from . import sys_settings, mobile, favorites, time_settings, access
import threading, json, os, hashlib, base64, re, ipaddress
from urllib.parse import urlsplit
from fastapi.exceptions import RequestValidationError
from fastapi.responses import JSONResponse
from .config import ROOT, VERSION

@asynccontextmanager
async def lifespan(app):
    db.initialize()
    auth.cipher()
    stop=threading.Event()
    t=threading.Thread(target=registry.worker,args=(stop,),daemon=True)
    t.start()
    cloud_thread=threading.Thread(target=yandex_auto.worker,args=(stop,),daemon=True)
    cloud_thread.start()
    energy_thread=threading.Thread(target=energy.worker,args=(stop,),daemon=True)
    energy_thread.start()
    climate_thread=threading.Thread(target=climate.worker,args=(stop,),daemon=True)
    climate_thread.start()
    alert_thread=threading.Thread(target=alerts.worker,args=(stop,),daemon=True)
    alert_thread.start()
    try: yield
    finally:
        stop.set()
        registry.wake.set()
        t.join(timeout=10)
        cloud_thread.join(timeout=2)
        energy_thread.join(timeout=2)
        climate_thread.join(timeout=2)
        alert_thread.join(timeout=2)

app=FastAPI(title="TuyaServer",version=VERSION,lifespan=lifespan,docs_url=None,redoc_url=None,openapi_url=None)
@app.exception_handler(RequestValidationError)
async def invalid(request, exc):
    return JSONResponse({"detail":"Некорректные поля запроса"},status_code=422)

def rendered_home():
    return (ROOT/"app"/"index.html").read_text(encoding="utf-8").replace("__TUYA_VERSION__",VERSION)

# Exact inline script is trusted; injected inline scripts and event handlers are not.
SCRIPT_HASH=base64.b64encode(hashlib.sha256(re.search(r"<script>([\s\S]*?)</script>",rendered_home()).group(1).encode()).digest()).decode()
REQUIRE_HTTPS=os.getenv("TUYA_REQUIRE_HTTPS")=="1"
def secure_transport(request):
    return request.url.scheme=="https"

def local_ssh_transport(request):
    try:
        return bool(request.client and ipaddress.ip_address(request.client.host).is_loopback and request.url.hostname in ("localhost","127.0.0.1","::1"))
    except ValueError:return False

def secret_transport(request):
    return secure_transport(request) or local_ssh_transport(request)

def require_secret_transport(request):
    if not secret_transport(request):raise HTTPException(403,"Для ввода ключей и новых паролей используйте HTTPS или локальный SSH-туннель.")

def same_origin(request):
    origin=request.headers.get("origin")
    if request.headers.get("sec-fetch-site")=="cross-site":return False
    if not origin:return True
    try:
        u=urlsplit(origin)
        return u.scheme==request.url.scheme and u.netloc.lower()==request.url.netloc.lower() and not u.path and not u.query and not u.fragment
    except ValueError:return False

@app.middleware("http")
async def headers(request, call_next):
    # The dedicated remote proxy sets this marker itself; never trust it as authentication.
    if request.headers.get('x-tuya-ingress')=='mobile' and not request.url.path.startswith('/api/v1/'):
        response=JSONResponse({'detail':'Not found'},status_code=404)
    elif request.url.path.startswith('/api/v1/') and not secure_transport(request):
        response=JSONResponse({'detail':'Требуется HTTPS'},status_code=403)
    elif REQUIRE_HTTPS and not secure_transport(request) and request.url.path!="/api/health":
        response=JSONResponse({"detail":"Требуется HTTPS"},status_code=403)
    elif request.method=="POST" and (request.headers.get("x-tuya-request")!="1" or request.headers.get("content-type","").split(";")[0].strip().lower()!="application/json" or not same_origin(request)):
        response=JSONResponse({"detail":"Некорректный запрос"},status_code=403)
    else:
        response=await call_next(request)
    response.headers["Cache-Control"]="no-store"
    response.headers["X-Content-Type-Options"]="nosniff"
    response.headers["X-Frame-Options"]="DENY"
    response.headers["Content-Security-Policy"]="default-src 'self'; script-src 'self' 'sha256-"+SCRIPT_HASH+"'; style-src 'self' 'unsafe-inline'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"
    response.headers["Referrer-Policy"]="no-referrer"
    response.headers["Permissions-Policy"]="camera=(), microphone=(), geolocation=()"
    if secure_transport(request) and REQUIRE_HTTPS:response.headers["Strict-Transport-Security"]="max-age=31536000"
    return response

# All non-admin access is deny-by-default, using matched route templates.
READ_ROUTES={"/api/devices","/api/zigbee","/api/cards/live","/api/yandex/account","/api/energy","/api/energy/history","/api/energy/consumption","/api/climate","/api/climate/history","/api/device-order","/api/card-preferences","/api/favorites","/api/timezone"}
COMMON_POST={"/api/logout","/api/favorites"}
OPERATOR_POST={"/api/devices/{did}/switch","/api/zigbee/{did}/relay-switch","/api/devices/{did}/status","/api/zigbee/{did}/read"}
def require(request:Request):
    user=auth.principal(request.cookies.get("tuya_session"),secure_transport(request))
    if not user:raise HTTPException(401,"Требуется вход")
    route=request.scope["route"].path
    if user["role"]!="admin":
        allowed=route in READ_ROUTES if request.method=="GET" else route in COMMON_POST or (user["role"]=="operator" and route in OPERATOR_POST)
        if not allowed:raise HTTPException(403,"Недостаточно прав")
    request.state.user=user
    return user

def public_dps(values,profile):
    # Exact TO-Q-SYS-JWT DP106 is a device password; never send it to any client.
    return {k:v for k,v in (values or {}).items() if not (profile=="smart_meter" and k=="106")}

def redact_device(row,role):
    row={**row,"dps":public_dps(row.get("dps"),(row.get("profile") or {}).get("kind"))}
    if role=="admin":return row
    # No raw secret/unknown DP, mappings, local addresses or technical settings for other roles.
    r=dict(row);p=dict(r.get("profile") or {})
    dp=(r.get("pilot") or {}).get("dp")
    r["dps"]={dp:r["dps"][dp]} if dp and type((r.get("dps") or {}).get(dp)) is bool else {}
    r.pop("mapping",None);r.pop("switches",None);r.pop("address",None)
    p["details"]=[];p["labels"]={};r["profile"]=p
    r["pilot"]={**(r.get("pilot") or {}),"permitted":role=="operator" and bool((r.get("pilot") or {}).get("permitted"))}
    return r

def redact_zigbee(data,role):
    if role=="admin":return data
    nodes=[]
    for n in data["nodes"]:
        n=dict(n);n["dps"]={"1":n["dps"]["1"]} if n.get("profile",{}).get("kind")=="relay" and type((n.get("dps") or {}).get("1")) is bool else {}
        p=dict(n.get("profile") or {});p["labels"]={};p["details"]=[];p["unmapped"]=[];n["profile"]=p
        n["relay_control"]={**(n.get("relay_control") or {}),"permitted":role=="operator" and bool((n.get("relay_control") or {}).get("permitted"))};nodes.append(n)
    return {**data,"nodes":nodes,"gateways":[{k:v for k,v in g.items() if k not in {"address","local_key","mapping","dps"}} for g in data["gateways"]]}

@app.get("/",response_class=HTMLResponse)
def home():
    return rendered_home()

@app.get("/manifest.webmanifest")
def mobile_manifest():
    return JSONResponse(mobile.manifest(),media_type="application/manifest+json")

@app.get("/app-icon-{size}.png")
def mobile_icon(size:int):
    if size not in (192,512):raise HTTPException(404,"Icon not found")
    return Response(mobile.icon(size),media_type="image/png")

@app.get("/api/health")
def health():
    return {"status":"ok","version":VERSION,"setup_required":not auth.configured(),"control_enabled":bool(pilot.permitted_ids()),"zigbee_control_enabled":bool(zigbee.relay_allowlist())}

@app.get("/api/session")
def session(request:Request):
    user=auth.principal(request.cookies.get("tuya_session"),secure_transport(request))
    return {"authenticated":bool(user),"user":user,"secure_transport":secure_transport(request),"secret_transport":secret_transport(request)}

class Login(BaseModel):
    username: Annotated[str,Field(min_length=1,max_length=40)]="admin"
    password: Annotated[str,Field(min_length=1,max_length=256)]

@app.post("/api/login")
def login(body:Login, request:Request,response:Response):
    if not auth.permit_login(): raise HTTPException(429,"Подождите минуту")
    result=auth.authenticate(body.username,body.password,secure=secure_transport(request))
    if not result:raise HTTPException(401,"Неверный логин или пароль")
    token,user=result
    old_token=request.cookies.get("tuya_session")
    if old_token:
        smartlife.cancel(old_token);auth.revoke(old_token)
    response.set_cookie("tuya_session",token,httponly=True,samesite="strict",secure=request.url.scheme=="https",max_age=43200)
    db.event("Вход пользователя: "+user["username"])
    return {"ok":True,"user":user,"secure_transport":secure_transport(request),"secret_transport":secret_transport(request)}

@app.post("/api/logout",dependencies=[Depends(require)])
def logout(request:Request,response:Response):
    smartlife.cancel(request.cookies.get("tuya_session"))
    auth.revoke(request.cookies.get("tuya_session"))
    response.delete_cookie("tuya_session",httponly=True,samesite="strict",secure=secure_transport(request))
    return {"ok":True}

@app.get("/api/diagnostics",dependencies=[Depends(require)])
def diagnostics():
    with db.connect() as c:
        count=c.execute("SELECT count(*) FROM devices").fetchone()[0]
        check=c.execute("PRAGMA quick_check").fetchone()[0]
    return {"version":VERSION,"database":check,"devices":count,"tinytuya":version("tinytuya"),"mode":"local","networks":[str(n) for n in tuya.NETWORKS]}

@app.get("/api/devices",dependencies=[Depends(require)])
def devices(request:Request):
    with db.connect() as c:
        rows=[dict(r) for r in c.execute("SELECT id,name,address,version,last_seen,category,product,model,mapping,cloud_synced,dps,connection,checked_at,switches,local_key IS NOT NULL AS has_key FROM devices ORDER BY name")]
    gateway_info={g["id"]:g for g in zigbee.inventory()["gateways"]}
    for r in rows:
        r["gateway_status"]=gateway_info.get(r["id"])
        r["dps"]=registry.cached(r)
        r["mapping"]=json.loads(r["mapping"] or "{}")
        r["switches"]=registry.switches(r)
        r["profile"]=profiles.describe(r)
        if profiles.control_dp(r)=="16":r["profile"]["phase_report"]=registry.phase_status({**r,"dps":json.dumps(r["dps"])})
        r["pilot"]=pilot.describe(r)
    labels=device_labels.all_labels()
    policy=access.Policy(request.state.user)
    result=[]
    for r in rows:
        source="wifi:"+r["id"]
        if not policy.view(source):continue
        d=redact_device(device_labels.decorate(r,source,labels),request.state.user["role"])
        if not policy.admin:
            d["pilot"]["permitted"]=d["pilot"]["permitted"] and policy.control(source)
            if d.get("gateway_status"):d["gateway_status"]={k:v for k,v in d["gateway_status"].items() if k in {"result","checked_at"}}
        result.append(d)
    return result

class Device(BaseModel):
    id: Annotated[str,Field(min_length=1,max_length=128,pattern=r"^[a-zA-Z0-9_-]+$")]
    name: Annotated[str,Field(min_length=1,max_length=100)]
    address: Annotated[str,Field(max_length=15)]
    version: str
    local_key: Annotated[str,Field(max_length=64)]=""

@app.post("/api/devices",dependencies=[Depends(require)])
def save(body:Device,request:Request):
    if body.local_key:require_secret_transport(request)
    if not tuya.address_ok(body.address) or body.version not in tuya.VERSIONS:
        raise HTTPException(400,"IP вне разрешённой сети или неверная версия")
    if body.local_key and len(body.local_key.encode())!=16:
        raise HTTPException(400,"Local Key должен содержать 16 байт")
    key=auth.cipher().encrypt(body.local_key.encode()) if body.local_key else None
    with registry.registry_lock, db.connect() as c:
        c.execute("""INSERT INTO devices(id,name,protocol,address,version,local_key) VALUES (?,?, 'wifi',?,?,?)
          ON CONFLICT(id) DO UPDATE SET name=excluded.name,address=excluded.address,version=excluded.version,
          local_key=COALESCE(excluded.local_key,devices.local_key), dps=NULL, connection=NULL, checked_at=NULL, switches=NULL""",(body.id,body.name,body.address,body.version,key))
    registry.wake.set()
    db.event("Устройство сохранено: "+body.id)
    return {"ok":True}

@app.post("/api/scan",dependencies=[Depends(require)])
def scan():
    try: return tuya.discover()
    except RuntimeError as e: raise HTTPException(409,str(e))
    except Exception: raise HTTPException(503,"Ошибка поиска. Проверьте UDP порты и сеть.")

@app.post("/api/devices/{did}/status",dependencies=[Depends(require)])
def status(did:str,request:Request):
    access.Policy(request.state.user).require("wifi:"+did)
    r=registry.row(did)
    if not r: raise HTTPException(404,"Устройство не найдено")
    if not r["local_key"]: raise HTTPException(400,"Не задан Local Key")
    try:
        result=registry.refresh_manual(did)
        if request.state.user["role"]!="admin":result.pop("dps",None)
        else:result["dps"]=public_dps(result.get("dps"),"smart_meter" if r.get("product")=="npz3qtdolailwnw3" and r.get("model")=="TO-Q-SYS-JWT" else "")
        return result
    except Exception: raise HTTPException(502,"Нет корректного ответа. Проверьте IP, версию, Local Key и доступность.")

@app.post("/api/discovery/merge",dependencies=[Depends(require)])
def merge():
    try:
        found=tuya.discover()
        return {"found":len(found),"added":registry.discovery_merge(found),"recovered":registry.recover_addresses(found)}
    except Exception: raise HTTPException(503,"Не удалось завершить поиск")

class ImportBody(BaseModel):
    devices: Annotated[list[dict],Field(max_length=1000)]

@app.post("/api/import",dependencies=[Depends(require)])
def import_devices(body:ImportBody,request:Request):
    require_secret_transport(request)
    return registry.import_keys(body.devices)

@app.post("/api/devices/{did}/delete",dependencies=[Depends(require)])
def delete(did:str):
    with registry.registry_lock, db.connect() as c:
        c.execute("DELETE FROM devices WHERE id=?",(did,))
    db.event("Устройство удалено: "+did)
    return {"ok":True}

@app.post("/api/devices/{did}/preflight",dependencies=[Depends(require)])
def preflight(did:str):
    with registry.registry_lock:
        r=registry.row(did)
        if not r: raise HTTPException(404,"Устройство не найдено")
        if not pilot.eligible(r):
            raise HTTPException(400,"Подтверждённый профиль реле недоступен")
        dp=profiles.control_dp(r)
        try:
            values=registry.refresh(did)
        except Exception:
            raise HTTPException(502,"Локальное чтение не удалось")
        if type(values.get(dp)) is not bool:
            raise HTTPException(409,"DP реле не подтверждён как логическое состояние")
        db.event("Предварительная проверка чтения DP "+dp+": "+did)
        return {"ready":True,"relay":values[dp],"dp":dp,"permitted":pilot.allowed(r),"mode":"read_only"}

def guard_sys_relay(before,value):
    # Never re-energize a circuit after a trip, unknown event or nonremote mode.
    if value and (before.get("108") not in {"Full_Control","Remote_Mode"}
                  or before.get("110") not in {"Normal","Manual_ON","Manual_OFF","Remote_ON","Remote_OFF","Timing_switch_ON","Timing_switch_OFF"}
                  or before.get("11") is not False):
        raise tuya.SwitchBlocked("Включение заблокировано: проверьте режим, защиту и предоплату на устройстве.")

class SwitchValue(BaseModel):
    dp: Annotated[str,Field(pattern=r"^[1-9][0-9]{0,2}$")]
    value: Annotated[bool,Field(strict=True)]
    expected: Annotated[bool,Field(strict=True)]

@app.post("/api/devices/{did}/switch",dependencies=[Depends(require)])
def switch(did:str,body:SwitchValue,request:Request):
    access.Policy(request.state.user).require("wifi:"+did,control=True)
    if not pilot.permitted_ids(): raise HTTPException(503,"Управление Wi-Fi реле отключено")
    with registry.registry_lock:
        r=registry.row(did)
        if not r: raise HTTPException(404,"Устройство не найдено")
        dp=profiles.control_dp(r)
        if not pilot.allowed(r) or body.dp!=dp:
            raise HTTPException(403,"Управление этим устройством не разрешено")
        if type(registry.cached(r).get(dp)) is not bool or registry.cached(r).get(dp) is not body.expected or body.expected is body.value:
            raise HTTPException(409,"Состояние изменилось или устарело. Обновите данные.")
        db.event("Запрошена ручная команда: "+did+" DP "+dp+" · "+request.state.user["username"])
        try:
            result=tuya.write_switch(*registry.unpack(r),dp,body.value,expected=body.expected,guard=guard_sys_relay if dp=="16" else None)
            registry.mark(did,result)
        except tuya.SwitchBlocked as e:
            raise HTTPException(409,str(e))
        except tuya.StateChanged:
            try: registry.refresh(did)
            except Exception: registry.mark(did)
            raise HTTPException(409,"Состояние изменилось. Команда не отправлена.")
        except Exception:
            registry.mark(did)
            db.event("Команда Wi-Fi не подтверждена: "+did)
            raise HTTPException(502,"Команда не подтверждена. Проверьте фактическое состояние.")
        db.event("Команда подтверждена: "+did+" DP "+dp)
        return {"dps":public_dps(result,"smart_meter" if dp=="16" else "") if request.state.user["role"]=="admin" else {dp:result[dp]}}

class FactorySetting(BaseModel):
    dp: Annotated[str,Field(pattern=r"^[1-9][0-9]{0,2}$")]
    value: Annotated[int,Field(strict=True)] | Annotated[bool,Field(strict=True)] | Annotated[str,Field(max_length=32,strict=True)]
    expected: Annotated[int,Field(strict=True)] | Annotated[bool,Field(strict=True)] | Annotated[str,Field(max_length=32,strict=True)]

@app.post("/api/devices/{did}/factory-settings/read",dependencies=[Depends(require)])
def factory_read(did:str):
    try:return sys_settings.read(did)
    except sys_settings.Denied as e:raise HTTPException(403,str(e))
    except Exception:raise HTTPException(502,"Не удалось прочитать настройки устройства")

@app.post("/api/devices/{did}/factory-settings/write",dependencies=[Depends(require)])
def factory_write(did:str,body:FactorySetting):
    try:return sys_settings.write(did,body.dp,body.value,body.expected)
    except sys_settings.Denied as e:raise HTTPException(403,str(e))
    except sys_settings.Conflict as e:raise HTTPException(409,str(e))
    except ValueError as e:raise HTTPException(400,str(e))
    except sys_settings.Unconfirmed as e:raise HTTPException(502,str(e))
    except Exception:raise HTTPException(502,"Ошибка связи. Обновите настройки перед повтором.")

@app.get("/api/events",dependencies=[Depends(require)])
def events():
    with db.connect() as c:
        return [dict(r) for r in c.execute("SELECT ts,message FROM events ORDER BY id DESC LIMIT 100")]

@app.get("/api/cloud",dependencies=[Depends(require)])
def cloud_status():
    return cloud.stats()

class SmartLifeCode(BaseModel):
    user_code: Annotated[str,Field(min_length=3,max_length=64)]

@app.post("/api/smartlife/start",dependencies=[Depends(require)])
def smartlife_start(body:SmartLifeCode,request:Request):
    require_secret_transport(request)
    try: return smartlife.start(request.cookies.get("tuya_session"),body.user_code.strip())
    except ValueError as e: raise HTTPException(400,str(e))
    except Exception: raise HTTPException(502,"Не удалось получить QR-код от Tuya. Проверьте User Code и доступ в интернет.")

@app.post("/api/smartlife/finish",dependencies=[Depends(require)])
def smartlife_finish(request:Request):
    require_secret_transport(request)
    try: return smartlife.finish(request.cookies.get("tuya_session"))
    except ValueError as e: raise HTTPException(400,str(e))
    except RuntimeError as e: raise HTTPException(502,str(e))
    except Exception: raise HTTPException(502,"Ошибка импорта. Проверьте журнал сервера.")

@app.post("/api/smartlife/cancel",dependencies=[Depends(require)])
def smartlife_cancel(request:Request):
    smartlife.cancel(request.cookies.get("tuya_session"))
    return {"ok":True}

@app.get("/api/zigbee",dependencies=[Depends(require)])
def zigbee_inventory(request:Request):
    data=zigbee.inventory();labels=device_labels.all_labels()
    policy=access.Policy(request.state.user)
    result=redact_zigbee({**data,"gateways":[device_labels.decorate(g,"wifi:"+g["id"],labels) for g in data["gateways"] if policy.view("wifi:"+g["id"])],
            "nodes":[device_labels.decorate(n,"zigbee:"+n["gateway_id"]+"/"+n["cid"],labels,n["name"] or "Узел "+n["cid"]) for n in data["nodes"] if policy.view("zigbee:"+n["gateway_id"]+"/"+n["cid"])]},request.state.user["role"])
    for n in result["nodes"]:
        n["relay_control"]["permitted"]=n["relay_control"]["permitted"] and policy.control(n["source_key"])
        if not policy.admin:
            g=next((g for g in data["gateways"] if g["id"]==n["gateway_id"]),{})
            n["gateway_status"]={k:v for k,v in g.items() if k in {"result","checked_at"}}
    return result

@app.get("/api/cards/live",dependencies=[Depends(require)])
def live_cards(request:Request):
    """Read cached telemetry only; no gateway or cloud calls."""
    return {"wifi":devices(request),"zigbee":zigbee_inventory(request)}

@app.post("/api/zigbee/{did}/scan",dependencies=[Depends(require)])
def zigbee_scan(did:str):
    try: return zigbee.scan(did)
    except ValueError as e: raise HTTPException(400,str(e))
    except RuntimeError as e: raise HTTPException(502,str(e))

class ZigbeeNode(BaseModel):
    cid: Annotated[str,Field(min_length=1,max_length=128)]

@app.post("/api/zigbee/{did}/read",dependencies=[Depends(require)])
def zigbee_read(did:str,body:ZigbeeNode,request:Request):
    access.Policy(request.state.user).require("zigbee:"+did+"/"+body.cid)
    try:
        result=zigbee.read_node(did,body.cid)
        return result if request.state.user["role"]=="admin" else {"dps":{}}
    except ValueError as e: raise HTTPException(400,str(e))
    except RuntimeError as e: raise HTTPException(502,str(e))

class ZigbeeRelaySwitch(ZigbeeNode):
    expected: Annotated[bool,Field(strict=True)]
    value: Annotated[bool,Field(strict=True)]

@app.post("/api/zigbee/{did}/relay-switch",dependencies=[Depends(require)])
def zigbee_relay_switch(did:str,body:ZigbeeRelaySwitch,request:Request):
    access.Policy(request.state.user).require("zigbee:"+did+"/"+body.cid,control=True)
    try:
        result=zigbee.relay_switch(did,body.cid,body.expected,body.value)
        db.event("Команда Zigbee подтверждена для пользователя "+request.state.user["username"]+": "+did+"/"+body.cid)
        return result if request.state.user["role"]=="admin" else {"dps":{"1":result["dps"]["1"]}}
    except PermissionError as e: raise HTTPException(403,str(e))
    except ValueError as e: raise HTTPException(400,str(e))
    except tuya.StateChanged as e: raise HTTPException(409,str(e))
    except RuntimeError as e: raise HTTPException(502,str(e))

@app.get("/api/yandex",dependencies=[Depends(require)])
def yandex_info():
    return yandex.configuration()

@app.post("/api/yandex/check",dependencies=[Depends(require)])
def yandex_check():
    try: return yandex.diagnose()
    except ValueError as e: raise HTTPException(400,str(e))
    except RuntimeError as e: raise HTTPException(409,str(e))

@app.get("/api/yandex/account",dependencies=[Depends(require)])
def yandex_account(request:Request):
    try:
        data=yandex_selection.account();labels=device_labels.all_labels()
        policy=access.Policy(request.state.user)
        visible=[device_labels.decorate(d,"yandex:"+d["id"],labels,default_location=d.get("room","")) for d in data["devices"] if policy.admin or (d.get("visible") is True and policy.view("yandex:"+d["id"]))]
        if policy.admin:return {**data,"devices":visible}
        return {"authorized":bool(visible),"checked_at":data["checked_at"],"devices":visible}
    except yandex_oauth.OAuthError as e:raise HTTPException(502,str(e))

@app.post("/api/yandex/sync",dependencies=[Depends(require)])
def yandex_sync():
    try:return yandex_auto.sync()
    except yandex_oauth.OAuthError as e:raise HTTPException(502,str(e))

@app.get("/api/inventory/links",dependencies=[Depends(require)])
def inventory_links():
    try:return unified.inventory()
    except yandex_oauth.OAuthError as e:raise HTTPException(502,str(e))

class LinkBody(BaseModel):
    cloud_id: Annotated[str,Field(min_length=1,max_length=128)]
    kind: str
    target_id: Annotated[str,Field(min_length=1,max_length=128)]
    gateway_id: Annotated[str,Field(max_length=128)]=""

@app.post("/api/inventory/link",dependencies=[Depends(require)])
def inventory_link(body:LinkBody):
    try:return unified.link(body.cloud_id,body.kind,body.target_id,body.gateway_id)
    except ValueError as e:raise HTTPException(400,str(e))
    except yandex_oauth.OAuthError as e:raise HTTPException(502,str(e))

class UnlinkBody(BaseModel):
    cloud_id: Annotated[str,Field(min_length=1,max_length=128)]

@app.post("/api/inventory/unlink",dependencies=[Depends(require)])
def inventory_unlink(body:UnlinkBody):
    try:return unified.unlink(body.cloud_id)
    except ValueError as e:raise HTTPException(400,str(e))

class YandexVisibility(BaseModel):
    cloud_id: Annotated[str,Field(min_length=1,max_length=128)]
    visible: Annotated[bool,Field(strict=True)]

@app.post("/api/yandex/visibility",dependencies=[Depends(require)])
def yandex_visibility(body:YandexVisibility):
    try:return yandex_selection.set_visible(body.cloud_id,body.visible)
    except ValueError as e:raise HTTPException(400,str(e))
    except yandex_oauth.OAuthError as e:raise HTTPException(502,str(e))

@app.get("/api/energy",dependencies=[Depends(require)])
def energy_catalog(request:Request):
    return access.Policy(request.state.user).filter(energy.catalog(),"wifi:")

@app.get("/api/energy/history",dependencies=[Depends(require)])
def energy_history(did:str,request:Request,metric:str="usage",period:str="day"):
    access.Policy(request.state.user).require("wifi:"+did)
    try:return energy.history(did,metric,period)
    except ValueError as e:raise HTTPException(400,str(e))

@app.get("/api/climate",dependencies=[Depends(require)])
def climate_catalog(request:Request):
    return access.Policy(request.state.user).filter(climate.catalog())

@app.get("/api/climate/history",dependencies=[Depends(require)])
def climate_history(did:str,request:Request,metric:str="temperature",period:str="day"):
    access.Policy(request.state.user).require(did)
    try:return climate.history(did,metric,period)
    except ValueError as e:raise HTTPException(400,str(e))

@app.get("/api/energy/consumption",dependencies=[Depends(require)])
def energy_consumption(request:Request):
    return access.Policy(request.state.user).filter(energy.consumption(),"wifi:")

class EnergyTopologyBody(BaseModel):
    root_id: Annotated[str,Field(max_length=128)] | None = None
    parents: dict[str,str]
    revision: Annotated[int,Field(ge=0)]

@app.get("/api/energy/topology",dependencies=[Depends(require)])
def energy_topology_get():
    return energy_topology.config()

@app.post("/api/energy/topology",dependencies=[Depends(require)])
def energy_topology_save(body:EnergyTopologyBody):
    if len(body.parents)>200:raise HTTPException(400,"Слишком много связей")
    try:return energy_topology.save(body.root_id,body.parents,body.revision)
    except energy_topology.Conflict as e:raise HTTPException(409,str(e))
    except ValueError as e:raise HTTPException(400,str(e))

@app.get("/api/energy/balance",dependencies=[Depends(require)])
def energy_balance(period:str="today"):
    try:return energy_topology.balance(period)
    except ValueError as e:raise HTTPException(400,str(e))

class OutdoorReading(BaseModel):
    local_time: Annotated[str,Field(min_length=16,max_length=16)]
    timezone: Annotated[str,Field(max_length=100)] | None = None
    phase_a: Annotated[float,Field(strict=True,ge=0,le=1e12,allow_inf_nan=False)]
    phase_b: Annotated[float,Field(strict=True,ge=0,le=1e12,allow_inf_nan=False)]
    phase_c: Annotated[float,Field(strict=True,ge=0,le=1e12,allow_inf_nan=False)]
    note: Annotated[str,Field(max_length=200)] = ""
    reading_id: Annotated[int,Field(strict=True,gt=0)] | None = None

@app.get("/api/energy/outdoor",dependencies=[Depends(require)])
def outdoor_readings():
    return outdoor_meter.listing()

@app.post("/api/energy/outdoor",dependencies=[Depends(require)])
def outdoor_save(body:OutdoorReading):
    try:return outdoor_meter.save(body.local_time,body.phase_a,body.phase_b,body.phase_c,body.note,body.reading_id,body.timezone)
    except ValueError as e:raise HTTPException(400,str(e))

class AlertRuleBody(BaseModel):
    rule_id: Annotated[int,Field(strict=True,gt=0)] | None = None
    name: Annotated[str,Field(min_length=1,max_length=100)]
    kind: Annotated[str,Field(max_length=16)]
    source: Annotated[str,Field(max_length=300)] = ""
    metric: Annotated[str,Field(max_length=80)] = ""
    op: Annotated[str,Field(max_length=8)] = "gt"
    threshold: Annotated[float,Field(strict=True,allow_inf_nan=False)] | None = None
    hold_seconds: Annotated[int,Field(strict=True,ge=0,le=86400)] = 0
    daily_time: Annotated[str,Field(max_length=5)] | None = None
    enabled: Annotated[bool,Field(strict=True)] = True

class AlertToggle(BaseModel):
    rule_id: Annotated[int,Field(strict=True,gt=0)]
    enabled: Annotated[bool,Field(strict=True)]

class AlertId(BaseModel):
    rule_id: Annotated[int,Field(strict=True,gt=0)]

class AlertAck(BaseModel):
    event_id: Annotated[int,Field(strict=True,gt=0)] | None = None

@app.get("/api/alerts",dependencies=[Depends(require)])
def alert_listing():
    return alerts.listing()

@app.get("/api/alerts/catalog",dependencies=[Depends(require)])
def alert_catalog():
    return {"metrics":alerts.catalog()}

@app.post("/api/alerts/save",dependencies=[Depends(require)])
def alert_save(body:AlertRuleBody):
    try:return alerts.save(**body.model_dump())
    except ValueError as e:raise HTTPException(400,str(e))

@app.post("/api/alerts/toggle",dependencies=[Depends(require)])
def alert_toggle(body:AlertToggle):
    try:return alerts.toggle(body.rule_id,body.enabled)
    except ValueError as e:raise HTTPException(400,str(e))

@app.post("/api/alerts/remove",dependencies=[Depends(require)])
def alert_remove(body:AlertId):
    try:return alerts.remove(body.rule_id)
    except ValueError as e:raise HTTPException(400,str(e))

@app.post("/api/alerts/ack",dependencies=[Depends(require)])
def alert_ack(body:AlertAck):
    return alerts.acknowledge(body.event_id)

class PreviewTrigger(BaseModel):
    source: Annotated[str,Field(max_length=300)]
    button: Annotated[int,Field(strict=True,ge=1,le=3)]
    event: Annotated[str,Field(max_length=20)]

class PreviewAction(BaseModel):
    target: Annotated[str,Field(max_length=300)]
    action: Annotated[str,Field(max_length=20)]

class PreviewBody(BaseModel):
    scenario_id: Annotated[int,Field(strict=True,gt=0)] | None = None
    name: Annotated[str,Field(min_length=1,max_length=100)]
    trigger: PreviewTrigger
    actions: Annotated[list[PreviewAction],Field(min_length=1,max_length=20)]

class PreviewId(BaseModel):
    scenario_id: Annotated[int,Field(strict=True,gt=0)]

class PreviewTest(PreviewId):
    button: Annotated[int,Field(strict=True,ge=1,le=3)]
    event: Annotated[str,Field(max_length=20)]

@app.get("/api/scenario-preview",dependencies=[Depends(require)])
def preview_listing():
    return scenario_preview.listing()

@app.get("/api/scenario-preview/catalog",dependencies=[Depends(require)])
def preview_catalog():
    return scenario_preview.catalog()

@app.post("/api/scenario-preview/save",dependencies=[Depends(require)])
def preview_save(body:PreviewBody):
    try:return scenario_preview.save(**body.model_dump())
    except ValueError as e:raise HTTPException(400,str(e))

@app.post("/api/scenario-preview/remove",dependencies=[Depends(require)])
def preview_remove(body:PreviewId):
    try:return scenario_preview.remove(body.scenario_id)
    except ValueError as e:raise HTTPException(400,str(e))

@app.post("/api/scenario-preview/test",dependencies=[Depends(require)])
def preview_test(body:PreviewTest):
    try:return scenario_preview.simulate(**body.model_dump())
    except ValueError as e:raise HTTPException(400,str(e))

class DeviceLabelBody(BaseModel):
    source: Annotated[str,Field(min_length=1,max_length=300)]
    alias: Annotated[str,Field(max_length=100)] = ""
    location: Annotated[str,Field(max_length=100)] = ""

@app.post("/api/device-labels",dependencies=[Depends(require)])
def save_device_label(body:DeviceLabelBody):
    try:return device_labels.save(**body.model_dump())
    except ValueError as e:raise HTTPException(400,str(e))
    except yandex_oauth.OAuthError as e:raise HTTPException(502,str(e))

@app.post("/api/zigbee/{did}/capture-scenes",dependencies=[Depends(require)])
def zigbee_capture_scenes(did:str):
    try:return zigbee.capture_scene_reports(did)
    except ValueError as e:raise HTTPException(400,str(e))
    except RuntimeError as e:raise HTTPException(503,str(e))

@app.get("/api/zigbee-observations",dependencies=[Depends(require)])
def zigbee_observation_list():
    return zigbee_observations.listing()

class DeviceOrderBody(BaseModel):
    order: Annotated[list[Annotated[str,Field(min_length=1,max_length=300)]],Field(max_length=2000)]
    revision: Annotated[int,Field(strict=True,ge=0)]

@app.get("/api/device-order",dependencies=[Depends(require)])
def device_order_get(request:Request):
    data=device_order.listing();policy=access.Policy(request.state.user)
    return {**data,"order":[s for s in data["order"] if policy.view(s)]}

@app.post("/api/device-order",dependencies=[Depends(require)])
def device_order_save(body:DeviceOrderBody):
    try:return device_order.save(**body.model_dump())
    except device_order.Conflict as e:raise HTTPException(409,str(e))
    except ValueError as e:raise HTTPException(400,str(e))

class CardPreferencesBody(BaseModel):
    source: Annotated[str,Field(min_length=1,max_length=300)]
    hidden: Annotated[list[Annotated[str,Field(min_length=1,max_length=160)]],Field(max_length=500)] | None
    revision: Annotated[int,Field(strict=True,ge=0)]

@app.get("/api/card-preferences",dependencies=[Depends(require)])
def card_preferences_get(request:Request):
    policy=access.Policy(request.state.user)
    return {"cards":{k:v for k,v in card_preferences.listing()["cards"].items() if policy.view(k)}}

@app.post("/api/card-preferences",dependencies=[Depends(require)])
def card_preferences_save(body:CardPreferencesBody):
    try:return card_preferences.save(**body.model_dump())
    except card_preferences.Conflict as e:raise HTTPException(409,str(e))
    except ValueError as e:raise HTTPException(400,str(e))

class FavoriteBody(BaseModel):
    source: Annotated[str,Field(min_length=1,max_length=300)]
    enabled: Annotated[bool,Field(strict=True)]

@app.get("/api/favorites",dependencies=[Depends(require)])
def favorite_listing(request:Request):
    return access.Policy(request.state.user).favorites(favorites.listing(request.state.user["username"]))

@app.post("/api/favorites",dependencies=[Depends(require)])
def favorite_save(body:FavoriteBody,request:Request):
    policy=access.Policy(request.state.user)
    policy.require(body.source)
    try:return policy.favorites(favorites.save(body.source,body.enabled,request.state.user["username"]))
    except ValueError as e:raise HTTPException(400,str(e))
    except yandex_oauth.OAuthError as e:raise HTTPException(502,str(e))

class UserBody(BaseModel):
    username: Annotated[str,Field(min_length=3,max_length=40)]
    role: Annotated[str,Field(pattern="^(admin|operator|viewer)$")]
    enabled: Annotated[bool,Field(strict=True)]=True
    password: Annotated[str,Field(max_length=256)]=""
    create: Annotated[bool,Field(strict=True)]=False

@app.get("/api/users",dependencies=[Depends(require)])
def users_list():
    return {"users":auth.list_users()}

@app.post("/api/users",dependencies=[Depends(require)])
def users_save(body:UserBody,request:Request):
    if body.create or body.password:require_secret_transport(request)
    actor=request.state.user["username"]
    try:result=auth.save_user(**body.model_dump(),actor=actor)
    except ValueError as e:raise HTTPException(400,str(e))
    db.event("Изменена учётная запись: "+auth.normalize(body.username)+" (администратор "+actor+")")
    return result

class TimezoneBody(BaseModel):
    timezone: Annotated[str,Field(min_length=1,max_length=100)]

@app.get("/api/timezone",dependencies=[Depends(require)])
def timezone_get(request:Request):
    data={"timezone":time_settings.name()}
    if request.state.user["role"]=="admin" and request.query_params.get("options")=="1":data["options"]=time_settings.options()
    return data

@app.post("/api/timezone",dependencies=[Depends(require)])
def timezone_save(body:TimezoneBody,request:Request):
    try:result=time_settings.save(body.timezone)
    except ValueError as e:raise HTTPException(400,str(e))
    db.event("Изменён часовой пояс · "+request.state.user["username"])
    return result

# Separate mobile contract: no administrative endpoints or web cookies.
from . import mobile_api
app.include_router(mobile_api.router)

@app.post("/api/mobile-sessions/revoke",dependencies=[Depends(require)])
def revoke_mobile_sessions(request:Request):
    count=auth.revoke_mobile()
    db.event("Отозваны мобильные сессии · "+request.state.user["username"])
    return {"revoked":count}

class FamilyAccessBody(BaseModel):
    username: Annotated[str,Field(min_length=3,max_length=40)]
    revision: Annotated[int,Field(strict=True,ge=0)]
    grants: dict[str,str]

@app.get("/api/family-access",dependencies=[Depends(require)])
def family_access_get(username:Annotated[str,Field(min_length=3,max_length=40)]):
    try:return access.listing(username)
    except ValueError as e:raise HTTPException(400,str(e))

@app.post("/api/family-access",dependencies=[Depends(require)])
def family_access_save(body:FamilyAccessBody,request:Request):
    try:return access.save(**body.model_dump(),actor=request.state.user["username"])
    except ValueError as e:raise HTTPException(400,str(e))
