#!/usr/bin/env python3
"""Validate project agent profiles and the canonical task registry (Python 3.11+)."""
import json
import pathlib
import tomllib
ROOT=pathlib.Path(__file__).resolve().parents[1]
roles={"coordinator","core","web","android","video","devices","automation","security","release"}
profiles={}
for p in sorted((ROOT/".codex/agents").glob("*.toml")):
    d=tomllib.loads(p.read_text(encoding="utf-8"))
    assert d["name"]==p.stem and d["name"] not in profiles,p
    assert isinstance(d["description"],str) and d["description"].strip(),p
    assert isinstance(d["developer_instructions"],str) and d["developer_instructions"].strip(),p
    profiles[d["name"]]=d
assert set(profiles)==roles,sorted(profiles)
config=tomllib.loads((ROOT/".codex/config.toml").read_text(encoding="utf-8"))
assert config["agents"]["enabled"] is True
assert config["agents"]["max_concurrent_threads_per_session"]==3
data=json.loads((ROOT/"management/TASKS.json").read_text(encoding="utf-8"))
assert data["schema_version"]==1
active=data["tasks"]
closed=data.get("closed_tasks",[])
assert all(t["status"]=="accepted" for t in closed)
assert all(t["status"]!="accepted" for t in active)
tasks=active+closed
ids={t["id"]:t for t in tasks}
assert len(ids)==len(tasks)
assert set(f"TS-{i:02d}" for i in range(1,37))<=set(ids)
statuses={"todo","partial","in_progress","blocked","implemented","tested","released","installed","awaiting_acceptance","accepted"}
for t in tasks:
    assert t["owner"] in roles and t["status"] in statuses,t
    assert t["priority"] in {"critical","high","medium","low"},t
    assert t["evidence"].strip() and t["title"].strip(),t
    assert len(set(t["depends_on"]))==len(t["depends_on"]),t
    assert all(x in ids and x!=t["id"] for x in t["depends_on"]),t
visiting=set();visited=set()
def visit(i):
    assert i not in visiting, f"Dependency cycle at {i}"
    if i in visited:return
    visiting.add(i)
    for x in ids[i]["depends_on"]:visit(x)
    visiting.remove(i);visited.add(i)
for i in ids:visit(i)
state=json.loads((ROOT/"management/STATUS.json").read_text(encoding="utf-8"))
assert state["schema_version"]==1
assert state["agent_runtime"]["limit"]==config["agents"]["max_concurrent_threads_per_session"]
print(f"PASS: {len(profiles)} Codex profiles, {len(active)} active tasks, {len(closed)} archived, valid dependency DAG, concurrency=3")
