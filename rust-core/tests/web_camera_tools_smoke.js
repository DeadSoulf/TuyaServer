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
 AbortController,URLSearchParams,fetch:(url,options)=>{requests.push([url,options]);return release?new Promise(r=>options.signal.addEventListener('abort',()=>r(response),{once:true})):response},
 URL:{createObjectURL:()=> 'blob:test',revokeObjectURL:url=>revoked.push(url)},setTimeout:fn=>fn(),
 document:{body:{append(){}},createElement:()=>({click(){downloads.push([this.href,this.download])},remove(){}})}
});
vm.runInContext(section('let archiveClipRequest=null','function stopArchive()')
 +section('function archiveClipRange(', "$('archiveFull').onclick")
 +section('function cameraDiscoveryPorts(', "$('onvifDiscover').onclick"),ctx);
async function main(){
 const call=()=>nodes.archiveClipExport.onclick();
 const good={ok:true,status:200,headers:{get:()=> 'video/mp4'},blob:async()=>({size:16})};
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
 response={...good,blob:async()=>({size:0})};await call();assert.match(nodes.archiveClipStatus.textContent,/пустой/);
 response=good;release=true;const pending=call();assert.equal(nodes.archiveClipExport.disabled,true);
 ctx.cancelArchiveClip();await pending;
 assert.equal(requests.at(-1)[1].signal.aborted,true);
 assert.equal(nodes.archiveClipExport.disabled,false);assert.equal(nodes.archiveClipStatus.textContent,'');
 ctx.activeUser={role:'viewer'};const count=requests.length;await call();assert.equal(requests.length,count);
 assert.equal(downloads.length,1);
 const label=ctx.cameraDiscoveryLabel;
 assert.match(label({protocol:'mdns',mdns:true}),/mDNS.*RTSP/);
 assert.doesNotMatch(label({protocol:'mdns',mdns:true}),/SSDP/);
 assert.match(label({protocol:'onvif',onvif_port:8000,ssdp:true,http_port:80,mdns:true}),/ONVIF 8000.*SSDP.*mDNS/);
 assert.equal(label({protocol:'ssdp',ssdp:true,http_port:8080}).match(/SSDP/g).length,1);
 assert.match(label({protocol:'sadp',sadp:true,vendor:'Hikvision-family',model:'DS-2CD-Test',device_kind:'ipc',sdk_port:8000}),/SADP.*DS-2CD-Test.*IP-камера.*SDK 8000/);
 const groups=ctx.cameraDiscoveryGroups({devices:[{protocol:'onvif'},{protocol:'rtsp'},{protocol:'lan_hint'}],stream_candidates:[{protocol:'mdns'}],other_hosts:[{source:'arp_cache'}]});
 assert.equal(groups[0].length,1);assert.equal(groups[1].length,2);assert.equal(groups[2].length,2);
 assert.match(label({protocol:'new'}),/неизвестен/);
 assert.match(label({protocol:'rtsp',rtsp_ports:[8554],rtsp_open_ports:[554],vendor_open_ports:[37777]}),/Ответ RTSP 8554.*Открытый порт RTSP 554.*Фирменные порты/);
 assert.match(label({protocol:'mjpeg',mjpeg_ports:[81]}),/возможный MJPEG.*81/);
 assert.equal(ctx.cameraDiscoveryDefaults({rtsp_ports:[8554]}).port,8554);
 assert.equal(ctx.cameraDiscoveryDefaults({mjpeg_ports:[81]}).transport,'http_mjpeg');
 assert.equal(ctx.cameraDiscoveryDefaults({vendor_open_ports:[37777]}),null);
 assert.equal(ctx.cameraDiscoveryDefaults({rtsp_ports:[0,65536,'554']}),null);
 console.log('WEB CAMERA PASS: source syntax, mDNS/ONVIF/SSDP, range limits, file handoff, errors, denied role, cancellation');
}
main().catch(e=>{console.error(e);process.exitCode=1;});
