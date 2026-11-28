"""Manage family accounts over a trusted local terminal/SSH without HTTP."""
from getpass import getpass
from . import auth,db

if __name__=="__main__":
    db.initialize()
    username=input("Логин члена семьи: ").strip()
    role={"1":"operator","2":"viewer","3":"admin"}.get(input("1 — Член семьи, 2 — Гость, 3 — Администратор семьи: ").strip())
    if not role:raise SystemExit("Недопустимая роль")
    password=getpass("Пароль (15+ символов): ")
    if password!=getpass("Повторите пароль: "):raise SystemExit("Пароли не совпадают")
    try:auth.save_user(username,role,True,password,actor="admin",create=True)
    except ValueError as e:raise SystemExit(str(e))
    db.event("Создана семейная учётная запись через локальный терминал: "+auth.normalize(username))
    print("Семейная учётная запись создана.")
