from getpass import getpass
from .db import initialize
from .auth import set_password
if __name__=="__main__":
    initialize()
    p=getpass("Новый пароль администратора (12+ символов): ")
    if not 12<=len(p)<=256 or p!=getpass("Повторите пароль: "):
        raise SystemExit("Пароли не совпадают или не подходят по длине")
    set_password(p)
    print("Пароль сохранён. Перезапустите службу для завершения всех старых сессий.")
