"""Interactive enrollment on a trusted SSH terminal."""
import getpass,sys,time
from . import yandex_oauth as y

def main():
    if not sys.stdin.isatty() or not sys.stderr.isatty():
        print("Запустите команду в интерактивном SSH-терминале.")
        return 1
    cid=input("Client ID: ").strip()
    secret=getpass.getpass("Client Secret (ввод скрыт): ").strip()
    if not secret or len(secret)>512:raise y.OAuthError("Проверьте Client Secret")
    d=y.start(cid)
    print("\nОткройте https://oauth.yandex.ru/device")
    print("Введите код:",d["user_code"],flush=True)
    print("Разрешите доступ только к просмотру умного дома. Не закрывайте терминал.")
    deadline=time.monotonic()+d["expires_in"]
    interval=d["interval"]
    while time.monotonic()+interval<deadline:
        time.sleep(interval)
        try:reply=y.exchange(cid,secret,d["device_code"])
        except y.OAuthError as e:
            if str(e)=="authorization_pending":continue
            if str(e)=="slow_down":interval+=5;continue
            raise
        count=y.install(cid,secret,reply)
        print("Авторизация завершена. Устройств импортировано:",count)
        return 0
    print("Срок кода истёк. Запустите команду заново.")
    return 1

if __name__=="__main__":
    try:sys.exit(main())
    except y.OAuthError as e:print("Ошибка:",str(e),file=sys.stderr);sys.exit(1)
    except KeyboardInterrupt:print("\nАвторизация отменена.");sys.exit(1)
    except Exception:print("Ошибка локального сохранения или подключения.",file=sys.stderr);sys.exit(1)
