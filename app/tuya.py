import ipaddress, os, threading
from contextlib import contextmanager
import tinytuya
from tinytuya import scanner
from .db import event

NETWORKS=[ipaddress.ip_network(n.strip()) for n in os.getenv("TUYA_NETWORKS","").split(",") if n.strip()]
VERSIONS={"3.1","3.2","3.3","3.4","3.5"}
scan_lock=threading.Lock()
io_lock=threading.RLock()
def address_ok(value):
    try:
        ip=ipaddress.IPv4Address(value)
        return any(ip in n and ip not in (n.network_address,n.broadcast_address) for n in NETWORKS)
    except ValueError:
        return False

def discover():
    if not scan_lock.acquire(blocking=False):
        raise RuntimeError("Поиск уже запущен")
    try:
        found=scanner.devices(verbose=False,scantime=8,color=False,poll=False,forcescan=False,show_timer=False)
        result=[]
        for ip, d in found.items():
            if not isinstance(d,dict): continue
            addr=str(d.get("ip") or ip)
            did=str(d.get("gwId") or d.get("id") or "")
            if did and address_ok(addr):
                result.append({"id":did[:128],"address":addr,"version":str(d.get("version") or ""),"product":str(d.get("productKey") or "")[:128]})
        event(f"Поиск Tuya: обнаружено {len(result)}")
        return result
    finally:
        scan_lock.release()

@contextmanager
def connect_device(did,address,version,key):
    if not address_ok(address) or version not in VERSIONS:
        raise ValueError("Неподдерживаемый адрес или версия")
    d=tinytuya.Device(did,address,key,version=float(version),connection_timeout=3,connection_retry_limit=1,connection_retry_delay=1,send_retry_limit=0)
    try:
        yield d
    finally:
        d.close()

def checked_status(d):
    response=d.status()
    if not isinstance(response,dict) or not isinstance(response.get("dps"),dict):
        raise RuntimeError("Нет корректного ответа")
    return response["dps"]

def read_dps(did,address,version,key):
    with io_lock, connect_device(did,address,version,key) as d:
        return checked_status(d)

class StateChanged(RuntimeError):
    pass

class SwitchBlocked(RuntimeError):
    pass

def write_switch(did,address,version,key,dp,value,expected=None,guard=None):
    with io_lock, connect_device(did,address,version,key) as d:
        before=checked_status(d)
        if type(before.get(dp)) is not bool:
            raise ValueError("DP не является переключателем")
        if expected is not None and before[dp] is not expected:
            raise StateChanged("State changed before command")
        if before[dp] is value:
            return before
        if guard is not None:
            guard(before,value)
        d.set_value(int(dp),value)
        after=checked_status(d)
        if after.get(dp) is not value:
            raise RuntimeError("Команда не подтверждена устройством")
        return after
