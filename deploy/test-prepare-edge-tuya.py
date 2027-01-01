#!/usr/bin/env python3
import pathlib,importlib.util,unittest,copy
s=importlib.util.spec_from_file_location("prep",pathlib.Path(__file__).with_name("prepare-edge-tuya.py"))
m=importlib.util.module_from_spec(s);s.loader.exec_module(m)
SEL={"node":"edge1","site":"house","mac":"02:00:00:00:00:01","address":"10.33.90.4","device_id":"tuya1"}
REG={"edge1":{"Node":"edge1","Site":"house","Revoked":False,"Seen":100}}
INV={"house":{SEL["mac"]:{"node":"edge1","site":"house","mac":SEL["mac"],"ip":SEL["address"],"state":"added"}}}
class Tests(unittest.TestCase):
    def prep(self,sel=None,reg=None,inv=None,t=110):
        return m.prepare([SEL] if sel is None else sel,REG if reg is None else reg,INV if inv is None else inv,["10.10.10.0/24"],t)
    def test_exact_binding(self):
        hub,core,agent=self.prep()
        self.assertEqual(hub["bindings"][0]["id"],core["routes"][0]["binding_id"])
        self.assertEqual(hub["bindings"][0]["id"],agent["bindings"][0]["id"])
        self.assertEqual(agent["bindings"][0]["ip"],SEL["address"])
        self.assertEqual(self.prep(),(hub,core,agent))
        self.assertNotIn("key",str(hub).lower())
    def test_stale_revoked_move(self):
        with self.assertRaises(ValueError):self.prep(t=301)
        with self.assertRaises(ValueError):self.prep(reg={"edge1":dict(REG["edge1"],Revoked=True)})
        with self.assertRaises(ValueError):self.prep(sel=[dict(SEL,address="10.33.90.5")])
    def test_no_overlap_duplicate_unknown(self):
        for selected in ([SEL,SEL],[dict(SEL,address="10.10.10.4")],[dict(SEL,mac="02:00:00:00:00:02")],[dict(SEL,device_id="../../bad")]):
            with self.assertRaises(ValueError):self.prep(sel=selected)
    def test_router_scoped(self):
        _,_,agent=self.prep();r,rollback=m.router_rules(agent["bindings"])
        self.assertIn("dst-port=6668",r);self.assertIn("src-port=6668",r)
        self.assertIn("10.33.90.4/32",r);self.assertIn("place-before=$forwardDrop",r)
        self.assertIn('in-interface=br-edge01 out-interface=bridge',r)
        self.assertNotIn("dst-address=0.0.0.0/0",r)
        self.assertIn("comment=$tag and list=",rollback)
if __name__=="__main__":unittest.main()
