import ipaddress, os, threading, time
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

def read_sys_phase(did,address,version,key,wait_seconds=1.5):
    """Read-only request for an asynchronous metering report, never CONTROL."""
    from .profiles import decode_sys_phase
    with io_lock, connect_device(did,address,version,key) as d:
        d.set_socketPersistent(True)
        status=checked_status(d)
        if decode_sys_phase(status.get("6")):
            return status["6"],status.get("16")
        d.set_socketTimeout(0.5)
        deadline=time.monotonic()+min(5,max(0.5,wait_seconds))
        response=d.updatedps([6],nowait=True)
        while True:
            if isinstance(response,dict):
                values=response.get("dps")
                if isinstance(values,dict) and decode_sys_phase(values.get("6")):
                    if "16" in values and values["16"] is not status.get("16"):
                        return None
                    return values["6"],status.get("16")
                if "Error" in response or "Err" in response:
                    return None
            if time.monotonic()>=deadline:
                return None
            response=d.receive()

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
