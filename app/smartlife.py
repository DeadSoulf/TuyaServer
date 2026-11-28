"""One-time Smart Life authorization; no persistent cloud session."""
import os, re, time, threading, logging
from urllib.parse import urlparse
import qrcode
from requests.exceptions import Timeout, ConnectionError
from tuya_sharing import LoginControl, Manager, SharingTokenListener
from tuya_sharing import user, customerapi
from . import cloud, registry, zigbee

# Configure a supported application registration in the environment.
CLIENT_ID = os.getenv("TUYA_SMARTLIFE_CLIENT_ID", "")
SCHEMA = "haauthorize"
user.DEFAULT_TIMEOUT = 20
customerapi.DEFAULT_TIMEOUT = (10,60)
logging.getLogger("tuya_sharing").setLevel(logging.CRITICAL)
lock=threading.Lock()
pending={}
authorized={}
log=logging.getLogger("uvicorn.error")
last_start=0

class QuietListener(SharingTokenListener):
    def update_token(self, token_info):
        pass

def start(owner, code):
    global last_start
    if not CLIENT_ID:raise ValueError("Настройте TUYA_SMARTLIFE_CLIENT_ID на сервере")
    if not re.fullmatch(r"[A-Za-z0-9_-]{3,64}",code):
        raise ValueError("Проверьте User Code")
    with lock:
        now=time.monotonic()
        if now-last_start<5: raise ValueError("Подождите 5 секунд")
        last_start=now
        pending.clear()
        authorized.clear()
        login=LoginControl()
        try:
            response=login.qr_code(CLIENT_ID,SCHEMA,code)
        finally:
            login.session.close()
        if not response.get("success"):
            raise RuntimeError("Tuya не выдала QR-код. Проверьте User Code.")
        token=response["result"]["qrcode"]
        if not isinstance(token,str) or not token or len(token)>1024:
            raise RuntimeError("Некорректный QR-код")
        qr=qrcode.QRCode(error_correction=qrcode.constants.ERROR_CORRECT_M,box_size=5,border=4)
        qr.add_data("tuyaSmart--qrLogin?token="+token)
        qr.make(fit=True)
        pending[owner]=(code,token,time.monotonic()+180)
        return {"matrix":qr.get_matrix(),"expires_in":180}

def cancel(owner):
    with lock:
        pending.pop(owner,None)
        authorized.pop(owner,None)

def safe_error(stage, exc):
    kind=type(exc).__name__
    code=getattr(exc,"error_code",None)
    code=str(code) if code is not None else ""
    code=code if re.fullmatch(r"[A-Za-z0-9_-]{1,24}",code) else ""
    log.warning("Smart Life stage=%s exception=%s code=%s",stage,kind,code or "-")
    return RuntimeError(f"Этап: {stage}. Ошибка: {kind}"+(f" ({code})" if code else ""))

def endpoint_url(endpoint):
    if not isinstance(endpoint,str) or not endpoint:
        raise ValueError("Адрес облака отсутствует")
    url=urlparse(endpoint if "://" in endpoint else "https://"+endpoint)
    host=url.hostname or ""
    if url.scheme!="https" or url.username or url.password or url.port not in (None,443) or url.path not in ("","/") or url.query or url.fragment or not any(host==d or host.endswith("."+d) for d in ("tuya.com","tuyaus.com","tuyaeu.com","tuyacn.com","tuyain.com","iotbing.com","tuyasmart.com")):
        raise ValueError("Неизвестный адрес облака")
    return "https://"+host

def read_retry(action, stage):
    for attempt in range(1,3):
        started=time.monotonic()
        log.info("Smart Life stage=%s attempt=%d",stage,attempt)
        try:
            response=action()
            if not isinstance(response,dict) or response.get("success") is not True or not isinstance(response.get("result"),list):
                raise RuntimeError("Некорректный ответ Tuya")
            log.info("Smart Life stage=%s count=%d elapsed=%.1f",stage,len(response["result"]),time.monotonic()-started)
            return response["result"]
        except (Timeout,ConnectionError):
            if attempt==2: raise
            log.warning("Smart Life stage=%s network retry",stage)
            time.sleep(2)

def list_devices(api):
    homes=read_retry(lambda:api.get("/v1.0/m/life/users/homes"),"список домов")
    if len(homes)>100:
        raise RuntimeError("Слишком много домов для одного импорта")
    items={}
    for i,home in enumerate(homes,1):
        if not isinstance(home,dict) or "ownerId" not in home:
            raise RuntimeError("Некорректная запись дома")
        hid=str(home["ownerId"])
        rows=read_retry(lambda:api.get("/v1.0/m/life/ha/home/devices",{"homeId":hid}),f"устройства дома {i}/{len(homes)}")
        for d in rows:
            if isinstance(d,dict) and isinstance(d.get("id"),str):
                items[d["id"]]={k:d.get(k,"") for k in ("id","name","category","product_id","product_name","model","local_key","sub","node_id","cid","uuid","gateway_id","parent_id")}
    return list(items.values())

def finish(owner):
    with lock:
        state=pending.get(owner)
        saved=authorized.get(owner)
        if saved and saved[2]<time.monotonic():
            authorized.pop(owner,None)
            saved=None
        if not saved and (not state or state[2]<time.monotonic()):
            pending.pop(owner,None)
            raise ValueError("QR-код истёк. Создайте новый.")
        if saved:
            code,info,_=saved
        else:
            code,token,_=state
            login=LoginControl()
            try:
                ok,info=login.login_result(token,CLIENT_ID,code)
            except Exception as exc:
                raise safe_error("подтверждение QR",exc) from None
            finally:
                login.session.close()
            if not ok:
                raw=str(info.get("code","")) if isinstance(info,dict) else ""
                error_code=raw if re.fullmatch(r"[A-Za-z0-9_-]{1,24}",raw) else ""
                log.info("Smart Life QR not confirmed code=%s",error_code or "-")
                return {"state":"pending","code":error_code}
            log.info("Smart Life QR confirmed")
            pending.pop(owner,None)
            authorized[owner]=(code,info,time.monotonic()+900)
        try:
            endpoint=endpoint_url(info.get("endpoint") or info.get("end_point"))
            fields=("t","uid","expire_time","access_token","refresh_token","terminal_id")
            missing=[k for k in fields if k not in info or info[k] is None]
            if missing:
                log.warning("Smart Life response missing fields: %s",",".join(missing))
                raise ValueError("Ответ Tuya неполный")
            token_info={k:info[k] for k in fields if k!="terminal_id"}
            manager=Manager(CLIENT_ID,code,info["terminal_id"],endpoint,token_info,QuietListener())
        except Exception as exc:
            raise safe_error("настройка облачной сессии",exc) from None
        try:
            items=list_devices(manager.customer_api)
            log.info("Smart Life basic device list loaded count=%d",len(items))
        except Exception as exc:
            raise safe_error("получение списка устройств",exc) from None
        finally:
            manager.customer_api.session.close()
        try:
            with registry.registry_lock:
                result=cloud.apply([d for d in items if not d.get("sub")],{})
                result.update(zigbee.match_cloud(items))
            registry.wake.set()
        except Exception as exc:
            raise safe_error("сохранение в базе",exc) from None
        authorized.pop(owner,None)
        log.info("Smart Life import finished matched=%d",result["matched"])
        return {"state":"done",**result}
