"""Read-only Yandex Station LAN diagnostics. No authentication or playback commands."""
import json,socket,struct,time,threading
from datetime import datetime,timezone
from .config import DATA_DIR
from . import tuya
lock=threading.Lock()
SERVICE=b'\x09_yandexio\x04_tcp\x05local\x00'
def configuration():
    try:
        data=json.loads((DATA_DIR/"yandex_station.json").read_text())
        host=data.get("host")
        if not isinstance(host,str) or not tuya.address_ok(host):raise ValueError("invalid host")
        return {"configured":True,"host":host,"name":"Яндекс Станция Мини 3 Про","port":1961,"control":False}
    except (OSError,ValueError,AttributeError,TypeError):
        return {"configured":False,"control":False}
def mdns_reply(host,timeout=3):
    query=struct.pack('!HHHHHH',0,0,1,0,0,0)+SERVICE+struct.pack('!HH',12,0x8001)
    deadline=time.monotonic()+timeout
    with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as sock:
        sock.bind(('',0))
        sock.setsockopt(socket.IPPROTO_IP,socket.IP_MULTICAST_TTL,1)
        sock.sendto(query,('224.0.0.251',5353))
        while time.monotonic()<deadline:
            sock.settimeout(max(.01,deadline-time.monotonic()))
            try: data,addr=sock.recvfrom(8192)
            except socket.timeout:return False
            if addr[0]==host and addr[1]==5353 and len(data)>=12 and data[2]&0x80 and b'_yandexio' in data.lower():
                return True
    return False
def diagnose():
    if not lock.acquire(blocking=False):raise RuntimeError("Проверка уже выполняется")
    try:
        config=configuration()
        if not config["configured"]:raise ValueError("Станция не настроена")
        try:
            with socket.create_connection((config["host"],1961),timeout=2):tcp=True
        except OSError:tcp=False
        try: mdns=mdns_reply(config["host"])
        except OSError:mdns=False
        return {**config,"tcp_reachable":tcp,"mdns_reply":mdns,"checked_at":datetime.now(timezone.utc).isoformat(timespec="seconds"),"authenticated":False,"zigbee_access":False}
    finally:lock.release()
