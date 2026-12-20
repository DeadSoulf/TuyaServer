'use strict';
// Executes the handlers from the Web HTML with synthetic HTTP and a minimal DOM.
const fs=require('node:fs'),assert=require('node:assert/strict'),vm=require('node:vm');
const html=fs.readFileSync(process.argv[2]||'app/index.html','utf8');
function section(first,last){const a=html.indexOf(first),b=html.indexOf(last,a+1);assert(a>=0&&b>a,'Missing '+first);return html.slice(a,b)}
for(const m of html.matchAll(/<script>([\s\S]*?)<\/script>/g))new vm.Script(m[1]);
const nodes={archiveClipExport:{},archiveClipStatus:{},archiveCamera:{value:'test_cam'},archiveCursor:{value:'1060'},archiveClipSeconds:{valueAsNumber:60}};
const requests=[],downloads=[],revoked=[];let response,release;
const ctx=vm.createContext({
 $:id=>nodes[id],isAdmin:()=>ctx.activeUser.role==='admin',activeUser:{role:'admin'},
 archiveEpoch:1,videoTab:'archive',archiveWindow:{after:1000,before:2000},
 archiveSegments:[{start:1050,end:1400}],validVideoId:id=>/^[a-zA-Z0-9_-]+$/.test(id),clock:String,
 AbortController,DOMException,Blob,URLSearchParams,fetch:(url,options)=>{requests.push([url,options]);return release?new Promise(r=>options.signal.addEventListener('abort',()=>r(response),{once:true})):response},
 URL:{createObjectURL:()=> 'blob:test',revokeObjectURL:url=>revoked.push(url)},setTimeout:fn=>fn(),
 document:{body:{append(){}},createElement:()=>({click(){downloads.push([this.href,this.download])},remove(){}})}
});
vm.runInContext(section('async function boundedVideoBlob(', 'async function fetchCompatible(')+section('let archiveClipRequest=null','function stopArchive()')
 +section('function archiveClipRange(', "$('archiveFull').onclick")
 +section('function cameraDiscoveryMac(', "$('onvifDiscover').onclick"),ctx);
