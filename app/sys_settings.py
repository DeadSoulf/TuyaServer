"""Factory-schema settings for the exact TO-Q-SYS-JWT product, no generic DP writes."""
from . import profiles,pilot,registry,tuya,db

def number(group,label,lo,hi,unit="",scale=1,safety=False):
    return dict(group=group,label=label,kind="number",minimum=lo,maximum=hi,unit=unit,scale=scale,safety=safety)
def enum(group,label,options,safety=False):
    return dict(group=group,label=label,kind="enum",options=options,safety=safety)
def flag(group,label,safety=False):
    return enum(group,label,[(False,"Выключено"),(True,"Включено")],safety)
MODES=[("Closed","Отключено"),("Alarm","Уведомление"),("Trip","Отключение нагрузки")]
FIELDS={
 "114":number("Защита","Порог тока",1,50,"А",safety=True),
 "115":number("Защита","Верхний порог напряжения",100,280,"В",safety=True),
 "116":number("Защита","Нижний порог напряжения",100,280,"В",safety=True),
 "118":number("Защита","Порог температуры",-250,800,"°C",10,True),
 "119":number("Защита","Порог мощности",5,12500,"Вт",safety=True),
 "102":enum("Защита","Перенапряжение",MODES,True),
 "103":enum("Защита","Пониженное напряжение",MODES,True),
 "104":enum("Защита","Сверхток",MODES,True),
 "105":enum("Защита","Превышение мощности",MODES,True),
 "107":enum("Защита","Перегрев",MODES,True),
 "140":number("Экран","Яркость",1,5),
 "141":flag("Экран","Гашение экрана"),
 "143":enum("Экран","Ориентация",[("Forward","Обычная"),("Reverse","Перевёрнутая")]),
 "111":flag("Передача данных","Активная передача"),
 "137":number("Передача данных","Интервал",60,600,"с"),
 "101":enum("Учёт энергии","Уведомление о малом остатке",MODES[:2]),
 "120":number("Учёт энергии","Порог малого остатка",10,500,"кВт·ч"),
 "142":enum("Восстановление питания","Состояние после подачи питания",[("off","Выключено"),("on","Включено"),("memory","Последнее состояние")],True),
 "144":flag("Восстановление питания","Автовключение после сверхтока",True),
 "145":flag("Восстановление питания","Автовключение после превышения мощности",True),
 "146":flag("Восстановление питания","Автовключение после нарушения напряжения",True),
}
class Denied(ValueError):pass
class Conflict(ValueError):pass
class Unconfirmed(RuntimeError):pass
def eligible(r):
    return bool(r and profiles.control_dp(r)=="16" and pilot.allowed(r))
def valid(s,v):
    if s["kind"]=="number":
        return type(v) is int and s["minimum"]<=v<=s["maximum"]
    return any(type(v) is type(k) and v==k for k,_ in s["options"])
def fields(dps):
    return [{"dp":dp,**s,"value":dps[dp]} for dp,s in FIELDS.items() if dp in dps and valid(s,dps[dp])]
def validate(dp,value,expected,before):
    s=FIELDS.get(dp)
    if not s or not valid(s,value) or not valid(s,expected):
        raise ValueError("Параметр или значение вне заводского диапазона")
    if dp not in before or not valid(s,before[dp]) or before[dp]!=expected:
        raise Conflict("Значение изменилось. Обновите настройки.")
    if s["safety"] and before.get("16") is not False:
        raise Conflict("Для изменения защиты или восстановления питания сначала безопасно выключите нагрузку.")
    if dp in {"102","103","104","105","107"} and [k for k,_ in MODES].index(value)<[k for k,_ in MODES].index(expected):
        raise Denied("Ослабление действующей защиты выполняется только на самом устройстве.")
    if dp in {"114","115","116","118","119"}:
        paired={"114":"104","115":"102","116":"103","118":"107","119":"105"}[dp]
        mode=before.get(paired)
        if mode not in {"Closed","Alarm","Trip"}:raise Conflict("Неизвестный режим защиты")
        if mode=="Trip" and (value<expected if dp=="116" else value>expected):
            raise Denied("Ослабление действующего порога отключения выполняется на самом устройстве.")
    if dp=="115" and (type(before.get("116")) is not int or value<=before["116"]):raise ValueError("Верхний порог должен превышать нижний")
    if dp=="116" and (type(before.get("115")) is not int or value>=before["115"]):raise ValueError("Нижний порог должен быть меньше верхнего")
    if dp=="142" and value!=expected and value!="off":raise Denied("Разрешено только безопасное восстановление в выключенном состоянии.")
    if dp in {"144","145","146"} and value is True and expected is False:raise Denied("Включение автоматического повторного включения только на устройстве.")
def read(did):
    with registry.registry_lock:
        r=registry.row(did)
        if not eligible(r):raise Denied("Настройки этого устройства не разрешены")
        dps=registry.refresh(did)
        return {"fields":fields(dps),"relay":dps.get("16")}
def write(did,dp,value,expected):
    with registry.registry_lock:
        r=registry.row(did)
        if not eligible(r):raise Denied("Настройки этого устройства не разрешены")
        if dp not in FIELDS or not valid(FIELDS[dp],value) or not valid(FIELDS[dp],expected):
            raise ValueError("Недопустимый параметр или значение")
        with tuya.io_lock,tuya.connect_device(*registry.unpack(r)) as d:
            before=tuya.checked_status(d)
            registry.mark(did,before)
            validate(dp,value,expected,before)
            if value==expected:return {"fields":fields(before),"relay":before.get("16")}
            db.event("Настройка TO-Q-SYS-JWT: "+did+" DP "+dp)
            try:
                d.set_value(int(dp),value)
                after=tuya.checked_status(d)
            except Exception as e:
                db.event("Настройка не подтверждена: "+did+" DP "+dp)
                raise Unconfirmed("Запись не подтверждена; обновите настройки перед повтором.") from e
            registry.mark(did,after)
            if not valid(FIELDS[dp],after.get(dp)) or after[dp]!=value:
                raise Unconfirmed("Устройство не подтвердило новое значение. Обновите настройки.")
            if after.get("16") is not before.get("16"):
                db.event("Изменилось состояние реле при настройке: "+did)
                raise Unconfirmed("Состояние реле изменилось. Проверьте нагрузку.")
            db.event("Настройка подтверждена: "+did+" DP "+dp)
            return {"fields":fields(after),"relay":after.get("16")}
