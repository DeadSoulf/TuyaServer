#!/usr/bin/env python3
"""Prepare (never install) one explicitly approved Tuya Edge pilot.
No local keys, network probes, physical actions, or router changes.
Input: private JSON list of exact node/site/MAC/address/native device ID.
Output: private matched Hub/Core/agent bindings and a scoped RouterOS rule patch.
"""
import argparse
import fcntl
import hashlib
import ipaddress
import json
import os
import pathlib
import re
import stat
import time

ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,47}\Z")
DID = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,127}\Z")
MAC = re.compile(r"(?:[0-9A-F]{2}:){5}[0-9A-F]{2}\Z")
RFC1918 = tuple(ipaddress.ip_network(x) for x in ("10.0.0.0/8","172.16.0.0/12","192.168.0.0/16"))
TAG = "TuyaServer-Edge01-Tuya-v1"
OWNER = "TuyaServer-Edge01-v011"
LIST = "edge01-tuya-approved"

def read_private(p, limit=256*1024):
    fd=os.open(p,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK)
    with os.fdopen(fd,"rb") as f:
        s=os.fstat(fd)
        if not stat.S_ISREG(s.st_mode) or s.st_mode&0o077 or s.st_size>limit or s.st_uid!=os.geteuid():
            raise ValueError("Expected private regular file")
        b=f.read(limit+1)
        if len(b)>limit:raise ValueError("Oversized configuration")
        return json.loads(b)

def prepare(spec, registry, inventories, local_networks, now):
    if not isinstance(spec,list) or not 1<=len(spec)<=128:
        raise ValueError("Expected one or more explicitly approved devices")
    local=[ipaddress.ip_network(s) for s in local_networks]
    if not local:raise ValueError("Explicit local networks required")
    hub,core,agent=[],[],[]
    ids,addresses,macs,nodes=set(),set(),set(),set()
    for r in spec:
        if not isinstance(r,dict) or set(r)!={"node","site","mac","address","device_id"}:
            raise ValueError("Invalid selection")
        node,site,mac,did=r["node"],r["site"],r["mac"],r["device_id"]
        if not all(isinstance(a,str) for a in (node,site,mac,did)) or not ID.fullmatch(node) or not ID.fullmatch(site) or not MAC.fullmatch(mac) or mac=="00:00:00:00:00:00" or int(mac[:2],16)&1 or not DID.fullmatch(did):
            raise ValueError("Invalid selection identity")
        ip=ipaddress.IPv4Address(r["address"])
        if not any(ip in n for n in RFC1918) or any(ip in n for n in local) or str(ip)!=r["address"]:
            raise ValueError("Private nonoverlapping remote address required")
        reg=registry.get(node,{})
        if reg.get("Node")!=node or reg.get("Site")!=site or reg.get("Revoked") is not False or not isinstance(reg.get("Seen"),int) or not 0<=now-reg["Seen"]<=180:
            raise ValueError("Remote node not freshly authenticated")
        saved=inventories.get(site,{})
        obs=saved.get(mac,{})
        if obs.get("node")!=node or obs.get("site")!=site or obs.get("mac")!=mac or obs.get("ip")!=str(ip) or obs.get("state")!="added":
            raise ValueError("Selection does not match saved Edge inventory")
        if any(other.get("state")=="added" and other.get("ip")==str(ip) and other.get("mac")!=mac for other in saved.values()):
            raise ValueError("Conflicting saved address")
        if did in ids or ip in addresses or (site,mac) in macs:raise ValueError("Conflicting native route")
        ids.add(did);addresses.add(ip);macs.add((site,mac));nodes.add((node,site))
        binding="tuya-"+hashlib.sha256(("\0".join((node,site,mac,did))).encode()).hexdigest()[:24]
        agent.append({"id":binding,"mac":mac,"ip":str(ip)})
        hub.append(dict(agent[-1],node=node,site=site))
        core.append({"device_id":did,"binding_id":binding,"node":node,"site":site,"mac":mac,"address":str(ip)})
    if len(nodes)!=1:raise ValueError("This RouterOS replacement is scoped to one approved agent")
    return {"bindings":hub},{"routes":core},{"bindings":agent}