async function main(){
 const call=()=>nodes.archiveClipExport.onclick();
 const reader=chunks=>({getReader(){return {async read(){return chunks.length?{done:false,value:chunks.shift()}:{done:true}},async cancel(){},releaseLock(){}}}});
 const good={ok:true,status:200,headers:{get:k=>k.toLowerCase()==='content-type'?'video/mp4':null},get body(){return reader([new Uint8Array(16)])}};
 for(const bad of [0,61,1.5,NaN]){
  nodes.archiveClipSeconds.valueAsNumber=bad;await call();assert.match(nodes.archiveClipStatus.textContent,/1–60/);
 }
 assert.equal(requests.length,0);
 const range=ctx.archiveClipRange,w=ctx.archiveWindow,segments=ctx.archiveSegments;
 assert.equal(range(1990,30,w,segments,2100),null);
 assert.equal(range(1060,30,w,segments,1070),null);
 assert.equal(range(1020,30,w,segments,2100),null);
 nodes.archiveClipSeconds.valueAsNumber=60;response=good;await call();
 assert.equal(requests[0][0],'/api/video/test_cam/export?after=1060&before=1120');
 assert.equal(requests[0][1].credentials,'same-origin');
 assert.deepEqual(downloads,[['blob:test','camera-test_cam-1060-1120.mp4']]);assert.deepEqual(revoked,['blob:test']);
 response={ok:false,status:403};await call();assert.match(nodes.archiveClipStatus.textContent,/Нет доступа/);
 response={...good,headers:{get:()=> 'text/html'}};await call();assert.match(nodes.archiveClipStatus.textContent,/Не удалось/);
 response={...good,body:reader([])};await call();assert.match(nodes.archiveClipStatus.textContent,/Неполный/);
 response={...good,headers:{get:k=>k.toLowerCase()==='content-type'?'video/mp4':'16777217'}};await call();assert.match(nodes.archiveClipStatus.textContent,/размер/);
 await assert.rejects(ctx.boundedVideoBlob({...good,body:reader([new Uint8Array(9)])},8,new AbortController().signal),/слишком большой/);
 response=good;release=true;const pending=call();assert.equal(nodes.archiveClipExport.disabled,true);
 ctx.cancelArchiveClip();await pending;
 assert.equal(requests.at(-1)[1].signal.aborted,true);
 assert.equal(nodes.archiveClipExport.disabled,false);assert.equal(nodes.archiveClipStatus.textContent,'');
 ctx.activeUser={role:'viewer'};const count=requests.length;await call();assert.equal(requests.length,count);
 assert.equal(downloads.length,1);
 assert.equal(ctx.cameraDiscoveryMac('02-AA-BB-CC-DD-EE'),'02:aa:bb:cc:dd:ee');assert.equal(ctx.cameraDiscoveryMac('ff:ff:ff:ff:ff:ff'),'');assert.equal(ctx.cameraDiscoveryMac('00:00:00:00:00:00'),'');
 const label=ctx.cameraDiscoveryLabel;
 assert.match(label({protocol:'mdns',mdns:true}),/mDNS.*RTSP/);
 assert.doesNotMatch(label({protocol:'mdns',mdns:true}),/SSDP/);
 assert.match(label({protocol:'onvif',onvif_port:8000,ssdp:true,http_port:80,mdns:true}),/ONVIF 8000.*SSDP.*mDNS/);
 assert.equal(label({protocol:'ssdp',ssdp:true,http_port:8080}).match(/SSDP/g).length,1);
 assert.match(label({protocol:'sadp',sadp:true,vendor:'Hikvision-family',model:'DS-2CD-Test',device_kind:'ipc',sdk_port:8000}),/SADP.*DS-2CD-Test.*IP-камера.*SDK 8000/);
 const registered=ctx.cameraDiscoveryRegistration({address:'192.168.1.2',registry_status:'added',registered_cameras:[{id:'a',archived:false},{id:'b',archived:false}]});
 assert.equal(registered.state,'added');assert.equal(registered.rows.length,2);assert.match(ctx.cameraDiscoveryRegistryLabel(registered),/Уже добавлено.*2/);
 assert.equal(ctx.cameraDiscoveryRegistration({address:'192.168.1.2',registry_status:'added'},[{address:'192.168.1.2',archived:true}]).state,'archived');
 assert.equal(ctx.cameraDiscoveryRegistration({address:'192.168.1.2',registry_status:'added'},[]).state,'new');
 assert.equal(ctx.cameraDiscoveryRegistration({address:'192.168.1.2'},null).state,'unknown');
 const groups=ctx.cameraDiscoveryGroups({devices:[{protocol:'onvif'},{protocol:'rtsp'},{protocol:'lan_hint'}],stream_candidates:[{protocol:'mdns'}],other_hosts:[{source:'arp_cache'}]});
 assert.equal(groups[0].length,1);assert.equal(groups[1].length,2);assert.equal(groups[2].length,2);
 assert.match(label({protocol:'new'}),/неизвестен/);
 assert.match(label({protocol:'rtsp',rtsp_ports:[8554],rtsp_open_ports:[554],vendor_open_ports:[37777]}),/Ответ RTSP 8554.*Открытый порт RTSP 554.*Фирменные порты/);
 assert.match(label({protocol:'mjpeg',mjpeg_ports:[81]}),/возможный MJPEG.*81/);
 assert.equal(ctx.cameraDiscoveryDefaults({rtsp_ports:[8554]}).port,8554);
 assert.equal(ctx.cameraDiscoveryDefaults({mjpeg_ports:[81]}).transport,'http_mjpeg');
 assert.equal(ctx.cameraDiscoveryDefaults({vendor_open_ports:[37777]}),null);
 assert.equal(ctx.cameraDiscoveryDefaults({rtsp_ports:[0,65536,'554']}),null);
 // Exercise actual discovery renderer with a minimal synthetic DOM, including
 // immediate relabeling after the registry refresh and explicit NVR channel action.
 function node(tag,text){return {tag,textContent:text||'',children:[],style:{},append(...v){this.children.push(...v)},replaceChildren(...v){this.children=v},setAttribute(k,v){this[k]=v}}}
 const foundNodes={onvifDiscover:node('button'),onvifDevices:node('div'),onvifStatus:node('p')};
 const snapshot={devices:[{address:'192.168.1.2',device_kind:'ipc',protocol:'sadp',registry_status:'added',registered_cameras:[{id:'a',name:'Front',port:554,enabled:true,archived:false}]},{address:'192.168.1.3',device_kind:'recorder',protocol:'sadp',registry_status:'added',registered_cameras:[{id:'b',name:'Channel 1',port:554,enabled:true,archived:false}]},{address:'192.168.1.4',device_kind:'ipc',protocol:'sadp',registry_status:'new',registered_cameras:[]}]};
 ctx.activeUser={role:'admin'};ctx.$=id=>foundNodes[id];ctx.el=node;ctx.run=f=>f();ctx.api=async()=>snapshot;ctx.cameraList=async()=>{};ctx.cameraDiscoveryView=null;
 vm.runInContext(section("$('onvifDiscover').onclick", 'let cameraFrameId'),ctx);
 await foundNodes.onvifDiscover.onclick();
 const cards=()=>foundNodes.onvifDevices.children[1].children;
 const captions=card=>card.children.map(n=>n.textContent);
 assert.ok(captions(cards()[0]).some(s=>s.includes('Уже добавлено')));
 assert.ok(captions(cards()[0]).some(s=>s.includes('Изменить: Front')));
 assert.ok(!captions(cards()[0]).some(s=>s.startsWith('Добавить')));
 assert.ok(captions(cards()[1]).includes('Добавить другой канал / поток'));
 assert.ok(captions(cards()[2]).includes('Добавить'));
 ctx.cameraDiscoveryView.refresh([{id:'new',address:'192.168.1.4',name:'New camera',port:554,archived:false,enabled:true},{id:'a',address:'192.168.1.2',name:'Front',port:554,archived:true,enabled:false}]);
 assert.ok(captions(cards()[0]).some(s=>s.startsWith('В архиве')));
 assert.ok(captions(cards()[2]).some(s=>s.includes('Уже добавлено')));
 assert.ok(!captions(cards()[2]).includes('Добавить'));
 // Compact cards retain actions, but technical details are collapsed.
 vm.runInContext(section('function formatDetectionStatus(', 'async function frigateCheck(')+section('function cameraSyncMessage(', 'async function cameraList('),ctx);
 const diagnostic=ctx.cameraDiagnosticCard({id:'cam_internal',state:'receiving',fps:5,detection:{enabled:false},go2rtc:{main:{state:'negotiated',codecs:['H264']}}},'Front',ctx.activeUser);
 assert.deepEqual(captions(diagnostic),['Front','Видео поступает','Посмотреть кадр','']);
 const detail=diagnostic.children[3];assert.equal(detail.tag,'details');assert.notEqual(detail.open,true);assert.ok(captions(detail).includes('ID: cam_internal'));assert.ok(captions(detail).includes('5 FPS'));assert.ok(captions(detail).some(x=>x.includes('Детекция выключена')));
 const registry={id:'cam_internal',name:'Front',address:'192.168.1.2',port:554,enabled:true,pending:false,archived:false,revision:2};
 const compact=ctx.cameraRegistryCard(registry,ctx.activeUser);
 assert.deepEqual(captions(compact),['Front','Включена','Настройки','']);
 assert.ok(captions(compact.children[3]).includes('192.168.1.2:554'));
 assert.ok(captions(compact.children[3]).includes('Убрать из активных'));
 assert.ok(!captions(compact.children[3]).includes('Передать настройки Frigate'));
 assert.ok(!captions(compact).includes('Повторить синхронизацию'));
 assert.doesNotMatch(section('id="videoPanesettings"','id="integrations"'),/id="cameraRestartFrigate"/);
 assert.doesNotMatch(section('async function openCameraDetection(', 'async function cameraList('),/Сохранить черновик|Передать настройки Frigate/);
 const ptz=ctx.cameraRegistryCard({...registry,transport:'rtsp_tcp'},ctx.activeUser,true);assert.ok(captions(ptz).includes('PTZ · управление'));
 assert.ok(!captions(ctx.cameraRegistryCard({...registry,transport:'rtsp_tcp',pending:true},ctx.activeUser,true)).includes('PTZ · управление'));
 const pendingCard=ctx.cameraRegistryCard({...registry,pending:true},ctx.activeUser);
 assert.ok(captions(pendingCard).includes('Повторить синхронизацию'));
 assert.ok(captions(pendingCard).includes('Включена · Не передано'));
 const restartPending=ctx.cameraRegistryCard({...registry,restart_required:true,transport:'rtsp_tcp'},ctx.activeUser,true);
 assert.ok(captions(restartPending).includes('Повторить синхронизацию'));
 assert.ok(captions(restartPending).includes('Включена · Перезапуск не подтверждён'));
 assert.ok(!captions(restartPending).includes('PTZ · управление'));
 // A normal save/archive/detection issues only the mutation request; Frigate
 // synchronization is a server operation. The retry button appears only on failure.
 const admin=ctx.activeUser,manager=node('p'),saveNodes={cameraManagerStatus:manager};ctx.$=id=>saveNodes[id];ctx.confirm=()=>true;
 const syncRequests=[];let syncResult={pending:false,restart_required:false,restart_requested:true};
 ctx.api=async(path,body)=>{syncRequests.push([path,body]);return syncResult};
 ctx.cameraList=async()=>{};
 const retry=pendingCard.children.find(x=>x.textContent==='Повторить синхронизацию');
 await retry.onclick();assert.equal(syncRequests.length,1);assert.equal(syncRequests[0][0],'cameras/apply');assert.equal(syncRequests[0][1].id,registry.id);assert.match(manager.textContent,/Запрос перезапуска принят.*проверьте видео/i);
 syncResult={pending:true,restart_required:false,restart_requested:false};await retry.onclick();assert.match(manager.textContent,/не переданы/);
 syncResult={pending:false,restart_required:true,restart_requested:false};await retry.onclick();assert.match(manager.textContent,/перезапуска не подтверждён/);assert.equal(manager.children.length,0);
 const archive=compact.children[3].children.find(x=>x.textContent==='Убрать из активных');
 syncRequests.length=0;syncResult={pending:false,restart_required:false,restart_requested:true};await archive.onclick();assert.deepEqual(syncRequests.map(x=>x[0]),['cameras/archive']);assert.match(manager.textContent,/перезапуска принят/);
 // Old backend compatibility is conditional, not a routine second action.
 ctx.cameraSyncStatus({saved:true,restart_required:true},ctx.activeUser);assert.equal(manager.children.length,1);
 assert.equal(manager.children[0].textContent,'Повторить перезапуск Frigate');syncRequests.length=0;syncResult={restart_requested:true};await manager.children[0].onclick();assert.deepEqual(syncRequests.map(x=>x[0]),['cameras/restart-frigate']);assert.match(manager.textContent,/перезапуска принят/);
 manager.children=[];
 // Execute the actual save form with synthetic values and verify one POST.
 Object.assign(saveNodes,{cameraEditForm:{},cameraSave:{disabled:false},cameraEditStatus:{},cameraEditDialog:{close(){}},camEnabled:{checked:true},camDetect:{checked:false},camChangeSecret:{checked:false}});
 for(const [name,value] of Object.entries({camName:'Front',camMac:'',camAddress:'192.0.2.7',camPort:'554',camMain:'/fixture',camSub:'',camMode:'continuous',camDays:'30',camTransport:'rtsp_tcp',camUsername:'',camPassword:''}))saveNodes[name]={value};
 ctx.cameraCredentialChoiceNeeded=()=>false;ctx.cameraVerifyRequest=null;ctx.cameraEditing=null;
 vm.runInContext(section('var cameraCreateGuard=', 'function cameraVendorPaths(')+section("$('cameraEditForm').onsubmit=async",'function cameraDiscoveryMac('),ctx);
 syncRequests.length=0;syncResult={id:registry.id,pending:false,restart_required:false,restart_requested:true};await saveNodes.cameraEditForm.onsubmit({preventDefault(){}});assert.deepEqual(syncRequests.map(x=>x[0]),['cameras']);assert.match(manager.textContent,/перезапуска принят/);assert.equal(saveNodes.cameraSave.disabled,false);
 // Lost create response after a possible DB commit: don't send a duplicate id=''.
 const submit=()=>saveNodes.cameraEditForm.onsubmit({preventDefault(){}});let closeCount=0;saveNodes.cameraEditDialog.close=()=>closeCount++;
 syncRequests.length=0;ctx.api=async(path,body)=>{syncRequests.push([path,body]);throw Error('response lost')};
 await submit();assert.equal(closeCount,1);assert.equal(ctx.cameraCreateGuard,'refresh');assert.match(manager.textContent,/Результат добавления неизвестен/);assert.equal(syncRequests.length,1);
 await submit();assert.equal(syncRequests.length,1);assert.equal(ctx.cameraCreateMayOpen(),false);
 // Background refresh and malformed explicit refresh do not unlock creation.
 saveNodes.cameraRegistry=node('div');ctx.cameraListEpoch=0;ctx.cameraDiscoveryView=null;
 vm.runInContext(section('async function cameraList(', "$('cameraEditForm').onsubmit=async"),ctx);
 ctx.api=async()=>({cameras:[registry]});await ctx.cameraList();assert.equal(ctx.cameraCreateGuard,'refresh');
 ctx.api=async()=>({unexpected:true});await ctx.cameraList(true);assert.equal(ctx.cameraCreateGuard,'refresh');
 ctx.api=async()=>({cameras:[registry]});await ctx.cameraList(true);assert.equal(ctx.cameraCreateGuard,'verify');assert.match(manager.textContent,/Проверьте, не была ли камера уже добавлена/);
 ctx.confirm=()=>false;assert.equal(ctx.cameraCreateMayOpen(),false);assert.equal(ctx.cameraCreateGuard,'verify');
 ctx.confirm=()=>true;assert.equal(ctx.cameraCreateMayOpen(),true);assert.equal(ctx.cameraCreateGuard,'');
 // A definite validation rejection keeps the form available for correction.
 syncRequests.length=0;ctx.api=async(path,body)=>{syncRequests.push([path,body]);const err=Error('Некорректное поле');err.httpStatus=400;throw err};
 await submit();assert.equal(ctx.cameraCreateGuard,'');assert.equal(closeCount,1);assert.match(saveNodes.cameraEditStatus.textContent,/Некорректное поле/);await submit();assert.equal(syncRequests.length,2);
 // Session revocation during Frigate sync can produce a 403 after local commit.
 ctx.api=async()=>{const err=Error('Недостаточно прав');err.httpStatus=403;throw err};await submit();assert.equal(ctx.cameraCreateGuard,'refresh');
 ctx.api=async()=>({cameras:[registry]});await ctx.cameraList(true);assert.equal(ctx.cameraCreateMayOpen(),true);
 // An unexpected success shape is also uncertain; don't equate 2xx with creation.
 ctx.api=async()=>({pending:false});await submit();assert.equal(ctx.cameraCreateGuard,'refresh');
 ctx.api=async()=>({cameras:[registry]});await ctx.cameraList(true);assert.equal(ctx.cameraCreateMayOpen(),true);
 // Real API attaches status only for an explicit HTTP rejection.
 const apiCtx=vm.createContext({mobileConnection(){},showLogin(){},fetch:async()=>({ok:false,status:409,json:async()=>({detail:'Conflict'})})});
 vm.runInContext(section('async function api(path,body)', 'function mobileConnection('),apiCtx);
 await assert.rejects(apiCtx.api('cameras',{}),e=>e.httpStatus===409);apiCtx.fetch=async()=>{throw Error('lost')};await assert.rejects(apiCtx.api('cameras',{}),e=>e.httpStatus===undefined);
 ctx.cameraList=async()=>{};

 // The detection dialog also submits exactly one mutation; exercise its real handler.
 let detectionDialog;ctx.document.body.append=n=>{detectionDialog=n};
 ctx.el=(tag,text)=>{const n=node(tag,text);Object.assign(n,{addEventListener(){},removeAttribute(k){delete this[k]},remove(){},showModal(){this.open=true},close(){this.open=false},checkValidity(){return true}});Object.defineProperty(n,'valueAsNumber',{get(){return Number(this.value)}});return n};
 const detectionSettings={zone_enabled:false,threshold:20,contour_area:50,object_score:0.6,left:0,top:0,right:1,bottom:1};
 ctx.api=async(path,body)=>{syncRequests.push([path,body]);return path.startsWith('cameras/detection/')?{revision:registry.revision,settings:detectionSettings}:syncResult};
 vm.runInContext(section('async function openCameraDetection(', 'function cameraSyncMessage('),ctx);
 await ctx.openCameraDetection(registry,admin);syncRequests.length=0;
 const detectSave=detectionDialog.children.find(x=>x.textContent==='Сохранить');assert.ok(detectSave);await detectSave.onclick();assert.deepEqual(syncRequests.map(x=>x[0]),['cameras/detection']);assert.match(manager.textContent,/перезапуска принят/);
 syncRequests.length=0;ctx.activeUser={role:'viewer'};await saveNodes.cameraEditForm.onsubmit({preventDefault(){}});await retry.onclick();await archive.onclick();await ctx.openCameraDetection(registry,admin);assert.equal(syncRequests.length,0);
 ctx.activeUser=admin;

 let edits=0;ctx.cameraEdit=()=>edits++;compact.children[2].onclick();assert.equal(edits,1);
 ctx.activeUser={role:'viewer'};compact.children[2].onclick();assert.equal(edits,1);
 console.log('WEB CAMERA PASS: source syntax, discovery, file handoff, errors, roles, sync/restart status, retry-only actions and duplicate-create guard');
}
main().catch(e=>{console.error(e);process.exitCode=1;});
