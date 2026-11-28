from contextlib import asynccontextmanager
from importlib.metadata import version
from typing import Annotated
from fastapi import FastAPI, Request, Response, HTTPException, Depends
from fastapi.responses import HTMLResponse
from pydantic import BaseModel, Field
from . import db, auth, tuya, registry, cloud, smartlife, profiles, pilot, zigbee, yandex, yandex_oauth, unified, yandex_selection, yandex_auto, energy, climate, energy_topology, outdoor_meter, alerts, scenario_preview, device_labels, zigbee_observations, device_order, card_preferences
from . import sys_settings, mobile, favorites
import threading, json, os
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

@app.middleware("http")
async def headers(request, call_next):
    if request.method=="POST" and (request.headers.get("x-tuya-request")!="1" or not request.headers.get("content-type","").startswith("application/json")):
        from fastapi.responses import JSONResponse
        response=JSONResponse({"detail":"Некорректный запрос"},status_code=403)
    else:
        response=await call_next(request)
    response.headers["Cache-Control"]="no-store"
    response.headers["X-Content-Type-Options"]="nosniff"
    response.headers["X-Frame-Options"]="DENY"
    response.headers["Content-Security-Policy"]="default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"
    return response

def require(request:Request):
    if not auth.valid(request.cookies.get("tuya_session")):
        raise HTTPException(401,"Требуется вход")

@app.get("/",response_class=HTMLResponse)
def home():
    return (ROOT/"app"/"index.html").read_text(encoding="utf-8").replace("__TUYA_VERSION__",VERSION)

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
    return {"authenticated":auth.valid(request.cookies.get("tuya_session"))}

class Login(BaseModel):
    password: Annotated[str,Field(min_length=1,max_length=256)]

@app.post("/api/login")
def login(body:Login, request:Request,response:Response):
    if not auth.permit_login(): raise HTTPException(429,"Подождите минуту")
    if not auth.verify(body.password): raise HTTPException(401,"Неверный пароль или администратор не настроен")
    token=auth.issue()
    response.set_cookie("tuya_session",token,httponly=True,samesite="strict",secure=request.url.scheme=="https",max_age=43200)
    db.event("Вход администратора")
    return {"ok":True}

@app.post("/api/logout",dependencies=[Depends(require)])
def logout(request:Request,response:Response):
    smartlife.cancel(request.cookies.get("tuya_session"))
    auth.revoke(request.cookies.get("tuya_session"))
    response.delete_cookie("tuya_session")
    return {"ok":True}

@app.get("/api/diagnostics",dependencies=[Depends(require)])
def diagnostics():
    with db.connect() as c:
        count=c.execute("SELECT count(*) FROM devices").fetchone()[0]
        check=c.execute("PRAGMA quick_check").fetchone()[0]
    return {"version":VERSION,"database":check,"devices":count,"tinytuya":version("tinytuya"),"mode":"local","networks":[str(n) for n in tuya.NETWORKS]}

@app.get("/api/devices",dependencies=[Depends(require)])
def devices():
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
    return [device_labels.decorate(r,"wifi:"+r["id"],labels) for r in rows]

class Device(BaseModel):
    id: Annotated[str,Field(min_length=1,max_length=128,pattern=r"^[a-zA-Z0-9_-]+$")]
    name: Annotated[str,Field(min_length=1,max_length=100)]
    address: Annotated[str,Field(max_length=15)]
    version: str
    local_key: Annotated[str,Field(max_length=64)]=""

@app.post("/api/devices",dependencies=[Depends(require)])
def save(body:Device):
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
def status(did:str):
    r=registry.row(did)
    if not r: raise HTTPException(404,"Устройство не найдено")
    if not r["local_key"]: raise HTTPException(400,"Не задан Local Key")
    try: return registry.refresh_manual(did)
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
def import_devices(body:ImportBody):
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
def switch(did:str,body:SwitchValue):
    if not pilot.permitted_ids(): raise HTTPException(503,"Управление Wi-Fi реле отключено")
    with registry.registry_lock:
        r=registry.row(did)
        if not r: raise HTTPException(404,"Устройство не найдено")
        dp=profiles.control_dp(r)
        if not pilot.allowed(r) or body.dp!=dp:
            raise HTTPException(403,"Управление этим устройством не разрешено")
        if type(registry.cached(r).get(dp)) is not bool or registry.cached(r).get(dp) is not body.expected or body.expected is body.value:
            raise HTTPException(409,"Состояние изменилось или устарело. Обновите данные.")
        db.event("Запрошена ручная команда: "+did+" DP "+dp)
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
        return {"dps":result}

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
    try: return smartlife.start(request.cookies.get("tuya_session"),body.user_code.strip())
    except ValueError as e: raise HTTPException(400,str(e))
    except Exception: raise HTTPException(502,"Не удалось получить QR-код от Tuya. Проверьте User Code и доступ в интернет.")

