import pathlib,tempfile,subprocess,sqlite3,socket,ssl,urllib.request,urllib.error,json,time,threading,http.server,sys
# Local integration smoke; requires a dedicated mounted /mnt/video-archive/frigate.
# All Frigate requests go to a synthetic loopback HTTP fixture, never the real NVR.
binary,ui=map(lambda x:pathlib.Path(x).resolve(),sys.argv[1:3])
seen=[];calls=[];fail_put=False;fail_restart=False;block_version=False
version_entered=threading.Event();version_release=threading.Event()
class Fixture(http.server.BaseHTTPRequestHandler):
 def reply(self,v):
  b=json.dumps(v).encode();self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(b)));self.end_headers();self.wfile.write(b)
 def do_GET(self):
  if self.path=='/api/version':
   calls.append('version')
   if block_version:
    version_entered.set();version_release.wait(3)
   self.reply('0.18.4-fixture')
  else:self.send_error(404)
 def do_PUT(self):
  assert self.path=='/api/config/set';b=json.loads(self.rfile.read(int(self.headers['Content-Length'])));calls.append('put');seen.append(b);self.reply({'success':not fail_put,'message':'synthetic-upstream-private-message'})
 def do_POST(self):
  assert self.path=='/api/restart';calls.append('restart');self.reply({'success':not fail_restart})
 def log_message(self,*args):pass
