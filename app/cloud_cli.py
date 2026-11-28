"""Run only in a trusted SSH session. Cloud credentials are never written to disk."""
import getpass, json, logging, signal, sys
from . import db, cloud

def main():
    logging.disable(logging.CRITICAL)
    db.initialize()
    print("Tuya Cloud: разовый импорт, только совпадающие локальные устройства.")
    print("Регионы:",", ".join(sorted(cloud.REGIONS)))
    region=input("Регион проекта: ").strip().lower()
    device_id=input("Device ID одного устройства из локального реестра: ").strip()
    access_id=getpass.getpass("Access ID / Client ID: ").strip()
    access_secret=getpass.getpass("Access Secret / Client Secret: ").strip()
    if not access_id or not access_secret: raise SystemExit("Пустые данные проекта")
    def timeout(*args): raise TimeoutError()
    signal.signal(signal.SIGALRM,timeout)
    signal.alarm(180)
    try:
        print(json.dumps(cloud.synchronize(region,access_id,access_secret,device_id),ensure_ascii=False))
    except Exception:
        print("Импорт не завершён. Проверьте регион, доступ к API, привязку аккаунта и Device ID.",file=sys.stderr)
        return 1
    finally:
        signal.alarm(0)
    print("Готово. Обновите страницу TuyaServer.")
    return 0
if __name__=="__main__": raise SystemExit(main())
