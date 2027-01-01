#!/usr/bin/env python3
import importlib.util,pathlib,tempfile,json,os,unittest
spec=importlib.util.spec_from_file_location("backup",pathlib.Path(__file__).with_name("full-backup-user.py"))
mod=importlib.util.module_from_spec(spec);spec.loader.exec_module(mod)
B={"id":"edge1","node":"node1","site":"site1","mac":"02:00:00:00:00:01","ip":"10.33.90.4"}
R={"device_id":"native1","binding_id":"edge1","node":"node1","site":"site1","mac":B["mac"],"address":B["ip"]}
class Tests(unittest.TestCase):
 def setUp(self):
  self.temp=tempfile.TemporaryDirectory();self.path=pathlib.Path(self.temp.name)
 def tearDown(self):self.temp.cleanup()
 def write(self,name,data):
  p=self.path/name;p.write_text(json.dumps(data));p.chmod(0o600)
 def check(self):mod.check_edge_transport(self.path,{"node1":("site1",b"mock")})
 def test_absent_and_valid(self):
  self.check();self.write("transport-hub.json",{"bindings":[B]});self.write("transport-core.json",{"routes":[R]});self.check()
 def test_incomplete(self):
  self.write("transport-hub.json",{"bindings":[B]})
  with self.assertRaises(ValueError):self.check()
 def test_mismatch(self):
  self.write("transport-hub.json",{"bindings":[B]});self.write("transport-core.json",{"routes":[dict(R,address="10.33.90.5")]})
  with self.assertRaises(ValueError):self.check()
 def test_symlink(self):
  self.write("transport-hub.json",{"bindings":[B]});self.write("elsewhere",{"routes":[R]})
  (self.path/"transport-core.json").symlink_to("elsewhere")
  with self.assertRaises(ValueError):self.check()
if __name__=="__main__":unittest.main()
