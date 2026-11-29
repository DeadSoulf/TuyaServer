#!/usr/bin/env python3
"""Fail-closed advisory check for all registry packages in Cargo.lock.
Sends only public crate names and versions to OSV, never local project metadata.
Exit 0 means no reported matches, not a proof of security."""
import json, pathlib, sys, tomllib, urllib.request
path=pathlib.Path(sys.argv[1] if len(sys.argv)>1 else "Cargo.lock")
with path.open("rb") as f:
    pkgs=[p for p in tomllib.load(f)["package"] if p.get("source","").startswith("registry+")]
queries=[{"package":{"name":p["name"],"ecosystem":"crates.io"},"version":p["version"]} for p in pkgs]
findings=[]
for start in range(0,len(queries),100):
    batch=queries[start:start+100]
    request=urllib.request.Request("https://api.osv.dev/v1/querybatch",data=json.dumps({"queries":batch}).encode(),headers={"Content-Type":"application/json"})
    with urllib.request.urlopen(request,timeout=25) as r:
        results=json.load(r)["results"]
    if len(results)!=len(batch):raise RuntimeError("incomplete advisory response")
    for p,r in zip(pkgs[start:start+100],results):
        if r.get("vulns"):
            findings.append({"name":p["name"],"version":p["version"],"advisories":[v["id"] for v in r["vulns"]]})
print(json.dumps({"packages_checked":len(pkgs),"matches":findings}))
raise SystemExit(bool(findings))
