"""Explicit household device permissions. Non-admin accounts deny by default."""
from . import db,auth,device_labels,yandex_selection,yandex_oauth,profiles,pilot,zigbee
from fastapi import HTTPException
import re

SOURCE=re.compile(r"^(?:wifi:[A-Za-z0-9_-]{1,128}|zigbee:[A-Za-z0-9_-]{1,128}/[A-Za-z0-9_-]{1,128}|yandex:[A-Za-z0-9_-]{1,128})$")

class Policy:
    def __init__(self,user):
        self.admin=user["role"]=="admin"
        self.role=user["role"]
        self.grants={}
        if not self.admin:
            with db.connect() as c:
                self.grants={r[0]:r[1] for r in c.execute("""SELECT source,level FROM family_access WHERE username=?
                    AND (source NOT LIKE 'yandex:%' OR substr(source,8) IN (SELECT cloud_id FROM yandex_visible))""",(user["username"],))}
    def view(self,source):
        return self.admin or source in self.grants
    def control(self,source):
        return self.admin or self.role=="operator" and self.grants.get(source)=="control"
    def require(self,source,control=False):
        if not (self.control(source) if control else self.view(source)):
            raise HTTPException(403,"Нет доступа к устройству")
    def filter(self,data,prefix=""):
        return {**data,"devices":[d for d in data["devices"] if self.view(prefix+d["id"])]}
    def favorites(self,data):
        return {"sources":[s for s in data["sources"] if self.view(s)]}

def catalog():
    labels=device_labels.all_labels()
    out=[]
    def add(source,name,location,switch):
        if SOURCE.fullmatch(source):
            out.append({"source":source,"name":name,"location":location,"switch_available":bool(switch)})
    with db.connect() as c:
        rows=[dict(r) for r in c.execute("SELECT id,name,address,version,category,model,product,local_key IS NOT NULL AS has_key FROM devices")]
    for r in rows:
        key="wifi:"+r["id"];d=device_labels.decorate(r,key,labels)
        add(key,d["display_name"],d["display_location"],pilot.allowed(r))
    for r in zigbee.inventory()["nodes"]:
        key="zigbee:"+r["gateway_id"]+"/"+r["cid"];d=device_labels.decorate(r,key,labels,r["name"] or r["cid"])
        add(key,d["display_name"],d["display_location"],r["relay_control"]["permitted"])
    # Cloud data are cached; do not revoke existing grants on a transient OAuth error.
    try:
        for r in yandex_selection.account()["devices"]:
            if r.get("visible") is not True:continue
            key="yandex:"+r["id"];d=device_labels.decorate(r,key,labels,default_location=r.get("room",""))
            add(key,d["display_name"],d["display_location"],False)
    except yandex_oauth.OAuthError:pass
    return sorted(out,key=lambda d:(d["location"].casefold(),d["name"].casefold(),d["source"]))

def listing(username):
    with db.connect() as c:
        r=auth.account(c,username)
        if not r or r["role"]=="admin":raise ValueError("Выберите члена семьи или гостя")
        grants={x[0]:x[1] for x in c.execute("SELECT source,level FROM family_access WHERE username=?",(username,))}
    return {"username":username,"role":r["role"],"revision":r["revision"],"grants":grants,"devices":catalog()}

def save(username,grants,revision,actor):
    if username==actor or username==auth.OWNER or len(grants)>2000:raise ValueError("Некорректная учётная запись или список")
    known={d["source"]:d for d in catalog()}
    with db.connect() as c:
        c.execute("BEGIN IMMEDIATE")
        r=auth.account(c,username)
        if not r or r["role"]=="admin":raise ValueError("Выберите члена семьи или гостя")
        if r["revision"]!=revision:raise ValueError("Права изменились. Откройте список заново.")
        old={x[0]:x[1] for x in c.execute("SELECT source,level FROM family_access WHERE username=?",(username,))}
        for source,level in grants.items():
            if not SOURCE.fullmatch(source) or level not in ("view","control"):raise ValueError("Некорректное разрешение")
            if level=="control" and r["role"]!="operator":raise ValueError("Гостю разрешён только просмотр")
            if source not in known and old.get(source)!=level:raise ValueError("Устройство недоступно")
            if level=="control" and not known.get(source,{}).get("switch_available") and old.get(source)!=level:raise ValueError("Управление устройством не разрешено сервером")
        c.execute("DELETE FROM family_access WHERE username=?",(username,))
        c.executemany("INSERT INTO family_access(username,source,level) VALUES(?,?,?)",[(username,k,v) for k,v in grants.items()])
        c.execute("UPDATE users SET revision=revision+1 WHERE username=?",(username,))
    db.event("Изменены права семьи: "+username+" · "+actor)
    return {"ok":True}
