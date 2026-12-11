import pathlib,tempfile,subprocess,sqlite3,socket,ssl,urllib.request,urllib.error,json,time,threading,http.server,sys
# Local integration smoke; requires a dedicated mounted /mnt/video-archive/frigate.
# All Frigate requests go to a synthetic loopback HTTP fixture, never the real NVR.
binary,ui=map(lambda x:pathlib.Path(x).resolve(),sys.argv[1:3])
seen=[]
class Fixture(http.server.BaseHTTPRequestHandler):
 def reply(self,v):
  b=json.dumps(v).encode();self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(b)));self.end_headers();self.wfile.write(b)
 def do_GET(self):
  if self.path=='/api/version':self.reply('0.18.4-fixture')
  else:self.send_error(404)
 def do_PUT(self):
  assert self.path=='/api/config/set';b=json.loads(self.rfile.read(int(self.headers['Content-Length'])));seen.append(b);self.reply({'success':True})
 def do_POST(self):
  assert self.path=='/api/restart';self.reply({'success':True})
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
   def req(path,body=None,cookie=None,status=200,csrf=True):
    h={}
    if cookie:h['Cookie']=cookie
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
    assert b'id="cameraAdd"' in req('/',cookie=cookie)[0]
    assert req('/api/cameras',cookie=cookie)[0]['cameras']==[]
    body={'id':'','revision':0,'name':'Synthetic camera','address':'192.168.100.10','port':554,'main_path':'/stream','sub_path':'','username':'fixture','password':'synthetic-only-credential','enabled':False,'mode':'continuous','days':30}
    req('/api/cameras',body,cookie,403,False)
    req('/api/cameras',dict(body,address='127.0.0.1'),cookie,400)
    r=req('/api/cameras',body,cookie)[0];assert 'synthetic-only-credential' not in json.dumps(r);cid=r['id']
    assert req('/api/cameras',cookie=cookie)[0]['cameras'][0]['name']=='Synthetic camera'
    print('registry save PASS',flush=True)
    req('/api/cameras/apply',{'id':cid,'revision':0},cookie,409)
    print('stale apply PASS',flush=True)
    res=req('/api/cameras/apply',{'id':cid,'revision':r['revision']},cookie)[0];assert res['saved'] and seen[-1]['config_data']['cameras'][cid]['enabled'] is False
    print('apply PASS',flush=True)
    with sqlite3.connect(data/'tuyaserver.sqlite3') as c:
     token=c.execute('SELECT secret FROM camera_registry WHERE id=?',(cid,)).fetchone()[0];assert b'synthetic-only-credential' not in token
    r=req('/api/cameras/archive',{'id':cid,'revision':r['revision']},cookie)[0];assert r['archived']
    req('/api/cameras/apply',{'id':cid,'revision':r['revision']},cookie)
    assert seen[-1]['config_data']['cameras'][cid]['record']['enabled'] is False
    req('/api/cameras/restart-frigate',{},cookie)
    print('PASS: HTTPS UI, anonymous denial, CSRF, private network, registry create/list/archive, stale revision, encrypted secret, fixed config apply + restart (mock only)')
   finally:
    proc.terminate()
    try:proc.wait(timeout=10)
    except subprocess.TimeoutExpired:proc.kill();proc.wait()
    print('fixture PUT count',len(seen))
finally:
 fixture.shutdown();fixture.server_close()
