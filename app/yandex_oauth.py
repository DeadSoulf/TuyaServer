"""Explicitly authorized, read-only Yandex Smart Home import."""
import json, os, time, tempfile, threading, re, math
from datetime import datetime, timezone
import requests
from . import auth
from .config import DATA_DIR

OAUTH="https://oauth.yandex.ru"
API="https://api.iot.yandex.net/v1.0/user/info"
lock=threading.Lock()
class OAuthError(RuntimeError):pass

def path(name):return DATA_DIR/name

def save(name,value):
    DATA_DIR.mkdir(mode=0o700,parents=True,exist_ok=True)
    payload=auth.cipher().encrypt(json.dumps(value,ensure_ascii=False).encode())
    fd,tmp=tempfile.mkstemp(dir=DATA_DIR,prefix=".yandex-")
    try:
        with os.fdopen(fd,"wb") as f:
            f.write(payload);f.flush();os.fsync(f.fileno())
        os.replace(tmp,path(name))
    finally:
        if os.path.exists(tmp):os.unlink(tmp)

def read(name):
    try:return json.loads(auth.cipher().decrypt(path(name).read_bytes()))
    except FileNotFoundError:return None
    except Exception:raise OAuthError("Не удалось прочитать защищённую конфигурацию Яндекса") from None

def request(method,url,**kw):
    try:
        r=requests.request(method,url,timeout=(5,20),allow_redirects=False,**kw)
        d=r.json()
    except (requests.RequestException,ValueError):raise OAuthError("Нет корректного ответа сервиса Яндекса") from None
    if not isinstance(d,dict):raise OAuthError("Неожиданный формат ответа Яндекса")
    if not r.ok:
        code=d.get("error")
        allowed={"authorization_pending","invalid_client","invalid_grant","invalid_scope","invalid_request","unauthorized_client","access_denied","slow_down","expired_token"}
        if code in allowed:raise OAuthError(code)
        raise OAuthError("Яндекс API: HTTP "+str(r.status_code))
    return d

def start(cid):
    if not re.fullmatch(r"[A-Za-z0-9_-]{8,128}",cid):raise OAuthError("Проверьте Client ID")
    d=request("POST",OAUTH+"/device/code",data={"client_id":cid,"scope":"iot:view"})
    if not all(isinstance(d.get(k),str) and d[k] for k in ("device_code","user_code")):
        raise OAuthError("Яндекс не вернул код устройства")
    try:
        d["expires_in"]=min(600,max(1,int(d["expires_in"])))
        d["interval"]=max(5,int(d["interval"]))
    except (KeyError,ValueError,TypeError):raise OAuthError("Некорректный срок действия кода") from None
    return d

def exchange(cid,secret,code):
    return request("POST",OAUTH+"/token",auth=(cid,secret),data={"grant_type":"device_code","code":code})

def token_record(cid,secret,d,old=None):
    if not isinstance(d.get("access_token"),str) or not d["access_token"]:
        raise OAuthError("OAuth-токен отсутствует")
    if "scope" in d and set(str(d["scope"]).split())!={"iot:view"}:
        raise OAuthError("Яндекс вернул неожиданные права; нужен только iot:view")
    try:expires=time.time()+int(d["expires_in"])
    except (KeyError,ValueError,TypeError):raise OAuthError("Некорректный срок действия токена") from None
    return {"client_id":cid,"client_secret":secret,"access_token":d["access_token"],"refresh_token":d.get("refresh_token") or (old or {}).get("refresh_token"),"expires_at":expires}

def scalar(v):
    return v if isinstance(v,(bool,int)) or isinstance(v,float) and math.isfinite(v) or isinstance(v,str) and len(v)<=200 else None

def safe_value(v,depth=0):
    """Bounded API metadata/state, never retain provider credentials or quasar_info."""
    if depth>5:return None
    if v is None:return None
    if isinstance(v,str):return v[:200]
    if isinstance(v,(bool,int,float)):return scalar(v)
    if isinstance(v,list):return [safe_value(x,depth+1) for x in v[:100]]
    if isinstance(v,dict):
        return {str(k)[:80]:safe_value(x,depth+1) for k,x in list(v.items())[:80]
                if not any(word in str(k).lower() for word in ("token","secret","password","credential","cookie","authorization","api_key","local_key"))}
    return None

