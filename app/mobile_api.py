"""Versioned native client contract. Explicit read projections; same control core."""
import os,re,math
from typing import Annotated
from fastapi import APIRouter, Depends, HTTPException, Request
from pydantic import BaseModel, Field
from . import auth,db,registry,profiles,zigbee,pilot,favorites,time_settings,energy,climate,yandex_selection,yandex_oauth,device_labels,access
from .config import VERSION

router=APIRouter(prefix="/api/v1")
ID=r"[A-Za-z0-9_-]{1,128}"
SOURCE=re.compile(r"^(?:wifi:"+ID+r"|zigbee:"+ID+r"/"+ID+r"|yandex:"+ID+r")$")
TTL=43200

def mobile_enabled():
    return os.getenv("TUYA_MOBILE_CONTROL")=="1"

def tls(request):
    if request.url.scheme!="https":raise HTTPException(403,"Требуется HTTPS")

def bearer(request):
    tls(request)
    value=request.headers.get("authorization","")
    match=re.fullmatch(r"Bearer ([A-Za-z0-9_-]{43})",value,flags=re.IGNORECASE)
    if not match:raise HTTPException(401,"Требуется мобильная авторизация",headers={"WWW-Authenticate":"Bearer"})
    return match.group(1)

def require(request:Request):
    token=bearer(request)
    user=auth.principal(token,secure=True,audience="mobile")
    if not user:raise HTTPException(401,"Сессия истекла или отозвана",headers={"WWW-Authenticate":"Bearer"})
    request.state.user=user
    return user

def control(request:Request,user=Depends(require)):
    if user["role"] not in {"admin","operator"} or not mobile_enabled():raise HTTPException(403,"Мобильное управление не разрешено")
    return user

class Login(BaseModel):
    username: Annotated[str,Field(min_length=1,max_length=40)]
    password: Annotated[str,Field(min_length=1,max_length=256)]

@router.get("/health")
def health(request:Request):
    tls(request)
    return {"status":"ok","api_version":1,"server_version":VERSION}

@router.post("/auth/login")
def login(body:Login,request:Request):
    tls(request)
    if not auth.permit_login():raise HTTPException(429,"Подождите минуту")
    result=auth.authenticate(body.username,body.password,secure=True,audience="mobile")
    if not result:raise HTTPException(401,"Неверный логин или пароль")
    token,user=result
    db.event("Мобильный вход · "+user["username"])
    return {"access_token":token,"token_type":"Bearer","expires_in":TTL,"user":user}

@router.get("/auth/session")
def session(user=Depends(require)):
    return {"user":user,"timezone":time_settings.name(),"control_enabled":mobile_enabled() and user["role"] in {"admin","operator"}}

@router.post("/auth/logout")
def logout(request:Request,user=Depends(require)):
    auth.revoke(bearer(request))
    return {"ok":True}

def metrics(p):
    # Expose only interpreted measurements, never raw DP or model settings.
    out=[]
    for m in p.get("metrics",[]):
        v=m.get("value")
        if type(v) in (int,float) and math.isfinite(v):
            out.append({"id":m["dp"],"label":m["label"],"unit":m.get("unit",""),"value":v})
    return out

def descriptor(source,name,location,kind,transport,online,fresh,stamp,values,relay,allowed):
    return {"id":source,"name":name,"location":location,"kind":kind,"transport":transport,
            "online":online,"fresh":fresh,"updated_at":stamp,"metrics":values,
            "relay":relay,"actions":{"switch":bool(allowed and type(relay) is bool)}}