def router_rules(bindings):
    # The patch deliberately targets the existing pilot's owned bridge and
    # existing drop anchors. It does not name or change global policies.
    start=f'''# Address-scoped Tuya access; verify signed agent/config and dry-run first.
{{
 :local tag "{TAG}"
 :local old "{OWNER}"
 :local allowed "{LIST}"
 :if ([:len [/interface/find where name="br-edge01" and comment=$old]] != 1) do={{ :error "Expected owned Edge bridge" }}
 :if ([:len [/interface/find where name="bridge" and running]] != 1) do={{ :error "Expected LAN bridge" }}
 :if (([:len [/ip/firewall/filter/find where comment=$tag]] + [:len [/ip/firewall/nat/find where comment=$tag]] + [:len [/ip/firewall/address-list/find where list=$allowed]]) != 0) do={{ :error "Existing Tuya rules, backup and rollback first" }}
 :local forwardDrop [/ip/firewall/filter/find where chain=forward and in-interface="br-edge01" and action=drop and comment=$old]
 :local reverseDrop [/ip/firewall/filter/find where chain=forward and out-interface="br-edge01" and action=drop and comment=$old]
 :if (([:len $forwardDrop] != 1) || ([:len $reverseDrop] != 1)) do={{ :error "Owned drop anchors missing" }}
 :local natRules [/ip/firewall/nat/find where !dynamic and !disabled]
 :if ([:len $natRules] = 0) do={{ :error "No existing NAT anchor" }}
'''
    for i,b in enumerate(bindings):
        ip,mac=b["ip"],b["mac"]
        start+=f''' :local bound{i} [/ip/dhcp-server/lease/find where active-address={ip} and active-mac-address="{mac}" and status="bound"]
 :local arp{i} [/ip/arp/find where address={ip} and mac-address="{mac}" and interface="bridge" and complete and !disabled]
 :if (([:len $bound{i}] = 0) && ([:len $arp{i}] = 0)) do={{ :error "Approved identity not currently in LAN inventory" }}
 :foreach a in=[/ip/address/find] do={{ :local addr [/ip/address/get $a address]; :if ([:pick $addr 0 [:find $addr "/"]] = "{ip}") do={{ :error "Router address not a device" }} }}
'''
    for b in bindings:start+=f' /ip/firewall/address-list/add list=$allowed address={b["ip"]}/32 comment=$tag\n'
    start+=''' /ip/firewall/filter/add chain=forward in-interface=br-edge01 out-interface=bridge src-address=172.31.250.2 dst-address-list=$allowed protocol=tcp dst-port=6668 connection-state=new,established action=accept place-before=$forwardDrop comment=$tag
 /ip/firewall/filter/add chain=forward in-interface=bridge out-interface=br-edge01 src-address-list=$allowed dst-address=172.31.250.2 protocol=tcp src-port=6668 connection-state=established action=accept place-before=$reverseDrop comment=$tag
 /ip/firewall/nat/add chain=srcnat src-address=172.31.250.2 dst-address-list=$allowed out-interface=bridge protocol=tcp dst-port=6668 action=masquerade place-before=[:pick $natRules 0] comment=$tag
 :put "Only approved TCP 6668 routes enabled; verify with read-only authenticated driver"
}
'''
    rollback=f'''# Remove only the dedicated Tuya permit rules.
{{
 :local tag "{TAG}"
 /ip/firewall/filter/remove [/ip/firewall/filter/find where comment=$tag]
 /ip/firewall/nat/remove [/ip/firewall/nat/find where comment=$tag]
 /ip/firewall/address-list/remove [/ip/firewall/address-list/find where comment=$tag and list="{LIST}"]
}}
'''
    return start,rollback

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--hub",type=pathlib.Path,required=True);p.add_argument("--spec",type=pathlib.Path,required=True)
    p.add_argument("--local-network",action="append",required=True);p.add_argument("--output",type=pathlib.Path,required=True)
    a=p.parse_args()
    rootfd=os.open(a.hub,os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW)
    try:
        st=os.fstat(rootfd)
        if st.st_uid!=os.geteuid() or st.st_mode&0o077:raise ValueError("Private hub directory required")
        fcntl.flock(rootfd,fcntl.LOCK_SH|fcntl.LOCK_NB)
        for sub in ("registry","inventory"):
            meta=(a.hub/sub).lstat()
            if not stat.S_ISDIR(meta.st_mode) or meta.st_uid!=os.geteuid() or meta.st_mode&0o077:raise ValueError("Invalid private Hub directory")
        spec=read_private(a.spec,32768)
        if not isinstance(spec,list):raise ValueError("Expected selection list")
        for r in spec:
            if not isinstance(r,dict) or not isinstance(r.get("node"),str) or not ID.fullmatch(r["node"]) or not isinstance(r.get("site"),str) or not ID.fullmatch(r["site"]):raise ValueError("Invalid selection")
        registry={r["node"]:read_private(a.hub/"registry"/(r["node"]+".json")) for r in spec}
        inventories={r["site"]:read_private(a.hub/"inventory"/(r["site"]+".json")) for r in spec}
        hub,core,agent=prepare(spec,registry,inventories,a.local_network,int(time.time()))
    finally:os.close(rootfd)
    rules,rollback=router_rules(agent["bindings"])
    a.output.mkdir(mode=0o700,exist_ok=False)
    for name,value in (("transport-hub.json",hub),("transport-core.json",core),("transport-agent.json",agent),("edge-tuya-allow.rsc",rules),("edge-tuya-rollback.rsc",rollback)):
        fd=os.open(a.output/name,os.O_CREAT|os.O_EXCL|os.O_WRONLY|os.O_NOFOLLOW,0o600)
        with os.fdopen(fd,"w") as f:f.write(value if isinstance(value,str) else json.dumps(value)+"\n")
    print("Prepared explicitly approved bindings:",len(core["routes"]),"(staging only)")
if __name__=="__main__":main()