def describe_item(item,kind):
    if not isinstance(item,dict) or not isinstance(item.get("type"),str):return None
    params=item.get("parameters")
    params=safe_value(params) if isinstance(params,dict) else {}
    state=item.get("state")
    state=safe_value(state) if isinstance(state,dict) else None
    return {"kind":kind,"type":item["type"][:128],"parameters":params,
            "state":state,"retrievable":item.get("retrievable") if type(item.get("retrievable")) is bool else None,
            "reportable":item.get("reportable") if type(item.get("reportable")) is bool else None,
            "last_updated":scalar(item.get("last_updated"))}

def inventory_response(d):
    if d.get("status")!="ok" or not isinstance(d.get("devices"),list):
        raise OAuthError("Не получен список устройств Яндекса")
    rooms={r.get("id"):str(r.get("name",""))[:128] for r in d.get("rooms",[]) if isinstance(r,dict) and isinstance(r.get("id"),str)}
    out={}
    for r in d["devices"]:
        if not isinstance(r,dict) or not isinstance(r.get("id"),str) or not r["id"]:continue
        values=[];functions=[]
        for key in ("capabilities","properties"):
            entries=r.get(key,[])
            if not isinstance(entries,list):continue
            for item in entries:
                f=describe_item(item,key)
                if f is None:continue
                functions.append(f)
                st=f["state"]
                if not isinstance(st,dict) or st.get("value") is None:continue
                values.append({"type":f["type"],"instance":str(st.get("instance") or f["parameters"].get("instance") or f["type"].split(".")[-1])[:80],"value":st["value"],"unit":f["parameters"].get("unit"),"last_updated":f["last_updated"]})
        info=r.get("device_info")
        info={k:str(info[k])[:128] for k in ("manufacturer","model","hw_version","sw_version") if isinstance(info,dict) and isinstance(info.get(k),(str,int,float))}
        out[r["id"]]={"id":r["id"][:128],"name":str(r.get("name") or "Без названия")[:128],"type":str(r.get("type") or "")[:128],"room":rooms.get(r.get("room"),"") if isinstance(r.get("room"),str) else "","state":r.get("state") if r.get("state") in ("online","offline","unknown") else "unknown","values":values,"functions":functions,"device_info":info}
    return {"checked_at":datetime.now(timezone.utc).isoformat(timespec="seconds"),"devices":list(out.values())}

def fetch_inventory(token):
    return inventory_response(request("GET",API,headers={"Authorization":"Bearer "+token}))

def install(cid,secret,reply):
    record=token_record(cid,secret,reply)
    data=fetch_inventory(record["access_token"])
    with lock:
        save("yandex_oauth.enc",record)
        save("yandex_inventory.enc",data)
    return len(data["devices"])

def status():
    token=read("yandex_oauth.enc")
    data=read("yandex_inventory.enc") or {"devices":[],"checked_at":None}
    return {"authorized":bool(token),"expires_at":token.get("expires_at") if token else None,"scope":"iot:view","checked_at":data["checked_at"],"devices":data["devices"]}

def sync():
    if not lock.acquire(blocking=False):raise OAuthError("Синхронизация уже выполняется")
    try:
        record=read("yandex_oauth.enc")
        if not record:raise OAuthError("Сначала выполните авторизацию через SSH")
        if record["expires_at"]<=time.time()+60:
            if not record.get("refresh_token"):raise OAuthError("Токен истёк. Повторите авторизацию")
            reply=request("POST",OAUTH+"/token",auth=(record["client_id"],record["client_secret"]),data={"grant_type":"refresh_token","refresh_token":record["refresh_token"]})
            record=token_record(record["client_id"],record["client_secret"],reply,record)
            save("yandex_oauth.enc",record)
        data=fetch_inventory(record["access_token"])
        save("yandex_inventory.enc",data)
        return {"count":len(data["devices"]),"checked_at":data["checked_at"]}
    finally:lock.release()
