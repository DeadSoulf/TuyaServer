#!/usr/bin/env python3
"""Isolated HTTPS + user systemd upgrade, including owner authorization and password regression."""
import os,pathlib,sqlite3,subprocess,sys,tempfile,socket,ssl,urllib.request,urllib.error,time,json,hashlib,shutil,uuid
# Usage: production_update_smoke.py OLD_BINARY OLD_HTML STAGE_DIR PUBLIC_KEY SOURCE_SQLITE WORKER
# Run under a non-root account with a user systemd manager. Only isolated test data is changed.
assert len(sys.argv)==7, __doc__ or "Expected six paths"
old_binary,old_html,stage,public_key,source,worker_source=map(lambda x:pathlib.Path(x).resolve(),sys.argv[1:])
old_version=subprocess.check_output([str(old_binary),'--version'],text=True).strip()
manifest=json.loads((stage/'ready.json').read_text())
new_version=manifest['version']
assert old_version!=new_version
unit='tuya-update-smoke-'+uuid.uuid4().hex[:12]+'.service'
def ctl(*args,check=True):
 return subprocess.run(['systemctl','--user',*args],check=check,capture_output=True,text=True).stdout.strip()
with tempfile.TemporaryDirectory(prefix='tuya-update-e2e-') as td:
 h=pathlib.Path(td); root=h/'.local/share/tuyaserver-rust-production'; base=h/'.local/share/tuyaserver-web-update'; data=h/'tuyaserver/data'; ui=h/'tuyaserver/app/index.html'; db=data/'tuyaserver.sqlite3'
 for x in (root,base,data,ui.parent): x.mkdir(parents=True,mode=0o700)
 shutil.copy2(old_binary,root/'tuyaserver-core'); shutil.copy2(old_html,ui)
 shutil.copytree(stage,base/'stage'); shutil.copy2(public_key,base/'trusted.key')
 password='SyntheticUpdateE2EOnly'; salt=b'\x11'*16
 stored='scrypt-v2:'+salt.hex()+':'+hashlib.scrypt(password.encode(),salt=salt,n=32768,r=8,p=3,maxmem=64*1024*1024).hex()
 with sqlite3.connect(source.as_uri()+'?mode=ro',uri=True) as a,sqlite3.connect(db) as c:
  a.backup(c); c.execute('UPDATE devices SET local_key=NULL'); c.execute('DELETE FROM family_access'); c.execute('DELETE FROM users')
  c.execute('INSERT INTO admin(id,password) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET password=excluded.password',(stored,))
  c.execute("INSERT INTO users(username,role,enabled,password,revision) VALUES('synthetic_viewer','viewer',1,?,1)",(stored,))
  counts=c.execute('SELECT (SELECT count(*) FROM devices),(SELECT count(*) FROM zigbee_nodes)').fetchone()
 db.chmod(0o600); vault=data/'master.key'; vault.write_text('AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='); vault.chmod(0o600)
 cert=root/'cert.pem'; key=root/'key.pem'
 subprocess.run(['openssl','req','-x509','-newkey','rsa:2048','-nodes','-days','1','-subj','/CN=localhost','-addext','subjectAltName=IP:127.0.0.1','-keyout',str(key),'-out',str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
 with socket.socket() as s: s.bind(('127.0.0.1',0)); port=s.getsockname()[1]
 url=f'https://127.0.0.1:{port}'; ctx=ssl.create_default_context(cafile=str(cert))
 env={'PATH':'/usr/bin:/bin','TUYA_RUST_PRODUCTION':'1','TUYA_RUST_COMBINED':'1','TUYA_RUST_COMBINED_WRITE':'1','TUYA_PREVIEW_ADMIN_WRITE':'1','TUYA_PREVIEW_WEB_UI':str(ui),'TUYA_RUST_BIND_IPV4':'127.0.0.1','TUYA_RUST_HTTPS_HOSTS':'synthetic.invalid','TUYA_NETWORKS':'192.0.2.0/24','TUYA_WEB_UPDATE_STAGE':str(base/'stage'),'TUYA_WEB_UPDATE_KEY':str(base/'trusted.key')}
 runner=h/'run.sh'; argv=[str(root/'tuyaserver-core'),'serve-production',str(db),str(port),str(cert),str(key),str(vault),'--exclusive']
 import shlex
 runner.write_text('#!/bin/sh\nexec /usr/bin/env -i '+shlex.join([k+'='+v for k,v in env.items()]+argv)+'\n'); runner.chmod(0o700)
 unitfile=h/unit; unitfile.write_text('[Unit]\nDescription=Isolated Tuya update regression\n[Service]\nType=exec\nExecStart='+str(runner)+'\nRestart=no\nUMask=0077\nTimeoutStopSec=15\n')
 worker=h/'worker.sh'; w=worker_source.read_text()
 assert 'unit=tuyaserver.service' in w and '127.0.0.1:8080' in w
 w=w.replace('unit=tuyaserver.service','unit='+unit).replace('127.0.0.1:8080','127.0.0.1:'+str(port))
 w=w.replace('mv -Tf "$tmp" "$base/status"','mv -Tf "$tmp" "$base/status"\n printf "%s\\n" "$*" >> "$HOME/stages.log"')
 worker.write_text(w); subprocess.run(['bash','-n',str(worker)],check=True)
 def req(path,body=None,cookie=None,expected=200,origin=None):
  heads={}
  if cookie:heads['Cookie']=cookie
  if body is not None:heads.update({'Content-Type':'application/json','X-Tuya-Request':'1','Origin':origin or url})
  r=urllib.request.Request(url+path,data=json.dumps(body).encode() if body is not None else None,headers=heads)
  try:x=urllib.request.urlopen(r,context=ctx,timeout=5)
  except urllib.error.HTTPError as e:x=e
  with x:
   assert x.status==expected,(path,x.status,expected)
   raw=x.read();return (json.loads(raw) if x.headers.get_content_type()=='application/json' else raw,x.headers)
 def wait(v):
  for i in range(80):
   try:
    h=req('/api/health')[0]
    if h.get('version')==v and h.get('status')=='ok':
     assert not h.get('control_enabled') and not h.get('zigbee_control_enabled');return
   except (OSError,urllib.error.URLError):pass
   time.sleep(.2)
  raise RuntimeError('health timeout '+v)
 def login(name):
  return req('/api/login',{'username':name,'password':password})[1]['Set-Cookie'].split(';',1)[0]
 try:
  ctl('link','--runtime',str(unitfile));ctl('daemon-reload');ctl('start',unit);wait(old_version)
  req('/api/updates/staged',expected=401)
  viewer=login('synthetic_viewer');req('/api/updates/staged',cookie=viewer,expected=403)
  owner=login('admin');m=req('/api/updates/staged',cookie=owner)[0]['candidate'];assert m['version']==new_version
  b={k:m[k] for k in ('version','commit','sha256')}
  req('/api/updates/install-staged',b,cookie=viewer,expected=403)
  req('/api/updates/install-staged',b,cookie=owner,expected=403,origin='https://invalid.example')
  req('/api/updates/install-staged',dict(b,sha256='0'*64),cookie=owner,expected=409)
  assert not (data/'web-update.request').exists()
  accepted=req('/api/updates/install-staged',b,cookie=owner)[0];assert accepted['accepted']
  assert req('/api/updates/staged',cookie=owner)[0]['pending']
  p=subprocess.run(['bash',str(worker)],env=dict(os.environ,HOME=str(h)),capture_output=True,text=True,timeout=70)
  assert p.returncode==0,(p.returncode,p.stderr[-1000:]);wait(new_version)
  req('/api/updates/staged',cookie=owner,expected=401)
  owner=login('admin');st=req('/api/updates/staged',cookie=owner)[0]
  assert st['progress']=={'stage':'installed','version':new_version,'commit':b['commit']},st
  assert st['candidate'] is None and not st['pending']
  assert not (data/'web-update.request').exists()
  assert (h/'stages.log').read_text().splitlines()==['checking','verified','backup','switching','restarting','healthcheck','installed '+new_version+' '+b['commit']]
  with sqlite3.connect(db) as c:
   assert c.execute('PRAGMA quick_check').fetchone()[0]=='ok'
   assert c.execute('SELECT (SELECT count(*) FROM devices),(SELECT count(*) FROM zigbee_nodes)').fetchone()==counts
  assert len(list(root.glob('before-web-update.*/tuyaserver.sqlite3')))==1
  print('E2E PASS: authenticated HTTPS request, viewer and CSRF denial, digest conflict, actual systemd stop/start, old session revoked, new version/commit visible, SQLite intact, backup and all seven status records')
  # Password change on synthetic viewer only; owner's session must survive.
  viewer=login('synthetic_viewer'); viewer2=login('synthetic_viewer')
  new_password='SyntheticReplacementOnly'
  req('/api/account/password',{'current_password':'wrong','new_password':new_password},cookie=viewer,expected=400)
  req('/api/account/password',{'current_password':password,'new_password':'short'},cookie=viewer,expected=400)
  result=req('/api/account/password',{'current_password':password,'new_password':new_password},cookie=viewer)[0]
  assert result['ok'] and result['reauthenticate']
  assert not req('/api/session',cookie=viewer)[0]['authenticated']
  assert not req('/api/session',cookie=viewer2)[0]['authenticated']
  assert req('/api/session',cookie=owner)[0]['authenticated']
  req('/api/login',{'username':'synthetic_viewer','password':password},expected=401)
  req('/api/login',{'username':'synthetic_viewer','password':new_password})
  print('PASSWORD PASS: wrong/short rejected, own sessions revoked, owner unaffected, new password works')
  assert ctl('is-active','tuyaserver.service')=='active'  # original service on this test host
 finally:
  ctl('stop',unit,check=False);ctl('disable','--runtime',unit,check=False);ctl('daemon-reload',check=False);ctl('reset-failed',unit,check=False)
