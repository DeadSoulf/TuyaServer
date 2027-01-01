#!/usr/bin/env python3
import copy
import importlib.util
import json
import pathlib
import unittest
spec = importlib.util.spec_from_file_location("edge_address", pathlib.Path(__file__).with_name("edge-relay-address.py"))
mod = importlib.util.module_from_spec(spec); spec.loader.exec_module(mod)
C = {"network_id":"1234567890abcdef","interface":"zttest12","address":"10.33.90.2/24","peer":"10.33.90.59"}
R = {"dev":"zttest12","dst":"10.33.90.0/24","scope":"link"}
class Fixture:
    def __init__(self, existing=False):
        self.net = [{"id":C["network_id"],"status":"OK","portDeviceName":C["interface"],"assignedAddresses":[C["address"]],"allowManaged":False}]
        self.addrs = [{"ifname":"eth0","addr_info":[{"local":"10.3.0.2","prefixlen":24}]},{"ifname":C["interface"],"addr_info":[]}]
        self.routes=[{"dst":"default","dev":"eth0"}]
        self.writes=[]; self.badroute=False; self.route_mutation=False
        if existing: self.add()
    def add(self): self.addrs[1]["addr_info"].append({"local":"10.33.90.2","prefixlen":24});self.routes.append(copy.copy(R))
    def __call__(self,*a):
        if a[:2]==(mod.ZT,"-j"):return json.dumps(self.net)
        if a[1:]==("-j","-4","addr","show"):return json.dumps(self.addrs)
        if a[1:]==("-j","-4","route","show"):return json.dumps(self.routes)
        if a[1:4]==("-j","-4","route"):return json.dumps([{"dev":"eth0" if self.badroute else C["interface"]}])
        if a[1:3]==("address","add"):self.writes.append(a);self.add();self.routes[0]["dev"]="wrong" if self.route_mutation else "eth0";return ""
        if a[1:3]==("address","del"):self.writes.append(a);self.addrs[1]["addr_info"]=[];self.routes.pop();return ""
        raise AssertionError(a)
class Tests(unittest.TestCase):
    def test_exact_restore(self):
        f=Fixture();self.assertTrue(mod.reconcile(C,f));self.assertEqual(f.writes,[(mod.IP,"address","add",C["address"],"dev",C["interface"])])
    def test_idempotent(self):
        f=Fixture(True);self.assertFalse(mod.reconcile(C,f));self.assertEqual(f.writes,[])
    def test_no_unapproved_assignment(self):
        f=Fixture();f.net[0]["assignedAddresses"]=["10.33.90.3/24"]
        with self.assertRaises(ValueError):mod.reconcile(C,f)
        self.assertEqual(f.writes,[])
    def test_no_managed_route_policy_change(self):
        f=Fixture();f.net[0]["allowManaged"]=True
        with self.assertRaises(ValueError):mod.reconcile(C,f)
        self.assertEqual(f.writes,[])
    def test_collision(self):
        f=Fixture();f.addrs[0]["addr_info"].append({"local":"10.33.90.2","prefixlen":24})
        with self.assertRaises(ValueError):mod.reconcile(C,f)
        self.assertEqual(f.writes,[])
    def test_bad_route_rollback(self):
        f=Fixture();f.badroute=True
        with self.assertRaises(ValueError):mod.reconcile(C,f)
        self.assertEqual([a[2] for a in f.writes],["add","del"])
    def test_other_route_change_rollback(self):
        f=Fixture();f.route_mutation=True
        with self.assertRaises(ValueError):mod.reconcile(C,f)
        self.assertEqual([a[2] for a in f.writes],["add","del"])
    def test_reject_non_private_or_oversized(self):
        for ip in ("8.8.8.2/24","10.2.2.2/8","10.33.90.1/32"):
            with self.assertRaises(ValueError):mod.parse_config(dict(C,address=ip))
if __name__=="__main__":unittest.main()