@app.post("/api/smartlife/finish",dependencies=[Depends(require)])
def smartlife_finish(request:Request):
    try: return smartlife.finish(request.cookies.get("tuya_session"))
    except ValueError as e: raise HTTPException(400,str(e))
    except RuntimeError as e: raise HTTPException(502,str(e))
    except Exception: raise HTTPException(502,"Ошибка импорта. Проверьте журнал сервера.")

@app.post("/api/smartlife/cancel",dependencies=[Depends(require)])
def smartlife_cancel(request:Request):
    smartlife.cancel(request.cookies.get("tuya_session"))
    return {"ok":True}

@app.get("/api/zigbee",dependencies=[Depends(require)])
def zigbee_inventory():
    data=zigbee.inventory();labels=device_labels.all_labels()
    return {**data,"gateways":[device_labels.decorate(g,"wifi:"+g["id"],labels) for g in data["gateways"]],
            "nodes":[device_labels.decorate(n,"zigbee:"+n["gateway_id"]+"/"+n["cid"],labels,n["name"] or "Узел "+n["cid"]) for n in data["nodes"]]}

@app.get("/api/cards/live",dependencies=[Depends(require)])
def live_cards():
    """Read cached telemetry only; no gateway or cloud calls."""
    return {"wifi":devices(),"zigbee":zigbee_inventory()}

@app.post("/api/zigbee/{did}/scan",dependencies=[Depends(require)])
def zigbee_scan(did:str):
    try: return zigbee.scan(did)
    except ValueError as e: raise HTTPException(400,str(e))
    except RuntimeError as e: raise HTTPException(502,str(e))

class ZigbeeNode(BaseModel):
    cid: Annotated[str,Field(min_length=1,max_length=128)]

@app.post("/api/zigbee/{did}/read",dependencies=[Depends(require)])
def zigbee_read(did:str,body:ZigbeeNode):
    try: return zigbee.read_node(did,body.cid)
    except ValueError as e: raise HTTPException(400,str(e))
    except RuntimeError as e: raise HTTPException(502,str(e))

class ZigbeeRelaySwitch(ZigbeeNode):
    expected: Annotated[bool,Field(strict=True)]
    value: Annotated[bool,Field(strict=True)]

@app.post("/api/zigbee/{did}/relay-switch",dependencies=[Depends(require)])
def zigbee_relay_switch(did:str,body:ZigbeeRelaySwitch):
    try: return zigbee.relay_switch(did,body.cid,body.expected,body.value)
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
def yandex_account():
    try:
        data=yandex_selection.account();labels=device_labels.all_labels()
        return {**data,"devices":[device_labels.decorate(d,"yandex:"+d["id"],labels,default_location=d.get("room","")) for d in data["devices"]]}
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
def energy_catalog():
    return energy.catalog()

@app.get("/api/energy/history",dependencies=[Depends(require)])
def energy_history(did:str,metric:str="usage",period:str="day"):
    try:return energy.history(did,metric,period)
    except ValueError as e:raise HTTPException(400,str(e))

@app.get("/api/climate",dependencies=[Depends(require)])
def climate_catalog():
    return climate.catalog()

@app.get("/api/climate/history",dependencies=[Depends(require)])
def climate_history(did:str,metric:str="temperature",period:str="day"):
    try:return climate.history(did,metric,period)
    except ValueError as e:raise HTTPException(400,str(e))

@app.get("/api/energy/consumption",dependencies=[Depends(require)])
def energy_consumption():
    return energy.consumption()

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
    try:return outdoor_meter.save(body.local_time,body.phase_a,body.phase_b,body.phase_c,body.note,body.reading_id)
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
def device_order_get():
    return device_order.listing()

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
def card_preferences_get():
    return card_preferences.listing()

@app.post("/api/card-preferences",dependencies=[Depends(require)])
def card_preferences_save(body:CardPreferencesBody):
    try:return card_preferences.save(**body.model_dump())
    except card_preferences.Conflict as e:raise HTTPException(409,str(e))
    except ValueError as e:raise HTTPException(400,str(e))

class FavoriteBody(BaseModel):
    source: Annotated[str,Field(min_length=1,max_length=300)]
    enabled: Annotated[bool,Field(strict=True)]

@app.get("/api/favorites",dependencies=[Depends(require)])
def favorite_listing():
    return favorites.listing()

@app.post("/api/favorites",dependencies=[Depends(require)])
def favorite_save(body:FavoriteBody):
    try:return favorites.save(body.source,body.enabled)
    except ValueError as e:raise HTTPException(400,str(e))
    except yandex_oauth.OAuthError as e:raise HTTPException(502,str(e))
