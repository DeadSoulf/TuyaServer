"""Read-only 24 h service and camera monitor. Usage: python3 management/soak.py OUTPUT EXPECTED_VERSION [--once]"""
import os
os.umask(0o077)
import datetime,json,pathlib,shutil,sqlite3,ssl,subprocess,sys,time,urllib.request
p=pathlib.Path.home()
out=pathlib.Path(sys.argv[1])
if len(sys.argv) not in (3,4) or (len(sys.argv)==4 and sys.argv[3]!="--once"):sys.exit("Expected output, version and optional --once")
out.touch(mode=0o600,exist_ok=False)
duration=0 if "--once" in sys.argv else 86400
interval=60
start=time.monotonic()
ctx=ssl.create_default_context(cafile=str(p/'.local/share/tuyaserver-rust-production/cert.pem'))
opener=urllib.request.build_opener(urllib.request.ProxyHandler({}),urllib.request.HTTPSHandler(context=ctx))
baseline={}
failures=0
n=0
def cmd(*a):
 return subprocess.check_output(a,text=True,timeout=8).strip()
def write(obj):
 with out.open('a') as f:
  f.write(json.dumps(obj,ensure_ascii=False)+'\n')
  f.flush()
def stamp():
 return datetime.datetime.now(datetime.timezone.utc).isoformat()
write({'event':'start','utc':stamp(),'duration_seconds':duration,'interval_seconds':interval})
while True:
 n+=1
 row={'event':'sample','utc':stamp(),'elapsed_s':round(time.monotonic()-start),'checks':{},'errors':[]}
 for service in ['tuyaserver.service','tuyaserver-noise.service']:
  try:
   raw=cmd('systemctl','--user','show',service,'-p','ActiveState','-p','SubState','-p','MainPID','-p','NRestarts','-p','MemoryCurrent','-p','CPUUsageNSec')
   info=dict(line.split('=',1) for line in raw.splitlines())
   row['checks'][service]=info
   ident=(info['MainPID'],info['NRestarts'])
   baseline.setdefault(service,ident)
   if info['ActiveState']!='active' or info['SubState']!='running' or info['MainPID']=='0' or ident!=baseline[service]:
    row['errors'].append(service+': state or process changed')
  except Exception as e:row['errors'].append(service+': '+type(e).__name__)
 try:
  with opener.open('https://127.0.0.1:8080/api/health',timeout=5) as response:
   health=json.load(response)
   row['checks']['https']={'status':health.get('status'),'version':health.get('version'),'production':health.get('production')}
   if health.get('status')!='ok' or health.get('version')!=sys.argv[2] or health.get('production') is not True:row['errors'].append('HTTPS health mismatch')
 except Exception as e:row['errors'].append('HTTPS: '+type(e).__name__)
 try:
  listeners=cmd('ss','-ltnH')
  for port in (8080,8181):
   ok=any(len(l.split())>=4 and l.split()[3].endswith(':'+str(port)) for l in listeners.splitlines())
   row['checks']['listen_'+str(port)]=ok
   if not ok:row['errors'].append('listener missing '+str(port))
 except Exception as e:row['errors'].append('listener check: '+type(e).__name__)
 try:
  row['checks']['disk_free_bytes']=shutil.disk_usage(p).free
  if row['checks']['disk_free_bytes']<5*1024**3:row['errors'].append('disk free below 5 GiB')
  db=p/'tuyaserver/data/tuyaserver.sqlite3'
  with sqlite3.connect(db.as_uri()+'?mode=ro',uri=True,timeout=3) as c:
   c.execute('PRAGMA query_only=ON')
   row['checks']['resource_history_rows']=c.execute('SELECT count(*) FROM host_resource_history').fetchone()[0]
   if n==1 or n%60==0 or row['elapsed_s']>=duration:
    result=c.execute('PRAGMA quick_check').fetchone()[0]
    row['checks']['sqlite_quick_check']=result
    if result!='ok':row['errors'].append('SQLite quick_check failed')
 except Exception as e:row['errors'].append('SQLite/resources: '+type(e).__name__)
 try:
  since='-65 sec' if n>1 else '-1 min'
  log=cmd('journalctl','--user','-u','tuyaserver.service','-u','tuyaserver-noise.service','--since',since,'-p','warning','-o','cat','--no-pager','-q')
  row['checks']['warning_lines']=len(log.splitlines()) if log!='-- No entries --' else 0
  if row['checks']['warning_lines']:row['errors'].append('journal warnings present')
 except Exception as e:row['errors'].append('journal: '+type(e).__name__)
 try:
  pid=int(row["checks"]["tuyaserver.service"]["MainPID"])
  port=next((int(v.split(b"=",1)[1]) for v in pathlib.Path(f"/proc/{pid}/environ").read_bytes().split(b"\0") if v.startswith(b"TUYA_FRIGATE_PORT=")),None)
  if port:
   with sqlite3.connect(db.as_uri()+"?mode=ro",uri=True,timeout=3) as read:
    ids=[v[0] for v in read.execute("SELECT id FROM camera_registry WHERE enabled=1 AND archived=0")]
   with opener.open(f"http://127.0.0.1:{port}/api/stats",timeout=4) as resp:
    cameras=json.load(resp)["cameras"]
   receiving=sum((cameras.get(k,{}).get("camera_fps") or 0)>0 for k in ids)
   row["checks"]["camera_counts"]={"enabled":len(ids),"receiving":receiving}
   if receiving!=len(ids):row["errors"].append("camera frame loss")
 except Exception as e:row["errors"].append("camera status: "+type(e).__name__)
 failures+=bool(row['errors'])
 write(row)
 if time.monotonic()-start>=duration:break
 time.sleep(min(interval,max(0,duration-(time.monotonic()-start))))
write({'event':'finish','utc':stamp(),'samples':n,'failed_samples':failures,'result':'PASS' if failures==0 else 'REVIEW'})
sys.exit(0 if failures==0 else 1)
