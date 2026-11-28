"""Conservative, product-ID matched local telemetry profiles."""
from datetime import datetime, timezone
import base64, binascii

SOURCE="https://github.com/make-all/tuya-local/blob/main/custom_components/tuya_local/devices/smartplugv2_energyv2.yaml"
PROFILE_ID="jdj6ccklup7btq3a"
# Observed model and exact product ID match the upstream profile.
METERS={
    "18":("Ток","A",1000),
    "19":("Мощность","W",10),
    "20":("Напряжение","V",10),
}
def matched(row):
    return row.get("product")==PROFILE_ID and row.get("model")=="TO-Q-SY1-JWT"

def control_dp(row):
    if matched(row):
        return "1"
    if row.get("category")=="dlq" and row.get("product")=="npz3qtdolailwnw3" and row.get("model")=="TO-Q-SYS-JWT":
        return "16"
    return None

def fresh(row):
    try:
        t=datetime.fromisoformat(row["checked_at"]).replace(tzinfo=timezone.utc)
        age=(datetime.now(timezone.utc)-t).total_seconds()
        return row.get("connection")=="online" and 0<=age<=90
    except (TypeError,ValueError,KeyError):return False

# Only explicit product/model matches. New profiles are telemetry-only.
KWS_SOURCE="https://github.com/make-all/tuya-local/issues/3531"
SYS_SOURCE="https://community.jeedom.com/t/disjoncteur-tongou-to-q-sys-aucune-remonte-dinfo/148816"
KWS_METERS={
    "135":("Общая мощность","W",1),
    "1":("Всего энергии","kWh",100),
    "107":("Частота","Hz",1),
    "125":("Напряжение A","V",100),
    "126":("Ток A","A",1000),
    "127":("Мощность A","W",1),
    "128":("Напряжение B","V",100),
    "129":("Ток B","A",1000),
    "130":("Мощность B","W",1),
    "131":("Напряжение C","V",100),
    "132":("Ток C","A",1000),
    "133":("Мощность C","W",1),
    "101":("Коэффициент мощности","",100),
    "102":("Энергия A","kWh",100),
    "104":("Энергия B","kWh",100),
    "105":("Энергия C","kWh",100),
}
SYS_METERS={"1":("Всего энергии","kWh",100),"32":("Частота","Hz",100),"131":("Температура корпуса","°C",10),"50":("Коэффициент мощности","",100)}
# The exact product's Tuya model schema is published in SYS_SOURCE (abilityId/typeSpec).
SYS_FIELDS={
 "6":("Измерения","Пакет напряжения, тока и мощности"),
 "11":("Учёт энергии","Предоплата"),"12":("Учёт энергии","Сброс остатка энергии"),
 "13":("Учёт энергии","Остаток энергии"),"14":("Учёт энергии","Пополнение энергии"),
 "16":("Управление","Состояние реле"),"34":("Устройство","Заводской сброс"),
 "37":("Измерения","Направление потока энергии"),
 "101":("Защита","Действие при малом остатке энергии"),
 "102":("Защита","Действие при перенапряжении"),"103":("Защита","Действие при пониженном напряжении"),
 "104":("Защита","Действие при сверхтоке"),"105":("Защита","Действие при превышении мощности"),
 "106":("Устройство","Пароль устройства"),"107":("Защита","Действие при перегреве"),
 "108":("Управление","Режим управления"),"109":("Устройство","Состояние связи модуля"),
 "110":("Управление","Последнее событие"),"111":("Устройство","Активная отправка данных"),
 "113":("Устройство","Возврат настроек по умолчанию"),
 "114":("Защита","Порог тока"),"115":("Защита","Верхний порог напряжения"),
 "116":("Защита","Нижний порог напряжения"),"118":("Защита","Порог температуры"),
 "119":("Защита","Порог мощности"),"120":("Учёт энергии","Порог малого остатка энергии"),
 "125":("Учёт энергии","Прямая энергия (отдельный регистр)"),
 "137":("Устройство","Интервал активной отправки данных"),
 "138":("Устройство","Циклический таймер (код)"),
 "140":("Экран","Яркость экрана"),"141":("Экран","Гашение экрана"),
 "142":("Управление","Состояние после подачи питания"),"143":("Экран","Ориентация экрана"),
 "144":("Защита","Автоповторное включение после сверхтока"),
 "145":("Защита","Автоповторное включение после превышения мощности"),
 "146":("Защита","Автоповторное включение после нарушения напряжения"),
}
SYS_UNITS={"13":(100,"кВт·ч"),"14":(100,"кВт·ч"),"114":(1,"А"),"115":(1,"В"),"116":(1,"В"),"118":(10,"°C"),"119":(1,"Вт"),"120":(1,"кВт·ч"),"125":(100,"кВт·ч"),"137":(1,"с")}
SYS_ENUMS={
 "37":{"forward":"К нагрузке","reverse":"В обратном направлении"},
 "108":{"Full_Control":"Локальное и удалённое","Local_Lock":"Локальная блокировка","Local_Mode":"Локальное","Remote_Mode":"Удалённое"},
 "109":{"online":"В сети","offline":"Не в сети"},
 "110":{"Normal":"Норма","Remote_ON":"Удалённое включение","Remote_OFF":"Удалённое выключение","Manual_ON":"Ручное включение","Manual_OFF":"Ручное выключение","Over_Current_Trip":"Отключение: сверхток","Over_Power_Trip":"Отключение: мощность","High_Temp_Trip":"Отключение: перегрев","Over_Voltage_Trip":"Отключение: перенапряжение","Under_Voltage_Trip":"Отключение: пониженное напряжение","Over_Current_Alarm":"Тревога: сверхток","Over_Power_Alarm":"Тревога: мощность","High_Temp_Alarm":"Тревога: перегрев","Over_Voltage_Alarm":"Тревога: перенапряжение","Under_Voltage_Alarm":"Тревога: пониженное напряжение","Restore_Default":"Возврат настроек","Electricity_Shortage":"Исчерпан остаток энергии","Electricity_Shortage_Alarm":"Малый остаток энергии","Timing_switch_ON":"Включение по таймеру","Timing_switch_OFF":"Выключение по таймеру","Electricity_Reset":"Сброс энергии","Overcurrent_Recloser":"Автовключение после сверхтока","Voltage_Recloser":"Автовключение после нарушения напряжения","Overpower_Recloser":"Автовключение после превышения мощности"},
 "142":{"off":"Выключено","on":"Включено","memory":"Последнее состояние"},
 "143":{"Forward":"Обычная","Reverse":"Перевёрнутая"},
}
SYS_PROTECTION={"Closed":"Отключено","Alarm":"Уведомление","Trip":"Отключение нагрузки"}
def sys_details(d):
    result=[]
    for dp,(group,label) in SYS_FIELDS.items():
        if dp not in d or dp in {"6","16","12","14","34","113","138"}:continue
        v=d[dp]
        if dp=="106":
            value="Скрыт"
        elif dp in SYS_UNITS and type(v) is int:
            scale,unit=SYS_UNITS[dp]
            value=f"{v/scale:g} {unit}"
        elif dp in {"101","102","103","104","105","107"} and isinstance(v,str):
            value=SYS_PROTECTION.get(v,v+" (неизвестное значение)")
        elif dp in SYS_ENUMS and isinstance(v,str):
            value=SYS_ENUMS[dp].get(v,v+" (неизвестное значение)")
        elif type(v) is bool:
            value="Включено" if v else "Выключено"
        else:
            value=str(v)
        result.append({"dp":dp,"group":group,"label":label,"value":value})
    return result
