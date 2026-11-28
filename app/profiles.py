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
SYS_METERS={"1":("Всего энергии","kWh",100),"32":("Частота","Hz",100),"131":("Температура корпуса","°C",10)}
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
        labels={"6":"Пакет измерений фазы (Raw)","16":"Состояние реле","11":"Режим предоплаты","13":"Баланс энергии","142":"Режим реле после питания"}
        relay_dp="16"
        source=SYS_SOURCE
        summary=list(SYS_METERS)
        extra=decode_sys_phase(d.get("6"))
        if extra:
            summary=["6.voltage","6.current","6.power"]
            note="Энергия, частота и температура — в подробностях."
        else:
            note="DP6 не получен. Ток, напряжение и мощность недоступны."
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
        if type(v) is int and (v>=0 or (kind=="smart_meter" and dp=="131")):
            metrics.append({"dp":dp,"label":label,"unit":unit,"value":round(v/scale,3)})
    metrics.extend(extra)
    relay=d.get(relay_dp) if relay_dp and type(d.get(relay_dp)) is bool else None
    return {"matched":source is not None,"kind":kind,"fresh":fresh(row),"metrics":metrics,
            "summary_metrics":[m for m in metrics if m["dp"] in summary],
            "relay":relay,"source":source,"labels":labels,"note":note,
            "control_profile":control_dp(row) is not None,"provisional":provisional,"details":details,"reference_sources":([SYS_RAW_SOURCE] if kind=="smart_meter" else [GATE_SOURCE] if provisional else [])}
