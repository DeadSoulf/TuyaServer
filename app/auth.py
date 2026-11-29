import hashlib, hmac, secrets, time, threading, re, os, stat, tempfile
from .db import connect
from .config import DATA_DIR
from cryptography.fernet import Fernet

HASH_PREFIX="scrypt-v2"
def password_hash(password):
    salt=secrets.token_bytes(16)
    return HASH_PREFIX+":"+salt.hex()+":"+hashlib.scrypt(password.encode(),salt=salt,n=32768,r=8,p=3,maxmem=64*1024*1024).hex()

ROLES={"admin","operator","viewer"}
OWNER="admin"

def verify_hash(password, stored):
    if len(password)>256:return False
    try:
        parts=stored.split(":")
        if len(parts)==3 and parts[0]==HASH_PREFIX:_,salt,expected=parts;p=3
        elif len(parts)==2:salt,expected=parts;p=1
        else:return False
        if not re.fullmatch(r"[0-9a-f]{32}",salt) or not re.fullmatch(r"[0-9a-f]{128}",expected):return False
        result=hashlib.scrypt(password.encode(),salt=bytes.fromhex(salt),n=32768,r=8,p=p,maxmem=64*1024*1024).hex()
        return hmac.compare_digest(result,expected)
    except (ValueError,TypeError):return False

def account(c,username):
    if username==OWNER:
        r=c.execute("SELECT password FROM admin WHERE id=1").fetchone()
        return {"username":OWNER,"role":"admin","enabled":True,"password":r[0],"revision":0} if r else None
    r=c.execute("SELECT username,role,enabled,password,revision FROM users WHERE username=?",(username,)).fetchone()
    return dict(r) if r else None

def public_account(r):
    return {"username":r["username"],"role":r["role"],"enabled":bool(r["enabled"]),"owner":r["username"]==OWNER}

def normalize(username):
    return username.strip().lower()

def verify(password):
    with connect() as c:
        r=account(c,OWNER)
    return bool(r and verify_hash(password,r["password"]))

def authenticate(username,password,secure=False,audience='web'):
    if audience not in ('web','mobile') or (audience=='mobile' and not secure):return None
    username=normalize(username)
    with connect() as c:r=account(c,username)
    # Unknown/disabled names still incur one scrypt computation.
    stored=r["password"] if r else HASH_PREFIX+":"+"0"*32+":"+"0"*128
    valid_password=verify_hash(password,stored)
    if not r or not r["enabled"] or not valid_password:return None
    if not stored.startswith(HASH_PREFIX+":"):
        new=password_hash(password)
        with connect() as c:
            c.execute("BEGIN IMMEDIATE")
            current=account(c,username)
            if not current or not current["enabled"] or current["password"]!=stored or current["revision"]!=r["revision"]:return None
            if username==OWNER:c.execute("UPDATE admin SET password=? WHERE id=1",(new,))
            else:c.execute("UPDATE users SET password=? WHERE username=?",(new,username))
            r["password"]=new
    token=secrets.token_urlsafe(32)
    with lock:
        now=time.monotonic()
        for k,v in list(sessions.items()):
            if v[0]<=now:sessions.pop(k,None)
        if len(sessions)>=512:sessions.pop(min(sessions,key=lambda k:sessions[k][0]),None)
        sessions[token_digest(token)]=(now+43200,username,r["revision"],password_digest(r["password"]),bool(secure),audience)
    return token,public_account(r)

def list_users():
    with connect() as c:
        owner=account(c,OWNER)
        rows=[public_account(r) for r in c.execute("SELECT username,role,enabled FROM users ORDER BY username")]
    return ([public_account(owner)] if owner else [])+rows

