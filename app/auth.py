import hashlib, hmac, secrets, time, threading
from .db import connect
from .config import DATA_DIR
from cryptography.fernet import Fernet

def password_hash(password):
    salt = secrets.token_bytes(16)
    return salt.hex()+":"+hashlib.scrypt(password.encode(), salt=salt, n=32768, r=8, p=1, maxmem=64*1024*1024).hex()

def verify(password):
    with connect() as db:
        row = db.execute("SELECT password FROM admin WHERE id=1").fetchone()
    if not row or len(password)>256:
        return False
    salt, expected = row[0].split(":")
    result = hashlib.scrypt(password.encode(), salt=bytes.fromhex(salt), n=32768,r=8,p=1,maxmem=64*1024*1024).hex()
    return hmac.compare_digest(result,expected)

def configured():
    with connect() as db:
        return bool(db.execute("SELECT 1 FROM admin WHERE id=1").fetchone())

def set_password(password):
    with connect() as db:
        db.execute("INSERT INTO admin VALUES (1,?) ON CONFLICT(id) DO UPDATE SET password=excluded.password",(password_hash(password),))

def cipher():
    p=DATA_DIR/"master.key"
    try:
        with p.open("xb") as f:
            f.write(Fernet.generate_key())
    except FileExistsError:
        pass
    return Fernet(p.read_bytes())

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

def issue():
    token=secrets.token_urlsafe(32)
    with lock:
        now=time.monotonic()
        for k,v in list(sessions.items()):
            if v<now: sessions.pop(k,None)
        sessions[token]=now+43200
    return token

def valid(token):
    with lock:
        return bool(token and sessions.get(token,0)>time.monotonic())

def revoke(token):
    with lock:
        sessions.pop(token,None)
