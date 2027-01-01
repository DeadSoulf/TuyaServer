#!/usr/bin/env python3
"""Restore only a pre-approved ZeroTier relay address; never enable managed routes."""
import ipaddress
import json
import os
import pathlib
import re
import stat
import subprocess
import sys

IP = "/usr/sbin/ip"
ZT = "/usr/sbin/zerotier-cli"
CONFIG = pathlib.Path("/etc/tuyaserver-edge-relay/address.json")
PRIVATE = tuple(ipaddress.ip_network(n) for n in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"))

def parse_config(value):
    if set(value) != {"network_id", "interface", "address", "peer"}:
        raise ValueError("Invalid configuration fields")
    nwid, dev = value["network_id"], value["interface"]
    if not isinstance(nwid, str) or not re.fullmatch(r"[0-9a-f]{16}", nwid):
        raise ValueError("Invalid network ID")
    if not isinstance(dev, str) or not re.fullmatch(r"zt[a-z0-9]{3,13}", dev):
        raise ValueError("Invalid ZeroTier interface")
    address = ipaddress.IPv4Interface(value["address"])
    peer = ipaddress.IPv4Address(value["peer"])
    if not any(address.network.subnet_of(private) for private in PRIVATE) or not 16 <= address.network.prefixlen <= 30:
        raise ValueError("Expected one private IPv4 network")
    if peer not in address.network or peer in (address.ip, address.network.network_address, address.network.broadcast_address) or address.ip in (address.network.network_address, address.network.broadcast_address):
        raise ValueError("Invalid approved peer/address")
    return nwid, dev, address, peer

def load_config(path=CONFIG):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as f:
        st = os.fstat(f.fileno())
        if not stat.S_ISREG(st.st_mode) or st.st_uid != 0 or st.st_mode & 0o077 or st.st_size > 4096:
            raise ValueError("Configuration must be a private root-owned regular file")
        return json.load(f)

def run(*args):
    return subprocess.check_output(args, timeout=7, text=True, stderr=subprocess.PIPE)

def reconcile(raw, command=run):
    nwid, dev, address, peer = parse_config(raw)
    def query(*args):
        return json.loads(command(*args))
    networks = query(ZT, "-j", "listnetworks")
    matches = [n for n in networks if n.get("id") == nwid and n.get("status") == "OK"
               and n.get("portDeviceName") == dev and str(address) in n.get("assignedAddresses", [])]
    if len(matches) != 1 or matches[0].get("allowManaged") is not False:
        raise ValueError("Expected assigned address or local-routing policy not confirmed")
    all_addrs = query(IP, "-j", "-4", "addr", "show")
    owners = [(x["ifname"], a.get("prefixlen")) for x in all_addrs for a in x.get("addr_info", [])
              if a.get("local") == str(address.ip)]
    if owners and owners != [(dev, address.network.prefixlen)]:
        raise ValueError("Assigned address already used elsewhere")
    if not any(x.get("ifname") == dev for x in all_addrs):
        raise ValueError("ZeroTier interface unavailable")
    before = query(IP, "-j", "-4", "route", "show")
    added = False
    try:
        if not owners:
            command(IP, "address", "add", str(address), "dev", dev)
            added = True
        after = query(IP, "-j", "-4", "route", "show")
        if any(x not in after for x in before) or any(x not in before and not
            (x.get("dev") == dev and x.get("dst") == str(address.network) and x.get("scope") == "link") for x in after):
            raise ValueError("Unexpected routing change")
        route = query(IP, "-j", "-4", "route", "get", str(peer))
        if len(route) != 1 or route[0].get("dev") != dev:
            raise ValueError("Approved peer not routed on assigned interface")
        return added
    except BaseException:
        if added:
            command(IP, "address", "del", str(address), "dev", dev)
        raise

def main():
    try:
        print("Restored approved relay address" if reconcile(load_config()) else "Approved relay address present")
    except (OSError, ValueError, subprocess.SubprocessError):
        print("Relay address precondition or routing verification failed", file=sys.stderr)
        return 1
    return 0

if __name__ == "__main__":
    sys.exit(main())