SYS_RAW_SOURCE="https://devices.esphome.io/devices/tongou-to-q-sys-jwt-power-meter/"
GATE_SOURCE="https://developer.tuya.com/en/docs/iot/s?id=K9gf7o5rkds8c"
def decode_sys_phase(value):
    if not isinstance(value,str) or len(value)!=12: return []
    try: b=base64.b64decode(value,validate=True)
    except (ValueError,binascii.Error): return []
    if len(b)!=8: return []
    return [
        {"dp":"6.voltage","label":"Напряжение","unit":"V","value":int.from_bytes(b[0:2],"big")/10},
        {"dp":"6.current","label":"Ток","unit":"A","value":int.from_bytes(b[2:5],"big")/1000},
        {"dp":"6.power","label":"Мощность","unit":"W","value":int.from_bytes(b[5:8],"big")},
    ]

SY1_LABELS={"1":"Состояние реле","17":"Показание энергии (не суммируется)","26":"Код неисправности","41":"Блокировка"}
def describe(row):
    d=row.get("dps") or {}
    kind="gateway" if row.get("category")=="wg2" else "unknown"
    meters={}
    labels={}
    relay_dp=None
    source=None
    summary=[]
    note=""
    provisional=False
    extra=[]
    details=[]
    if matched(row):
        kind="metering_breaker"
        meters=METERS
        labels=SY1_LABELS
        relay_dp="1"
        source=SOURCE
        summary=list(METERS)
    elif row.get("product")=="rw34oa0bvgg3arsh" and row.get("model")=="KWS-306WF":
        kind="three_phase_meter"
        meters=KWS_METERS
        labels={"10":"Код аварии","16":"Состояние реле","121":"Состояние счётчика"}
        relay_dp="16"
        source=KWS_SOURCE
        summary=["135","1","107"]
        note="Показания фаз в подробностях. Управление вводом отключено."
    elif row.get("product")=="npz3qtdolailwnw3" and row.get("model")=="TO-Q-SYS-JWT":
        kind="smart_meter"
        meters=SYS_METERS
        labels={dp:label for dp,(_,label) in SYS_FIELDS.items()}
        details=sys_details(d)
        relay_dp="16"
        source=SYS_SOURCE
        summary=["1","32","131"]
        extra=decode_sys_phase(d.get("6"))
        if extra:
            summary=["6.voltage","6.current","6.power"]
            note="Энергия, частота и температура — в подробностях."
        else:
            note="Нет свежего DP6. Напряжение, ток и мощность появятся после получения измерительного пакета."
    elif row.get("product")=="mm4hdd42e4kd6oh3" and row.get("model")=="CKM-T" and row.get("category")=="ckmkzq":
        kind="gate_candidate"
        provisional=True
        labels={"1":"Предположительно: команда контроллера","2":"Предположительно: таймер","3":"Предположительно: контактный датчик","4":"Предположительно: время движения","5":"Предположительно: таймер тревоги","12":"Предположительно: код тревоги"}
        note="Назначение DP предварительное. Положение ворот не подтверждено; управление отключено."
        if type(d.get("3")) is bool:
            details.append({"label":"DP3 — сигнал контакта (не проверен)","value":str(d["3"]).lower()})
        if isinstance(d.get("12"),str):
            details.append({"label":"DP12 — необработанный код","value":d["12"][:80]})

    labels={**labels,**{dp:meta[0] for dp,meta in meters.items()}}
    metrics=[]
    for dp,(label,unit,scale) in meters.items():
        v=d.get(dp)
        if type(v) is int and (v>=0 or (kind=="smart_meter" and dp in {"131","50"})):
            metrics.append({"dp":dp,"label":label,"unit":unit,"value":round(v/scale,3)})
    metrics.extend(extra)
    relay=d.get(relay_dp) if relay_dp and type(d.get(relay_dp)) is bool else None
    return {"matched":source is not None,"kind":kind,"fresh":fresh(row),"metrics":metrics,
            "summary_metrics":[m for m in metrics if m["dp"] in summary],
            "relay":relay,"source":source,"labels":labels,"note":note,
            "control_profile":control_dp(row) is not None,"provisional":provisional,"details":details,"reference_sources":([SYS_RAW_SOURCE] if kind=="smart_meter" else [GATE_SOURCE] if provisional else [])}
