import pathlib,tempfile,subprocess,sqlite3,socket,ssl,urllib.request,urllib.error,json,time,sys
# All requests use an isolated loopback fixture and synthetic credentials.
binary,ui=map(lambda x:pathlib.Path(x).resolve(),sys.argv[1:3])
with tempfile.TemporaryDirectory(prefix='camera-path-check-') as td:
 p=pathlib.Path(td);data=p/'data';data.mkdir(mode=0o700)
 password=subprocess.check_output([str(binary),'init',str(data)],text=True).strip()
 cert=p/'cert.pem';key=p/'key.pem'
 subprocess.run(['openssl','req','-x509','-newkey','rsa:2048','-nodes','-days','1','-subj','/CN=localhost','-addext','subjectAltName=IP:127.0.0.1','-keyout',str(key),'-out',str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
 with socket.socket() as s:s.bind(('127.0.0.1',0));port=s.getsockname()[1]
 url=f'https://127.0.0.1:{port}';ctx=ssl.create_default_context(cafile=str(cert))
 env={'PATH':'/usr/bin:/bin','TUYA_RUST_PRODUCTION':'1','TUYA_RUST_COMBINED':'1','TUYA_RUST_COMBINED_WRITE':'1','TUYA_PREVIEW_ADMIN_WRITE':'1','TUYA_PREVIEW_WEB_UI':str(ui),'TUYA_RUST_BIND_IPV4':'127.0.0.1','TUYA_RUST_HTTPS_HOSTS':'fixture.invalid','TUYA_NETWORKS':'192.168.100.0/24'}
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
   verification={'id':'','revision':0,'address':'192.168.100.10','port':554,'transport':'rtsp_tcp','main_path':'/fixture','sub_path':''}
   req('/api/cameras/verify-streams',verification,status=401)
   req('/api/cameras/verify-streams',verification,cookie,403,False)
   req('/api/cameras/verify-streams',dict(verification,address='127.0.0.1'),cookie,400)
   req('/api/cameras/verify-streams',dict(verification,main_path='//outside'),cookie,400)
   req('/api/cameras/verify-streams',dict(verification,main_path='stored:'),cookie,400)
   req('/api/cameras/verify-streams',dict(verification,username='fixture'),cookie,400)
   for transport in ['rtsp_tcp','rtsp_udp','http_mjpeg','http_flv','rtmp']:
    secret='/synthetic_segment/stream?token=synthetic_query'
    body={'id':'','revision':0,'name':'Synthetic camera','address':'192.168.100.10','port':554,'main_path':secret,'sub_path':'/sub?pass=synthetic_sub','username':'fixture','password':'synthetic_credential','enabled':False,'mode':'continuous','days':30,'transport':transport,'mac':'02-AA-BB-CC-DD-EE'}
    r=req('/api/cameras',body,cookie)[0];cid=r['id'];assert r['mac']=='02:aa:bb:cc:dd:ee';assert r['main_path']=='stored:' and r['sub_path']=='stored:'
    assert 'synthetic_query' not in json.dumps(r) and 'synthetic_segment' not in json.dumps(r)
    listed=req('/api/cameras',cookie=cookie)[0];assert 'synthetic_query' not in json.dumps(listed)
    with sqlite3.connect(data/'tuyaserver.sqlite3') as c:
     main,sub=c.execute('SELECT main_path,sub_path FROM camera_registry WHERE id=?',(cid,)).fetchone()
     assert main.startswith('path:') and sub.startswith('path:') and 'synthetic' not in main+sub
    body.update(id=cid,revision=r['revision'],main_path='stored:',sub_path='stored:');body.pop('username');body.pop('password')
    check={k:body[k] for k in ['id','revision','address','port','transport','main_path','sub_path']}
    req('/api/cameras/verify-streams',dict(check,address='192.168.100.11'),cookie,400)
    req('/api/cameras/verify-streams',dict(check,port=555),cookie,400)
    req('/api/cameras/verify-streams',dict(check,revision=0),cookie,409)

    req('/api/cameras',dict(body,address='192.168.100.11'),cookie,400)
    req('/api/cameras',dict(body,address='192.168.100.11',main_path='/replacement',sub_path=''),cookie,400)
    req('/api/cameras',dict(body,port=555),cookie,400)
    req('/api/cameras',dict(body,main_path=main),cookie,400)
    updated=req('/api/cameras',body,cookie)[0];assert updated['main_path']=='stored:' and updated['revision']==body['revision'] and updated['pending']
    req('/api/cameras',dict(body,revision=0),cookie,409)
    mobile_list=req('/api/v1/cameras',bearer=mobile)[0];assert 'synthetic_query' not in json.dumps(mobile_list)
    body.update(revision=updated['revision'],sub_path='')
    updated=req('/api/v1/cameras',body,bearer=mobile)[0];assert updated['sub_path']=='' and not updated['has_substream']
    if transport=='rtsp_tcp':
     route='/api/cameras/detection/'+cid
     req(route,status=401);req(route,bearer=mobile,status=401)
     draft=req(route,cookie=cookie)[0];assert not draft['configured']
     settings=dict(draft['settings'],zone_enabled=True,left=0.1,top=0.2,right=0.8,bottom=0.9,threshold=40,contour_area=30,object_score=0.8)
     body_detection={'id':cid,'revision':updated['revision'],'settings':settings}
     req('/api/cameras/detection',dict(body_detection,settings=dict(settings,right=0.01)),cookie,400)
     req('/api/cameras/detection',body_detection,status=401)
     result=req('/api/cameras/detection',body_detection,cookie)[0]
     assert result['pending'] and result['revision']==updated['revision']+1
     assert req(route,cookie=cookie)[0]['settings']==settings
     req('/api/cameras/detection',body_detection,cookie,409)
     updated['revision']=result['revision']
     marker={'id':'marker','kind':'camera','name':'Synthetic camera','x':50,'y':60,'w':20,'h':20,'angle':30,'fov':90,'range':100,'device':'camera:'+cid,'room':''}
     plan={'id':None,'revision':0,'name':'Synthetic camera map','objects':[marker]}
     req('/api/site-plans/save',plan,status=401)
     req('/api/site-plans/save',dict(plan,objects=[dict(marker,kind='device')]),cookie,400)
     req('/api/site-plans/save',dict(plan,objects=[dict(marker,device='camera:cam_'+'0'*32)]),cookie,403)
     saved=req('/api/site-plans/save',plan,cookie)[0]
     route='/site-plans/'+str(saved['id'])
     loaded=req('/api'+route,cookie=cookie)[0]
     assert loaded['objects'][0]['device']=='camera:'+cid
     assert req('/api/v1'+route,bearer=mobile)[0]==loaded
     req('/api/site-plans/save',dict(plan,id=saved['id'],revision=0),cookie,409)
    with sqlite3.connect(data/'tuyaserver.sqlite3') as c:
     assert c.execute('SELECT sub_path FROM camera_registry WHERE id=?',(cid,)).fetchone()[0]==''
    archived=req('/api/cameras/archive',{'id':cid,'revision':updated['revision']},cookie)[0];assert 'synthetic' not in json.dumps(archived)
   # A legacy plaintext row is hidden immediately and converted on edit.
   with sqlite3.connect(data/'tuyaserver.sqlite3') as c:
    c.execute('UPDATE camera_registry SET main_path=?,sub_path=? WHERE id=?',('/legacy?pass=synthetic_legacy','',cid))
   listed=req('/api/cameras',cookie=cookie)[0];assert 'synthetic_legacy' not in json.dumps(listed)
   row=next(x for x in listed['cameras'] if x['id']==cid)
   body={'id':cid,'revision':row['revision'],'name':'Legacy','address':row['address'],'port':row['port'],'main_path':'stored:','sub_path':'','enabled':False,'mode':'off','days':30,'transport':row['transport']}
   req('/api/cameras',body,cookie)
   with sqlite3.connect(data/'tuyaserver.sqlite3') as c:
    main=c.execute('SELECT main_path FROM camera_registry WHERE id=?',(cid,)).fetchone()[0];assert main.startswith('path:') and 'synthetic_legacy' not in main
   print('PASS: camera paths hidden, sealed, bound, compatible, legacy protected; MAC and shared camera plan contract')
  finally:
   proc.terminate()
   try:proc.wait(timeout=10)
   except subprocess.TimeoutExpired:proc.kill();proc.wait()