def save_user(username,role,enabled,password,actor,create=False):
    username=normalize(username)
    if not re.fullmatch(r"[a-z0-9][a-z0-9_.-]{2,39}",username) or username==OWNER or username==actor:
        raise ValueError("Недопустимое имя или изменение собственной/основной учётной записи")
    if role not in ROLES or type(enabled) is not bool:raise ValueError("Некорректная роль или состояние")
    if (create or password) and not 15<=len(password)<=256:raise ValueError("Пароль: от 15 до 256 символов")
    hashed=password_hash(password) if password else None
    with connect() as c:
        c.execute("BEGIN IMMEDIATE")
        r=account(c,username)
        if create:
            if r:raise ValueError("Пользователь уже существует")
            c.execute("INSERT INTO users(username,role,enabled,password,revision) VALUES(?,?,?,?,1)",(username,role,int(enabled),hashed))
        else:
            if not r:raise ValueError("Пользователь не найден")
            c.execute("UPDATE users SET role=?,enabled=?,password=COALESCE(?,password),revision=revision+1 WHERE username=?",(role,int(enabled),hashed,username))
            if role!=r["role"]:
                # Never silently restore former control grants on promotion.
                if "admin" in (role,r["role"]):c.execute("DELETE FROM family_access WHERE username=?",(username,))
                elif role=="viewer":c.execute("UPDATE family_access SET level='view' WHERE username=?",(username,))
    with lock:
        for k,v in list(sessions.items()):
            if v[1]==username:sessions.pop(k,None)
    return {"ok":True}
def configured():
    with connect() as db:
        return bool(db.execute("SELECT 1 FROM admin WHERE id=1").fetchone())

def set_password(password):
    with connect() as db:
        db.execute("INSERT INTO admin VALUES (1,?) ON CONFLICT(id) DO UPDATE SET password=excluded.password",(password_hash(password),))

cipher_lock=threading.Lock()
def cipher():
    p=DATA_DIR/"master.key"
    with cipher_lock:
        if not p.exists():
            # Refuse to silently replace a missing encryption key for existing secrets.
            with connect() as c:
                has_devices=c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='devices'").fetchone()
                existing=has_devices and c.execute("SELECT 1 FROM devices WHERE local_key IS NOT NULL LIMIT 1").fetchone()
            if existing or any(DATA_DIR.glob("*.enc")):raise RuntimeError("Ключ хранилища отсутствует; требуется восстановление резервной копии")
            fd,tmp=tempfile.mkstemp(dir=DATA_DIR,prefix=".master-")
            try:
                with os.fdopen(fd,"wb") as out:
                    out.write(Fernet.generate_key());out.flush();os.fsync(out.fileno())
                try:os.link(tmp,p)
                except FileExistsError:pass
            finally:os.unlink(tmp)
        fd=os.open(p,os.O_RDONLY|os.O_NOFOLLOW)
        with os.fdopen(fd,"rb") as key_file:
            st=os.fstat(key_file.fileno())
            if not stat.S_ISREG(st.st_mode) or st.st_uid!=os.getuid() or st.st_mode&0o077:raise RuntimeError("Небезопасные права ключа хранилища")
            return Fernet(key_file.read(128))

sessions={}
attempts=[]
lock=threading.Lock()
def permit_login():
    with lock:
        now=time.monotonic()
        attempts[:]=[t for t in attempts if now-t<60]
        if len(attempts)>=8: return False
        attempts.append(now)
        return True

def token_digest(token):
    return hashlib.sha256((token or "").encode()).hexdigest()

def password_digest(stored):
    return hashlib.sha256(stored.encode()).hexdigest()

def principal(token,secure=None,audience="web"):
    if not token or len(token)>128:return None
    with lock:
        s=sessions.get(token_digest(token))
        if not s or s[0]<=time.monotonic() or s[5]!=audience or (secure is not None and s[4]!=secure):return None
    with connect() as c:r=account(c,s[1])
    if not r or not r["enabled"] or r["revision"]!=s[2] or not hmac.compare_digest(password_digest(r["password"]),s[3]):
        revoke(token);return None
    return public_account(r)

def valid(token):
    return principal(token) is not None

def revoke(token):
    if token:
        with lock:sessions.pop(token_digest(token),None)

def revoke_mobile(username=None):
    with lock:
        keys=[k for k,v in sessions.items() if v[5]=="mobile" and (username is None or v[1]==username)]
        for k in keys:sessions.pop(k,None)
    return len(keys)
