import os,pathlib,sqlite3,subprocess,sys,tempfile,socket,ssl,urllib.request,urllib.error,urllib.parse,time,json,hashlib,threading,http.server,ipaddress,base64
binary,ui,source=map(lambda s:pathlib.Path(s).resolve(),sys.argv[1:4])
with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as s:
 s.connect(('192.0.2.1',9));ip=s.getsockname()[0]
ipobj=ipaddress.ip_address(ip)
assert any(ipobj in ipaddress.ip_network(n) for n in ('10.0.0.0/8','172.16.0.0/12','192.168.0.0/16'))
network=str(ipaddress.ip_network(ip+'/24',strict=False))
class Fixture(http.server.BaseHTTPRequestHandler):
 def do_GET(self):
  if self.path=='/sensor/Temperature':
   body=b'{"id":"sensor/Temperature","state":"21.5 C","value":21.5,"secret":"not-public"}'
   self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
  elif self.path=='/sensor/Redirect':
   self.send_response(302);self.send_header('Location','http://127.0.0.1:1/');self.end_headers()
  else:self.send_response(404);self.end_headers()
 def log_message(self,*a):pass
server=http.server.ThreadingHTTPServer((ip,0),Fixture)
thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
fixture=None
try:
 with tempfile.TemporaryDirectory(prefix='tuya-discovery-api-') as td:
  p=pathlib.Path(td);data=p/'data';data.mkdir(mode=0o700);db=data/'tuyaserver.sqlite3'
  password='DiscoveryFixturePassword';salt=b'\x13'*16;stored='scrypt-v2:'+salt.hex()+':'+hashlib.scrypt(password.encode(),salt=salt,n=32768,r=8,p=3,maxmem=64*1024*1024).hex()
  with sqlite3.connect(source.as_uri()+'?mode=ro',uri=True) as a,sqlite3.connect(db) as c:
   a.backup(c);c.execute('DROP TABLE IF EXISTS esphome_samples');c.execute('DROP TABLE IF EXISTS esphome_entities');c.execute('DROP TABLE IF EXISTS esphome_nodes');c.execute('UPDATE devices SET local_key=NULL');c.execute('DELETE FROM family_access');c.execute('DELETE FROM users');c.execute('INSERT INTO admin(id,password) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET password=excluded.password',(stored,));c.execute("INSERT INTO users(username,role,enabled,password,revision) VALUES('viewer','viewer',1,?,1)",(stored,))
  db.chmod(0o600);vault=data/'master.key';vault.write_text('AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=');vault.chmod(0o600)
  cert=p/'cert.pem';key=p/'key.pem'
  subprocess.run(['openssl','req','-x509','-newkey','rsa:2048','-nodes','-days','1','-subj','/CN=localhost','-addext','subjectAltName=IP:127.0.0.1','-keyout',str(key),'-out',str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
  with socket.socket() as s:s.bind(('127.0.0.1',0));port=s.getsockname()[1]
  url=f'https://127.0.0.1:{port}';ctx=ssl.create_default_context(cafile=str(cert))
  env={'PATH':'/usr/bin:/bin','TUYA_RUST_PRODUCTION':'1','TUYA_RUST_COMBINED':'1','TUYA_RUST_COMBINED_WRITE':'1','TUYA_PREVIEW_ADMIN_WRITE':'1','TUYA_PREVIEW_WEB_UI':str(ui),'TUYA_RUST_BIND_IPV4':'127.0.0.1','TUYA_RUST_HTTPS_HOSTS':'synthetic.invalid','TUYA_NETWORKS':network}
  log=p/'server.log'
  with log.open('w') as out:
   proc=subprocess.Popen([str(binary),'serve-production',str(db),str(port),str(cert),str(key),str(vault),'--exclusive'],env=env,stdout=out,stderr=out)
   def req(path,body=None,cookie=None,code=200):
    headers={}
    if cookie:headers['Cookie']=cookie
    if body is not None:headers.update({'Content-Type':'application/json','X-Tuya-Request':'1','Origin':url})
    r=urllib.request.Request(url+path,data=json.dumps(body).encode() if body is not None else None,headers=headers)
    try:x=urllib.request.urlopen(r,context=ctx,timeout=15)
    except urllib.error.HTTPError as e:x=e
    with x:
     assert x.status==code,(path,x.status,code)
     raw=x.read();return (json.loads(raw) if x.headers.get_content_type()=='application/json' else raw,x.headers)
   try:
    for i in range(80):
     try:
      if req('/api/health')[0]['status']=='ok':break
     except OSError:time.sleep(.2)
    else:raise RuntimeError(log.read_text())
    def login(user):return req('/api/login',{'username':user,'password':password})[1]['Set-Cookie'].split(';',1)[0]
    admin=login('admin');viewer=login('viewer')
    for endpoint in ['/api/scan','/api/discovery/merge','/api/esphome/discover','/api/esphome/read']:
     body={} if not endpoint.endswith('/read') else {'address':ip,'port':server.server_port,'domain':'sensor','entity':'Temperature'}
     req(endpoint,body,code=401);req(endpoint,body,viewer,403)
    assert isinstance(req('/api/scan',{},admin)[0],list)
    print('TUYA production admin scan PASS; viewer and anonymous denied')
    # Merge is tested by unit test; never import real LAN advertisements in this fixture.
    ds=req('/api/esphome/discover',{},admin)[0];assert isinstance(ds,list)
    print('ESPHOME mDNS endpoint PASS; discovered count:',len(ds))
    def mobile_req(path,body,token=None,code=200):
     headers={'Content-Type':'application/json','X-Tuya-Request':'1'}
     if token:headers['Authorization']='Bearer '+token
     r=urllib.request.Request(url+path,data=json.dumps(body).encode(),headers=headers)
     try:x=urllib.request.urlopen(r,context=ctx,timeout=15)
     except urllib.error.HTTPError as e:x=e
     with x:
      assert x.status==code,(path,x.status,code)
      raw=x.read();return json.loads(raw) if raw and x.headers.get_content_type()=='application/json' else raw
    mobile=mobile_req('/api/v1/auth/login',{'username':'admin','password':password})['access_token']
    mobile_viewer=mobile_req('/api/v1/auth/login',{'username':'viewer','password':password})['access_token']
    mobile_req('/api/v1/esphome/discover',{},code=401)
    mobile_req('/api/v1/esphome/discover',{},mobile_viewer,403)
    assert isinstance(mobile_req('/api/v1/esphome/discover',{},mobile)['devices'],list)
    mobile_req('/api/v1/esphome/add',{'address':'127.0.0.1','port':6053,'key':''},mobile,400)
    mobile_req('/api/v1/esphome/add',{'address':ip,'port':6053,'key':''},mobile_viewer,403)
    print('ESPHOME mobile discovery and registration ACL PASS')

    b={'address':ip,'port':server.server_port,'domain':'sensor','entity':'Temperature'}
    v=req('/api/esphome/read',b,admin)[0]
    assert v['state']=='21.5 C' and v['value']==21.5 and v['read_only'] and 'secret' not in v
    req('/api/esphome/read',dict(b,address='127.0.0.1'),admin,400)
    req('/api/esphome/read',dict(b,entity='../admin'),admin,400)
    req('/api/esphome/read',dict(b,entity='Redirect'),admin,502)
    print('ESPHOME HTTP read PASS: bounded public projection, private network restriction, traversal and redirects denied')
    if len(sys.argv)>4:
     fixture=subprocess.Popen([str(pathlib.Path(sys.argv[4]).resolve()),ip],stdout=subprocess.PIPE,text=True)
     native_port=int(fixture.stdout.readline());secret=base64.b64encode(bytes([7])*32).decode()
     b={'address':ip,'port':native_port,'key':secret}
     req('/api/esphome/nodes',cookie=viewer,code=403)
     req('/api/esphome/nodes',b,viewer,403)
     req('/api/esphome/nodes',dict(b,address='127.0.0.1'),admin,400)
     req('/api/esphome/nodes',dict(b,key='invalid'),admin,400)
     assert req('/api/esphome/nodes',cookie=admin)[0]['nodes']==[]
     # The only successful handshake registers the synthetic device.
     result=mobile_req('/api/v1/esphome/add',b,mobile);assert result['components']==1 and result['read_only'] is True
     node=result['id'];src='esphome:'+node
     command={'id':node,'key':'0-42','expected':False,'value':True}
     req('/api/esphome/switch',command,code=401)
     req('/api/esphome/switch',command,viewer,403)
     req('/api/esphome/switch',command,admin,403)
     print('ESPHOME command rejected without explicit allowlist and owner permission')
     def snapshot():
      ns=req('/api/esphome/nodes',cookie=admin)[0]['nodes']
      assert len(ns)==1 and secret not in json.dumps(ns)
      return ns[0]
     failed=False
     for _ in range(100):
      n=snapshot()
      if not n['online']:failed=True
      if failed and n['online'] and n['entities'][0]['value']==103.0:break
      time.sleep(.5)
     else:raise AssertionError('ESPHome failure/recovery not observed')
     print('ESPHOME Native registration, failed poll, automatic recovery PASS')
     with sqlite3.connect(db) as c:
      token=c.execute('SELECT key_token FROM esphome_nodes').fetchone()[0]
      assert bytes([7])*32 not in token and secret.encode() not in token
     subprocess.run([str(binary),'check-vault',str(db),str(vault)],check=True,stdout=subprocess.DEVNULL)
     hist=req('/api/esphome/history?'+urllib.parse.urlencode({'id':node,'key':'0-42','hours':1}),cookie=admin)[0]
     assert hist['unit']=='W' and hist['points'] and hist['kind']=='readings'
     cat=req('/api/alerts/catalog',cookie=admin)[0]['metrics']
     assert any(m['source']==src and m['unit']=='W' for m in cat)
     o={'id':'synthetic-esp','kind':'device','name':'ESPHome','x':100,'y':100,'w':120,'h':80,'angle':0,'fov':90,'range':100,'device':src,'room':''}
     plan={'id':None,'revision':0,'name':'Synthetic ESP plan','objects':[o]}
     saved=req('/api/site-plans/save',plan,admin)[0]
     assert req('/api/site-plans/'+str(saved['id']),cookie=admin)[0]['objects'][0]['device']==src
     req('/api/esphome/remove',{'id':node},admin,409)
     req('/api/site-plans/remove',{'id':saved['id'],'revision':saved['revision']},admin)
     req('/api/esphome/remove',{'id':node},admin)
     assert req('/api/esphome/nodes',cookie=admin)[0]['nodes']==[]
     print('ESPHOME encrypted key, numeric history, threshold catalog, persistent map binding, dependency-safe removal PASS')
   finally:
    if proc.poll() is not None: print(log.read_text(),file=sys.stderr)
    proc.terminate()
    try:proc.wait(timeout=10)
    except subprocess.TimeoutExpired:proc.kill();proc.wait()
finally:
 if fixture is not None:
  fixture.terminate();fixture.wait(timeout=5)
 server.shutdown();server.server_close()