def inventory(user):
    policy=access.Policy(user)
    # Build a fixed projection instead of returning internal records, even for owner.
    labels=device_labels.all_labels()
    can=mobile_enabled() and user["role"] in {"admin","operator"}
    out=[]
    with db.connect() as c:
        rows=[dict(r) for r in c.execute("SELECT id,name,model,category,product,address,version,connection,checked_at,dps,local_key IS NOT NULL AS has_key FROM devices")]
    for r in rows:
        r["dps"]=registry.cached(r)
        p=profiles.describe(r)
        key="wifi:"+r["id"]
        if not policy.view(key):continue
        d=device_labels.decorate(r,key,labels)
        out.append(descriptor(key,d["display_name"],d["display_location"],p["kind"],"wifi",
                   r["connection"]=="online",p["fresh"],r["checked_at"],metrics(p),p["relay"],can and policy.control(key) and pilot.allowed(r)))
    z=zigbee.inventory()
    for n in z["nodes"]:
        key="zigbee:"+n["gateway_id"]+"/"+n["cid"];p=n["profile"]
        if not policy.view(key):continue
        d=device_labels.decorate(n,key,labels,n["name"] or n["cid"])
        relay=n["dps"].get("1") if p["kind"]=="relay" else None
        out.append(descriptor(key,d["display_name"],d["display_location"],p["kind"],"zigbee",
                   None if n["online"] is None else n["online"]==1,p["fresh"],n["read_at"],metrics(p),relay if type(relay) is bool else None,can and policy.control(key) and n["relay_control"]["permitted"]))
    cloud_available=True
    try:
        for n in yandex_selection.account()["devices"]:
            if n.get("visible") is not True:continue
            key="yandex:"+n["id"]
            if not policy.view(key):continue
            d=device_labels.decorate(n,key,labels,default_location=n.get("room",""))
            ms=[]
            for v in n.get("values",[]):
                k=v.get("instance");val=v.get("value")
                if k not in {"temperature","humidity","battery_level","power","voltage","amperage","brightness"} or type(val) not in (int,float) or not math.isfinite(val):continue
                ms.append({"id":k,"label":k,"unit":v.get("unit") if isinstance(v.get("unit"),str) else "","value":val})
            out.append(descriptor(key,d["display_name"],d["display_location"],n["type"],"yandex",None,False,None,ms,None,False))
    except yandex_oauth.OAuthError:cloud_available=False
    return {"devices":sorted(out,key=lambda x:(x["name"].casefold(),x["id"])),"cloud_available":cloud_available,"timezone":time_settings.name()}

@router.get("/devices")
def devices(user=Depends(require)):
    return inventory(user)

@router.get("/favorites")
def favorite_list(user=Depends(require)):
    return access.Policy(user).favorites(favorites.listing(user["username"]))

class Favorite(BaseModel):
    source: Annotated[str,Field(min_length=1,max_length=300)]
    enabled: Annotated[bool,Field(strict=True)]

@router.post("/favorites")
def favorite_save(body:Favorite,user=Depends(require)):
    if not SOURCE.fullmatch(body.source):raise HTTPException(400,"Некорректный идентификатор")
    if body.enabled and body.source not in {d["id"] for d in inventory(user)["devices"]}:raise HTTPException(404,"Устройство не найдено")
    policy=access.Policy(user)
    policy.require(body.source)
    try:return policy.favorites(favorites.save(body.source,body.enabled,user["username"]))
    except (ValueError,yandex_oauth.OAuthError):raise HTTPException(400,"Не удалось сохранить избранное") from None

class Relay(BaseModel):
    source: Annotated[str,Field(min_length=1,max_length=300)]
    expected: Annotated[bool,Field(strict=True)]
    value: Annotated[bool,Field(strict=True)]

@router.post("/devices/switch")
def switch(body:Relay,request:Request,user=Depends(control)):
    from . import main
    if body.expected is body.value or not SOURCE.fullmatch(body.source):raise HTTPException(400,"Некорректная команда")
    access.Policy(user).require(body.source,control=True)
    transport,ident=body.source.split(":",1)
    # Do not implement a second control path. Existing server allowlists and readback apply.
    if transport=="wifi":
        r=registry.row(ident)
        dp=profiles.control_dp(r) if r else None
        if not dp:raise HTTPException(403,"Управление не разрешено")
        main.switch(ident,main.SwitchValue(dp=dp,value=body.value,expected=body.expected),request)
    elif transport=="zigbee":
        gw,cid=ident.split("/",1)
        main.zigbee_relay_switch(gw,main.ZigbeeRelaySwitch(cid=cid,value=body.value,expected=body.expected),request)
    else:raise HTTPException(403,"Управление не разрешено")
    return {"ok":True,"id":body.source,"relay":body.value}

@router.get("/energy")
def energy_list(user=Depends(require)):
    return access.Policy(user).filter(energy.catalog(),"wifi:")

@router.get("/energy/consumption")
def energy_consumption(user=Depends(require)):
    return access.Policy(user).filter(energy.consumption(),"wifi:")

@router.get("/energy/history")
def energy_history(did:Annotated[str,Field(max_length=128)],metric:Annotated[str,Field(max_length=80)]="usage",period:Annotated[str,Field(max_length=10)]="day",user=Depends(require)):
    access.Policy(user).require("wifi:"+did)
    try:return energy.history(did,metric,period)
    except ValueError as e:raise HTTPException(400,str(e))

@router.get("/climate")
def climate_list(user=Depends(require)):
    return access.Policy(user).filter(climate.catalog())

@router.get("/climate/history")
def climate_history(did:Annotated[str,Field(max_length=300)],metric:Annotated[str,Field(max_length=80)]="temperature",period:Annotated[str,Field(max_length=10)]="day",user=Depends(require)):
    access.Policy(user).require(did)
    try:return climate.history(did,metric,period)
    except ValueError as e:raise HTTPException(400,str(e))
