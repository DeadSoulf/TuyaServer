"""Read-only synchronization, shared scheduler for background and manual requests."""
from datetime import datetime,timezone
import threading,time
from . import yandex_oauth

INTERVAL=120
MAX_BACKOFF=1800
_guard=threading.Lock()
_run=threading.Lock()
_state={"result":"waiting","last_attempt":None,"error":None,"failures":0,"next_attempt":None}
_due=0

def utc():
    return datetime.now(timezone.utc).isoformat(timespec="seconds")

def status():
    with _guard:return {**_state,"interval":INTERVAL}

def sync():
    global _due
    if not _run.acquire(blocking=False):raise yandex_oauth.OAuthError("Синхронизация уже выполняется")
    try:
        with _guard:_state.update(result="running",last_attempt=utc(),error=None)
        try:
            result=yandex_oauth.sync()
        except Exception as e:
            error=str(e) if isinstance(e,yandex_oauth.OAuthError) else "Ошибка синхронизации"
            with _guard:
                failures=_state["failures"]+1
                delay=min(MAX_BACKOFF,INTERVAL*2**min(failures,4))
                _due=time.monotonic()+delay
                _state.update(result="error",error=error,failures=failures,next_attempt=time.time()+delay)
            raise yandex_oauth.OAuthError(error) from None
        with _guard:
            _due=time.monotonic()+INTERVAL
            _state.update(result="ok",error=None,failures=0,next_attempt=time.time()+INTERVAL)
        return result
    finally:_run.release()

def worker(stop):
    while not stop.is_set():
        with _guard:due=_due
        if time.monotonic()>=due:
            try:
                if yandex_oauth.path("yandex_oauth.enc").exists():sync()
            except Exception:pass
        if stop.wait(5):return