fixture=http.server.ThreadingHTTPServer(('127.0.0.1',0),Fixture)
threading.Thread(target=fixture.serve_forever,daemon=True).start()
try:
 with tempfile.TemporaryDirectory(prefix='camera-api-check-') as td:
  p=pathlib.Path(td);data=p/'data';data.mkdir(mode=0o700)
  password=subprocess.check_output([str(binary),'init',str(data)],text=True).strip()
  cert=p/'cert.pem';key=p/'key.pem'
  subprocess.run(['openssl','req','-x509','-newkey','rsa:2048','-nodes','-days','1','-subj','/CN=localhost','-addext','subjectAltName=IP:127.0.0.1','-keyout',str(key),'-out',str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
  with socket.socket() as s:s.bind(('127.0.0.1',0));port=s.getsockname()[1]
  url=f'https://127.0.0.1:{port}';ctx=ssl.create_default_context(cafile=str(cert))
  env={'PATH':'/usr/bin:/bin','TUYA_RUST_PRODUCTION':'1','TUYA_RUST_COMBINED':'1','TUYA_RUST_COMBINED_WRITE':'1','TUYA_PREVIEW_ADMIN_WRITE':'1','TUYA_PREVIEW_WEB_UI':str(ui),'TUYA_RUST_BIND_IPV4':'127.0.0.1','TUYA_RUST_HTTPS_HOSTS':'fixture.invalid','TUYA_NETWORKS':'192.168.100.0/24','TUYA_FRIGATE_PORT':str(fixture.server_port)}
  with (p/'log').open('w') as log:
   proc=subprocess.Popen([str(binary),'serve-production',str(data/'tuyaserver.sqlite3'),str(port),str(cert),str(key),str(data/'master.key'),'--exclusive'],env=env,stdout=log,stderr=log)
   def req(path,body=None,cookie=None,status=200,csrf=True,bearer=None):
    h={}
    if cookie:h['Cookie']=cookie
    if bearer:h['Authorization']='Bearer '+bearer
    if body is not None:
     h.update({'Content-Type':'application/json','Origin':url})
     if csrf:h['X-Tuya-Request']='1'
    request=urllib.request.Request(url+path,data=json.dumps(body).encode() if body is not None else None,headers=h)
    try:r=urllib.request.urlopen(request,context=ctx,timeout=30)
    except urllib.error.HTTPError as e:r=e
    with r:
     raw=r.read();assert r.status==status,(path,r.status,status,raw[:160])
     return (json.loads(raw) if r.headers.get_content_type()=='application/json' else raw,r.headers)
   try:
    for _ in range(60):
     try:
      if req('/api/health')[0]['status']=='ok':break
     except OSError:time.sleep(.3)
    else:raise RuntimeError('candidate failed to start')
    req('/api/cameras',status=401)
    cookie=req('/api/login',{'username':'admin','password':password})[1]['Set-Cookie'].split(';',1)[0]
    mobile=req('/api/v1/auth/login',{'username':'admin','password':password})[0]['access_token']
    assert b'id="cameraAdd"' in req('/',cookie=cookie)[0]
    assert req('/api/cameras',cookie=cookie)[0]['cameras']==[]
    body={'id':'','revision':0,'name':'Synthetic camera','address':'192.168.100.10','port':554,'main_path':'/stream','sub_path':'','username':'fixture','password':'synthetic-only-credential','enabled':False,'mode':'continuous','days':30}
    req('/api/cameras',body,cookie,403,False)
    req('/api/cameras',dict(body,address='127.0.0.1'),cookie,400)
    # No manual apply or restart: one authorized create = one transfer + one restart.
    r=req('/api/cameras',body,cookie)[0];assert 'synthetic-only-credential' not in json.dumps(r);cid=r['id']
    assert r['saved'] and not r['pending'] and not r['restart_required'] and r['restart_requested'] and r['sync_error'] is None
    assert calls==['version','put','restart'] and seen[-1]['config_data']['cameras'][cid]['enabled'] is False
    assert req('/api/cameras',cookie=cookie)[0]['cameras'][0]['name']=='Synthetic camera'
    print('automatic save + restart PASS',flush=True)
    req('/api/cameras/apply',{'id':cid,'revision':0},cookie,409)
    res=req('/api/cameras/apply',{'id':cid,'revision':r['revision']},cookie)[0]
    assert res['saved'] and not res['restart_requested'] and calls==['version','put','restart']
    edit=dict(body,id=cid,revision=r['revision'],main_path='stored:');edit.pop('username');edit.pop('password')
    res=req('/api/cameras',edit,cookie)[0]
    assert res['revision']==r['revision'] and not res['restart_requested'] and len(calls)==3
    with sqlite3.connect(data/'tuyaserver.sqlite3') as c:
     token=c.execute('SELECT secret FROM camera_registry WHERE id=?',(cid,)).fetchone()[0];assert b'synthetic-only-credential' not in token
    print('stale rejection, no-op save and apply dedup PASS',flush=True)
    # Frigate config rejection: local mutation stays committed, no restart, no raw error leak.
    fail_put=True
    edit['days']=31
    r=req('/api/v1/cameras',edit,bearer=mobile)[0]
    assert r['pending'] and not r['saved'] and not r['restart_required'] and not r['restart_requested'] and r['sync_error']
    assert 'synthetic-upstream-private-message' not in json.dumps(r)
    assert calls[-2:]==['version','put'] and calls.count('restart')==1
    assert req('/api/cameras',cookie=cookie)[0]['cameras'][0]['pending']
    fail_put=False;fail_restart=True
    res=req('/api/v1/cameras/apply',{'id':cid,'revision':r['revision']},bearer=mobile)[0]
    assert res['saved'] and not res['pending'] and res['restart_required'] and not res['restart_requested'] and res['sync_error']
    assert req('/api/v1/cameras',bearer=mobile)[0]['cameras'][0]['restart_required']
    with sqlite3.connect(data/'tuyaserver.sqlite3') as c:
     assert c.execute('SELECT revision FROM camera_frigate_restart WHERE id=?',(cid,)).fetchone()==(r['revision'],)
    fail_restart=False;before=len(calls)
    res=req('/api/cameras/apply',{'id':cid,'revision':r['revision']},cookie)[0]
    assert res['saved'] and res['restart_requested'] and not res['restart_required'] and calls[before:]==['restart']
    assert not req('/api/cameras',cookie=cookie)[0]['cameras'][0]['restart_required']
    print('PUT failure retry, restart rejection retry without repeated PUT PASS',flush=True)
    # A new detection setting is transmitted and requests restart; archive likewise.
    route='/api/cameras/detection/'+cid
    settings=req(route,cookie=cookie)[0]['settings'];settings['threshold']=42
    res=req('/api/cameras/detection',{'id':cid,'revision':r['revision'],'settings':settings},cookie)[0]
    assert res['restart_requested'] and not res['pending']
    assert seen[-1]['config_data']['cameras'][cid]['motion']['threshold']==42
    before=len(calls)
    no_change=req('/api/cameras/detection',{'id':cid,'revision':res['revision'],'settings':settings},cookie)[0]
    assert no_change['revision']==res['revision'] and len(calls)==before
    r=req('/api/v1/cameras/archive',{'id':cid,'revision':res['revision']},bearer=mobile)[0]
    assert r['archived'] and not r['pending'] and r['restart_requested']
    assert seen[-1]['config_data']['cameras'][cid]['record']['enabled'] is False
    print('detection + archive auto restart PASS',flush=True)
    # The writer must be released during version probe, and no competing camera
    # mutation may slip in. Revocation after commit prevents PUT/restart.
    block_version=True;before=len(calls);errors=[]
    body2=dict(body,name='Revoked session camera')
    def blocked_save():
     try:req('/api/cameras',body2,cookie,status=401)
     except BaseException as e:errors.append(str(e))
    worker=threading.Thread(target=blocked_save)
    worker.start()
    try:
     assert version_entered.wait(5)
     req('/api/v1/cameras/archive',{'id':cid,'revision':r['revision']},bearer=mobile,status=409)
     with sqlite3.connect(data/'tuyaserver.sqlite3',timeout=1) as c:
      c.execute('BEGIN IMMEDIATE');c.rollback()
     req('/api/logout',{},cookie)
    finally:
     version_release.set();worker.join(timeout=10)
    assert not worker.is_alive() and not errors,errors
    assert calls[before:]==['version']
    pending=[x for x in req('/api/v1/cameras',bearer=mobile)[0]['cameras'] if x['name']==body2['name']]
    assert len(pending)==1 and pending[0]['pending']
    print('concurrency, SQLite writer released, session revoked before PUT PASS',flush=True)
    # Legacy pending row can be synchronized by a no-op save, with no revision bump.
    block_version=False
    edit2=dict(body2,id=pending[0]['id'],revision=pending[0]['revision'],main_path='stored:');edit2.pop('username');edit2.pop('password')
    result=req('/api/v1/cameras',edit2,bearer=mobile)[0]
    assert result['revision']==pending[0]['revision'] and result['restart_requested'] and not result['pending']
    print('legacy pending no-op synchronization PASS',flush=True)
    print('PASS: HTTPS UI + mobile, CSRF, private network, encrypted secret, automatic Frigate sync/restart (mock only)')
   finally:
    proc.terminate()
    try:proc.wait(timeout=10)
    except subprocess.TimeoutExpired:proc.kill();proc.wait()
    print('fixture PUT count',len(seen))
finally:
 fixture.shutdown();fixture.server_close()
