"""Zigbee inventory profiles; interpret only observed and documented DP mappings."""
from datetime import datetime,timezone

PROFILES={
 "rzeSU2h9uoklxEwq":("sj","water","Датчик протечки",["Протечка","Заряд батареи"],"https://developer.tuya.com/en/docs/iot/s?id=K9gf48ml3r38c"),
 "up3pngle":("ywbj","smoke","Датчик дыма",["Состояние дыма","Заряд батареи"],"https://developer.tuya.com/en/docs/iot/s?id=K9gf48r5i2iiy"),
 "LnAjU2Xj3hTvIHQ1":("kg","relay","Одноканальное реле",["Реле"],""),
 "tzvbimpq":("wxkg","scene2","Двухкнопочный пульт",["Кнопка 1","Кнопка 2","Заряд батареи"],"https://developer.tuya.com/en/docs/iot/s?id=Kbeoa9fkv6brp"),
 "sj7jbgks":("wxkg","scene3","Трёхкнопочный пульт",["Кнопка 1","Кнопка 2","Кнопка 3","Заряд батареи"],"https://developer.tuya.com/en/docs/iot/s?id=Kbeoa9fkv6brp"),
 "vtA4pDd6PLUZzXgZ":("wsdcg","climate","Термометр и гигрометр",["Температура","Влажность","Заряд батареи"],"https://github.com/make-all/tuya-local/issues/4230"),
}

def describe(n,now=None):
    item=PROFILES.get(n.get("product"))
    if not item or item[0]!=n.get("category"):
        return {"kind":"unknown","title":"Неизвестный профиль","metrics":[],"unmapped":list(n.get("dps") or {}),"expected":[],"fresh":False,"note":"Точная модель не подтверждена","source":"","control":False}
    _,kind,title,expected,source=item
    d=n.get("dps") or {}
    metrics=[]
    used=set()
    def metric(dp,label,value,unit=""):
        metrics.append({"dp":dp,"label":label,"value":value,"unit":unit});used.add(dp)
    if kind=="relay" and type(d.get("1")) is bool:
        metric("1","Реле (DP1)", "Включено" if d["1"] else "Выключено")
    if kind=="climate":
        for dp,label,unit,lo,hi in (("103","Температура","°C",-20,60),("101","Влажность","%",0,100),("102","Заряд батареи","%",0,100)):
            value=d.get(dp)
            if type(value) is int and lo<=value<=hi:metric(dp,label,value,unit)
    fresh=False
    if n.get("read_result")=="ok" and n.get("online")==1 and n.get("read_at"):
        try:
            ts=datetime.fromisoformat(n["read_at"]).replace(tzinfo=timezone.utc)
            age=((now or datetime.now(timezone.utc))-ts).total_seconds()
            fresh=0<=age<=180
        except (ValueError,TypeError):pass
    if kind in ("smoke","water"):
        note="Состояние тревоги не расшифровано. Нельзя считать датчик безопасным по этим данным."
    elif kind in ("scene2","scene3"):
        note="Нажатия являются событиями, а не положением выключателя. DP пока не расшифрованы."
    elif kind=="relay":
        note="DP1 читается локально. Ручные команды доступны только после индивидуального допуска; физическая работа требует стендовой проверки."
    else:
        note="Карта DP по совпадающему Product ID; заряд вне 0–100 не интерпретируется как процент. Сверьте температуру с экраном датчика."
    return {"kind":kind,"title":title,"metrics":metrics,"unmapped":[dp for dp in d if dp not in used],"expected":expected,"fresh":fresh,"note":note,"source":source,"control":False}
