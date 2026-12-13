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
 vm.runInContext(section('function formatDetectionStatus(', 'async function frigateCheck(')+section('function cameraRegistryCard(', 'async function cameraList('),ctx);
 const diagnostic=ctx.cameraDiagnosticCard({id:'cam_internal',state:'receiving',fps:5,detection:{enabled:false},go2rtc:{main:{state:'negotiated',codecs:['H264']}}},'Front',ctx.activeUser);
 assert.deepEqual(captions(diagnostic),['Front','Видео поступает','Посмотреть кадр','']);
 const detail=diagnostic.children[3];assert.equal(detail.tag,'details');assert.notEqual(detail.open,true);assert.ok(captions(detail).includes('ID: cam_internal'));assert.ok(captions(detail).includes('5 FPS'));assert.ok(captions(detail).some(x=>x.includes('Детекция выключена')));
 const registry={id:'cam_internal',name:'Front',address:'192.168.1.2',port:554,enabled:true,pending:false,archived:false,revision:2};
 const compact=ctx.cameraRegistryCard(registry,ctx.activeUser);
 assert.deepEqual(captions(compact),['Front','Включена','Настройки','']);
 assert.ok(captions(compact.children[3]).includes('192.168.1.2:554'));
 assert.ok(captions(compact.children[3]).includes('Убрать из активных'));
 assert.ok(captions(compact.children[3]).includes('Передать настройки Frigate'));
 const ptz=ctx.cameraRegistryCard({...registry,transport:'rtsp_tcp'},ctx.activeUser,true);assert.ok(captions(ptz).includes('PTZ · управление'));
 assert.ok(!captions(ctx.cameraRegistryCard({...registry,transport:'rtsp_tcp',pending:true},ctx.activeUser,true)).includes('PTZ · управление'));
 const pendingCard=ctx.cameraRegistryCard({...registry,pending:true},ctx.activeUser);
 assert.ok(captions(pendingCard).includes('Передать настройки Frigate'));
 assert.ok(captions(pendingCard).includes('Включена · Не применено'));
 let edits=0;ctx.cameraEdit=()=>edits++;compact.children[2].onclick();assert.equal(edits,1);
 ctx.activeUser={role:'viewer'};compact.children[2].onclick();assert.equal(edits,1);
 console.log('WEB CAMERA PASS: source syntax, mDNS/ONVIF/SSDP, range limits, file handoff, errors, denied role, cancellation');
}
main().catch(e=>{console.error(e);process.exitCode=1;});
