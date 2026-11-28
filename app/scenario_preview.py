"""Local scenario design and explicit simulations. No network or device commands."""
import json,time
from . import db,zigbee,device_labels

EVENTS={"click":"Одиночное нажатие","double_click":"Двойное нажатие","long_press":"Длительное нажатие"}
ACTIONS={"on":"Включить","off":"Выключить","toggle":"Переключить"}

def catalog():
    sources=[];targets=[];labels=device_labels.all_labels()
    for n in zigbee.inventory()["nodes"]:
        kind=n["profile"]["kind"]
        node_id=n["gateway_id"]+"/"+n["cid"]
        base={"id":node_id,"name":device_labels.named("zigbee:"+node_id,n["name"] or n["cid"],labels)}
        if kind in ("scene2","scene3"):
            sources.append({**base,"buttons":2 if kind=="scene2" else 3,"verified_events":False})
        if kind=="relay":
            targets.append(base)
    return {"sources":sources,"targets":targets,"events":EVENTS,"actions":ACTIONS,"mode":"simulation_only"}

def listing():
    with db.connect() as c:
        scenarios=[{"id":r["id"],"name":r["name"],"trigger":json.loads(r["trigger_json"]),"actions":json.loads(r["actions_json"])} for r in c.execute("SELECT * FROM scenario_drafts ORDER BY id")]
        tests=[{"id":r["id"],"ts":r["ts"],"scenario_id":r["scenario_id"],"name":r["name"],"result":json.loads(r["result_json"])} for r in c.execute("SELECT * FROM scenario_tests ORDER BY id DESC LIMIT 100")]
    return {"scenarios":scenarios,"tests":tests,"mode":"simulation_only"}

def validate(name,trigger,actions):
    inv=catalog()
    source=next((s for s in inv["sources"] if s["id"]==trigger["source"]),None)
    if not name.strip() or len(name)>100:raise ValueError("Укажите название сценария")
    if not source or type(trigger["button"]) is not int or not 1<=trigger["button"]<=source["buttons"] or trigger["event"] not in EVENTS:raise ValueError("Некорректное тестовое событие")
    targets={x["id"] for x in inv["targets"]}
    if not 1<=len(actions)<=20:raise ValueError("Добавьте от 1 до 20 действий")
    seen=set()
    for action in actions:
        if action["target"] not in targets or action["action"] not in ACTIONS:raise ValueError("Недоступная цель или действие")
        if action["target"] in seen:raise ValueError("Для каждого реле выберите одно действие")
        seen.add(action["target"])
    return inv

def save(name,trigger,actions,scenario_id=None):
    validate(name,trigger,actions)
    with db.connect() as c:
        c.execute("BEGIN IMMEDIATE")
        values=(name.strip(),json.dumps(trigger),json.dumps(actions))
        if scenario_id is None:
            if c.execute("SELECT COUNT(*) FROM scenario_drafts").fetchone()[0]>=100:raise ValueError("Не более 100 сценариев")
            scenario_id=c.execute("INSERT INTO scenario_drafts(name,trigger_json,actions_json) VALUES(?,?,?)",values).lastrowid
        elif c.execute("UPDATE scenario_drafts SET name=?,trigger_json=?,actions_json=? WHERE id=?",(*values,scenario_id)).rowcount!=1:raise ValueError("Сценарий не найден")
    return {"ok":True,"id":scenario_id}

def remove(scenario_id):
    with db.connect() as c:
        if c.execute("DELETE FROM scenario_drafts WHERE id=?",(scenario_id,)).rowcount!=1:raise ValueError("Сценарий не найден")
    return {"ok":True}

def simulate(scenario_id,button,event):
    with db.connect() as c:
        c.execute("BEGIN IMMEDIATE")
        r=c.execute("SELECT * FROM scenario_drafts WHERE id=?",(scenario_id,)).fetchone()
        if not r:raise ValueError("Сценарий не найден")
        trigger=json.loads(r["trigger_json"]);actions=json.loads(r["actions_json"])
        inv=validate(r["name"],trigger,actions)
        source=next(s for s in inv["sources"] if s["id"]==trigger["source"])
        if type(button) is not int or not 1<=button<=source["buttons"] or event not in EVENTS:raise ValueError("Некорректное тестовое событие")
        matched=button==trigger["button"] and event==trigger["event"]
        targets={x["id"]:x["name"] for x in inv["targets"]}
        result={"mode":"simulation_only","matched":matched,"source":source["name"],"button":button,"event":EVENTS[event],"planned":[{"name":targets[a["target"]],"label":ACTIONS[a["action"]]} for a in actions] if matched else [],"commands_sent":0}
        c.execute("INSERT INTO scenario_tests(ts,scenario_id,name,result_json) VALUES(?,?,?,?)",(int(time.time()),scenario_id,r["name"],json.dumps(result,ensure_ascii=False)))
        c.execute("DELETE FROM scenario_tests WHERE id < (SELECT MAX(id)-999 FROM scenario_tests)")
    return result
