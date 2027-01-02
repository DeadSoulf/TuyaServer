'use strict';
const assert=require('node:assert/strict'),fs=require('node:fs'),vm=require('node:vm');
const s=fs.readFileSync(process.argv[2],'utf8');
const code=s.slice(s.indexOf('function siteFitBounds('),s.indexOf('const site=(()=>{'));
const context={};vm.createContext(context);vm.runInContext(code,context);
const fit=context.siteFitBounds;
assert.equal(fit([]).scale,1);
const a={kind:'building',name:'House',x:-4000,y:-4000,w:1000,h:1000};
const b={kind:'camera',name:'Camera',x:4000,y:4000,range:600};
const f=fit([a,b]);
for(const [x,y] of [[a.x,a.y],[a.x+a.w,a.y+a.h],[b.x-b.range,b.y-b.range],[b.x+b.range,b.y+b.range]]){
 assert(x*f.scale+f.ox>=0&&x*f.scale+f.ox<=800);
 assert(y*f.scale+f.oy>=0&&y*f.scale+f.oy<=600);
}
assert(f.scale<.5);
console.log('MAP FIT PASS: empty plan and distant buildings/camera field');

const readingCode=s.slice(s.indexOf('function siteMapReading('),s.indexOf('function siteFitBounds('));
vm.runInContext(readingCode,context);
const reading=context.siteMapReading;
const t={id:'103',label:'Температура',unit:'°C',value:23.5},h={id:'101',label:'Влажность',unit:'%',value:48};
const p={kind:'climate',transport:'zigbee',fresh:true,metrics:[t,h]};
assert.equal(reading(p),'23,5 °C · 48 %');
assert.equal(reading({...p,fresh:false}),'— °C · — %');
assert.equal(reading(p,45001),'— °C · — %');
assert.equal(reading({...p,metrics:[{...t,value:0}]}),'0 °C');
assert.equal(reading({...p,metrics:[{...t,value:null}]}),'— °C');
assert.equal(reading({...p,kind:'smart_meter',transport:'wifi',metrics:[t]}),'');
assert.equal(reading({...p,kind:'other',metrics:[{...t,label:'Температура корпуса'}]}),'');
const esp={transport:'esphome',fresh:true,metrics:[{kind:'sensor',class:'temperature',unit:'°C',value:-5.27}]};
assert.equal(reading(esp),'-5,27 °C');
assert.equal(reading({...esp,fresh:false}),'— °C');
assert.equal(reading({...esp,metrics:[{...esp.metrics[0],kind:'number'}]}),'');
const ya=age=>({...p,transport:'yandex',metrics:[{...t,id:'temperature',age_seconds:age},{...h,id:'humidity',age_seconds:0}]});
assert.equal(reading(ya(1800)),'23,5 °C · 48 %');
for(const age of [null,undefined,1801,-1])assert.equal(reading(ya(age)),'— °C · 48 %');
assert.equal(reading(ya(1800),1000),'23,5 °C · 48 %');
assert.equal(reading({...ya(2),fresh:false}),'— °C · — %');
assert.equal(reading({...p,metrics:[{...t,id:'102',label:'Уставка'}]}),'— °C');
console.log('MAP READINGS PASS: fresh, stale, missing, zero, negative, cloud cache and case temperature');

assert(!s.includes('overviewPlanMount'));
assert(s.includes('data-page="sitemap"'));
assert(s.includes("await page('overview')"));
assert(s.includes("const showPlan=site.mount(id)"));
const rotated={id:'r',kind:'room',name:'Room',x:200,y:100,w:100,h:80,angle:90};
const roomAt=Function(s.slice(s.indexOf('function siteRoomAt('),s.indexOf('function siteFitBounds('))+';return siteRoomAt')();
assert.equal(roomAt([rotated],160,150),'r');
assert.equal(roomAt([rotated],250,150),'');
const rotatedFit=fit([rotated]);
for(const [x,y] of [[200,100],[200,200],[120,100],[120,200]]){
 assert(x*rotatedFit.scale+rotatedFit.ox>=0&&x*rotatedFit.scale+rotatedFit.ox<=800);
 assert(y*rotatedFit.scale+rotatedFit.oy>=0&&y*rotatedFit.scale+rotatedFit.oy<=600);
}
async function editorSmoke(){
 class E{
  constructor(tag='div',text=''){this.tag=tag;this.textContent=text;this.children=[];this.attrs={};this.hidden=false;this.disabled=false;this.value='';this.checked=true;this.dataset={};this.classList={toggle(){}};this.handlers={}}
  append(...items){for(const item of items){if(item instanceof E){if(item.parentNode)item.parentNode.children=item.parentNode.children.filter(x=>x!==item);item.parentNode=this;}this.children.push(item)}}
  replaceChildren(...items){this.children=items}
  setAttribute(k,v){this.attrs[k]=String(v)}
  addEventListener(k,v){this.handlers[k]=v}
  querySelectorAll(){return []}
  contains(){return false}
  setPointerCapture(){}
  createSVGPoint(){return {matrixTransform(){return this}}}
  getScreenCTM(){return {inverse(){return null}}}
 }
 const nodes=new Map(),$=id=>{if(!nodes.has(id))nodes.set(id,new E(id));return nodes.get(id)};
 const editorNodes=['siteNew','siteRename','siteDelete','siteCommit','siteUndo','siteRedo','siteList'].map($);
 $('sitemap').querySelectorAll=()=>editorNodes;
 $('deviceInventoryWarning').hidden=true;
 $('siteSearch').value='';
 const room={id:'r',kind:'room',name:'Кухня',x:0,y:0,w:200,h:200,angle:0,fov:90,range:100,device:'',room:''};
 const marker={id:'d',kind:'device',name:'Термометр',x:80,y:100,w:120,h:80,angle:0,fov:90,range:100,device:'zigbee:g/d',room:'r'};
 const sample='UklGRjIAAABXRUJQVlA4ICYAAADQAgCdASogABgAPm00lkekIyIhKAgAgA2JaQAAPaOgAP77IYAAAA==';
 const image={...room,id:'bg',kind:'image',name:'Фон плана',w:800,h:600,image:sample};
 const apartment={id:2,name:'Квартира',revision:1,objects:[image]};
 let stored={id:1,name:'Дом',revision:1,objects:[room,marker]},writes=0;
 const clone=x=>JSON.parse(JSON.stringify(x)),raw={source_key:'zigbee:g/d',profile:{...p,fresh:true}},device={type:'zigbee',name:'Термометр',raw,online:true,status:'В сети'};
 let poll,refresh,hold,offline=false,detailReads=0,targetPage=null,writable=true,busyOnce=false,saveAttempts=0,conflictOnAttempt=0;
 const api=async(path,body)=>{
  if(path==='site-plans')return {plans:[{id:1,name:stored.name,revision:stored.revision},{id:2,name:apartment.name,revision:1}],writable};
  if(path==='site-plans/1'){detailReads++;const data=clone(stored);if(hold){const pending=hold;hold=null;await pending}return data}
  if(path==='site-plans/2')return clone(apartment);
  if(path==='site-plans/save'){saveAttempts++;if(busyOnce){busyOnce=false;throw Object.assign(Error('Контроллер занят; план не сохранён. Повторите позже'),{httpStatus:409})}if(conflictOnAttempt===saveAttempts)stored.revision++;if(body.revision!==stored.revision)throw Object.assign(Error('Conflict'),{httpStatus:409});writes++;stored={...clone(body),id:1,revision:stored.revision+1};return {id:1,revision:stored.revision}}
  if(path==='cameras'||path==='frigate/status')return {cameras:[]};
  if(path==='site-plans/readings'&&offline)throw Error('offline');
  if(path==='site-plans/readings')return {devices:[{...p,id:marker.device}]};
  throw Error('unexpected API '+path);
 };
 const inventory=[device];
 const deps={$,el:(tag,t)=>new E(tag,t),energySVG:(tag,attrs,t)=>{const n=new E(tag,t);n.attrs=attrs;return n},energyOption:(n,v,t)=>n.append({value:v,textContent:t}),window:{addEventListener(){}},document:{hidden:false},setInterval:(fn,ms)=>{if(ms===5000)poll=fn;if(ms===20000)refresh=fn},activeUser:{role:'admin'},isAdmin:()=>deps.activeUser.role==='admin',canOperate:()=>deps.activeUser.role==='admin',api,inventorySources:new Set(['zigbee','yandex']),combinedInventory:()=>inventory,orderKey:d=>d.raw.source_key,espMapEntries:()=>[],espRefresh:async()=>{},loadDevices:async()=>{},loadingDevices:false,artworkURL:()=>'',artworkImage:()=>new E('img'),performance:{now:()=>1},structuredClone:clone,confirm:()=>true,run:fn=>fn(),page:id=>{targetPage=id}};
 const fragment=s.slice(s.indexOf('function siteMapReading('),s.indexOf('\nlet uiEvents='));
 const site=Function(...Object.keys(deps),fragment+';return site')(...Object.values(deps));
 const hasText=(n,t)=>n.textContent===t||n.children.some(c=>c instanceof E&&hasText(c,t));
 assert(!site.mount('overview'));assert($('sitemap').hidden);assert.equal($('sitemap').parentNode,$('sitePage'));await site.open();await poll();assert.equal(detailReads,0);assert.equal(writes,0);
 assert(site.mount('sitemap'));assert(!$('sitemap').hidden);await site.open();
 assert($('siteNew').hidden&&$('siteAdd').hidden&&$('siteCommit').hidden);
 assert(!$('siteEdit').hidden&&!$('siteEdit').disabled);await $('siteEdit').onclick();assert.equal(targetPage,'siteEditor');
 assert(hasText($('siteWorld'),'23,5 °C'));
 const temperature=$('siteWorld').children.find(n=>n.textContent==='23,5 °C');assert.equal(temperature.attrs.x,100);assert.equal(temperature.attrs.y,100);assert.equal(temperature.attrs.opacity,.45);assert(!hasText($('siteWorld'),'Термометр'));
 assert.equal(writes,0);
 offline=true;refresh();await new Promise(setImmediate);
 assert(hasText($('siteWorld'),'— °C'));
 offline=false;t.value=21.37;refresh();await new Promise(setImmediate);
 assert(hasText($('siteWorld'),'21,37 °C'));assert.equal(writes,0);
 t.value=23.5;refresh();await new Promise(setImmediate);
 stored.objects.push({...marker,id:'d2',room:''});stored.revision++;await poll();
 assert.equal($('siteWorld').children.filter(n=>n.textContent==='23,5 °C').length,2);
 stored.objects.pop();stored.revision=1;await poll();
 assert.equal(writes,0);
 $('sitePlan').value='2';await $('sitePlan').onchange();
 const bg=$('siteWorld').children.find(n=>n.tag==='image');
 assert.equal(bg.attrs.href,'data:image/webp;base64,'+sample);
 assert.equal(bg.attrs.preserveAspectRatio,'xMidYMid meet');
 assert.equal(bg.attrs.width,800);assert.equal(bg.attrs.height,600);
 $('sitePlan').value='1';await $('sitePlan').onchange();
 assert(hasText($('siteWorld'),'23,5 °C'));
 assert(!$('siteWorld').children.some(n=>n.tag==='image'));
 assert.equal(writes,0);
 assert(site.mount('siteEditor'));assert.equal($('sitemap').parentNode,$('sitePage'));assert(!$('sitemap').hidden);await site.open();
 assert(!$('siteNew').hidden&&!$('siteAdd').hidden&&$('siteEdit').hidden);
 $('siteAdd').onclick({target:{closest:()=>({dataset:{siteAdd:'wall'}})}});
 assert(hasText($('siteWorld'),'Стена'));
 $('siteUndo').onclick();assert(!hasText($('siteWorld'),'Стена'));
 $('siteRedo').onclick();assert(hasText($('siteWorld'),'Стена'));
 await $('siteCommit').onclick();assert.equal(writes,1);assert(stored.objects.some(o=>o.kind==='wall'));
 assert(site.allowNavigation('overview'));assert(!site.mount('overview'));assert($('sitemap').hidden);const hiddenReads=detailReads;await site.open();await poll();assert.equal(detailReads,hiddenReads);assert.equal($('sitemap').parentNode,$('sitePage'));
 assert(site.mount('sitemap'));await site.open();
 assert($('siteNew').hidden&&$('siteAdd').hidden&&$('siteCommit').hidden);
 assert(stored.objects.some(o=>o.kind==='wall'));assert.equal(writes,1);
 const before=detailReads;await poll();assert.equal(detailReads,before);
 stored.revision++;stored.objects[1].x=320;
 await poll();assert.equal(detailReads,before+1);assert.equal(writes,1);
 assert($('siteSave').textContent.includes('ревизия 3'));
 assert(site.mount('siteEditor'));await site.open();
 const h=$('siteSvg').handlers;
 const start={pointerId:1,target:{closest:s=>s==='[data-object]'?{dataset:{object:'d'}}:null},button:0,clientX:50,clientY:50};
 const move={...start,clientX:180};
 h.pointerdown(start);h.pointermove(move);await poll();h.pointercancel({...move,type:'pointercancel'});
 assert.equal(writes,1);assert($('siteCommit').disabled);
 h.pointerdown(start);h.pointermove(move);await h.pointerup({...move,type:'pointerup'});
 assert.equal(writes,2);assert(stored.objects[1].x>320);assert.equal(stored.revision,4);
 stored.revision++;stored.objects[1].name='Термометр (другая правка)';let resume;hold=new Promise(done=>resume=done);
 const pending=poll();await Promise.resolve();await Promise.resolve();
 h.pointerdown(start);h.pointermove(move);await h.pointerup({...move,type:'pointerup'});
 resume();await pending;hold=null;
 assert.equal(writes,2);assert(!$('siteCommit').disabled);
 assert($('sitePlanStatus').textContent.includes('Экспортируйте черновик'));
 await poll();assert(!$('siteCommit').disabled);assert.equal(writes,2);
 await $('siteReload').onclick();assert($('siteCommit').disabled);
 $('siteAdd').onclick({target:{closest:()=>({dataset:{siteAdd:'wall'}})}});
 h.pointerdown(start);h.pointermove(move);await h.pointerup({...move,type:'pointerup'});
 assert.equal(writes,2);assert(!$('siteCommit').disabled);
 device.raw.source_key='zigbee:g/new';
 $('deviceInventoryWarning').hidden=false;
 $('deviceInventoryWarning').textContent='Не удалось обновить избранное';
 $('siteSearch').oninput();
 const click=()=>$('sitePalette').children.find(c=>c.tag==='button').onclick();
 await click();assert.equal(writes,2); // Existing draft must not be published.
 await $('siteReload').onclick();
 $('siteList').children[0].onclick();
 await click();assert.equal(writes,3);
 assert.equal(stored.objects.at(-1).device,'zigbee:g/new');
 assert.equal(stored.objects.at(-1).room,'r');
 await click();assert.equal(writes,3);
 assert.equal(stored.objects.filter(o=>o.device==='zigbee:g/new').length,1);
 device.raw.source_key='zigbee:g/another';
 $('siteSearch').oninput();
 await click();assert.equal(writes,4);
 const [a,b]=stored.objects.slice(-2);
 assert(Math.hypot(a.x-b.x,a.y-b.y)>=29);
 // Existing registry marker dragged onto the plan must move, not duplicate.
 const count=stored.objects.length,rev=stored.revision;
 const key=device.raw.source_key,old=stored.objects.find(o=>o.device===key);
 await h.drop({dataTransfer:{getData:()=>key},clientX:700,clientY:500,preventDefault(){}});
 assert.equal(writes,5);assert.equal(stored.objects.length,count);assert.equal(stored.revision,rev+1);
 const relocated=stored.objects.find(o=>o.device===key);assert.equal(relocated.id,old.id);assert(relocated.x!==old.x||relocated.y!==old.y);
 // Pointer-up can carry the final coordinate even if the browser coalesces moves.
 const upStart={...start,target:{closest:q=>q==='[data-object]'?{dataset:{object:relocated.id}}:null}};
 h.pointerdown(upStart);await h.pointerup({...upStart,type:'pointerup'});
 assert.equal(writes,5);
 h.pointerdown(upStart);await h.pointerup({...upStart,clientX:upStart.clientX+80,type:'pointerup'});
 assert.equal(writes,6);
 // A cancel restores position and does not write.
 const beforeCancel=clone(stored);h.pointerdown(upStart);h.pointermove({...upStart,clientY:120});
 h.lostpointercapture({...upStart,type:'lostpointercapture'});assert.deepEqual(stored,beforeCancel);
 console.log('MAP RELOCATION PASS: quick editor link, drop existing, no duplicate, final pointer position, cancellation');

 // Direct camera rotation uses the selected marker's separate handle, not translation.
 const camera={...marker,id:'camera1',kind:'camera',name:'Камера тест',device:'camera:cam_'+'1'.repeat(32),angle:350,fov:75,range:120};
 stored.objects.push(camera);stored.revision++;await poll();
 const selectCamera=()=>$('siteList').children.find(n=>n.textContent==='Камера тест · Камера').onclick();
 const handle=()=>$('siteWorld').children.find(n=>n.attrs['data-camera-rotate']==='1');
 const rotateTarget={closest:q=>q==='[data-object]'?{dataset:{object:camera.id}}:q==='[data-camera-rotate]'?{}:null};
 assert(!handle());selectCamera();assert(handle());
 const eventAt=()=>{const g=handle(),circle=g.children.find(n=>n.tag==='circle'),m=$('siteWorld').attrs.transform.match(/translate\(([^ ]+) ([^)]+)\) scale\(([^)]+)\)/),ox=+m[1],oy=+m[2],scale=+m[3],cx=camera.x*scale+ox,cy=camera.y*scale+oy;
  const start={pointerId:2,target:rotateTarget,button:0,clientX:circle.attrs.cx*scale+ox,clientY:circle.attrs.cy*scale+oy};
  return {start,cx,cy,turn:deg=>{const a=deg*Math.PI/180,x=start.clientX-cx,y=start.clientY-cy;return {...start,clientX:cx+x*Math.cos(a)-y*Math.sin(a),clientY:cy+x*Math.sin(a)+y*Math.cos(a),type:'pointerup'}}}
 };
 const cameraStored=()=>stored.objects.find(o=>o.id===camera.id);
 let r=eventAt(),prevWrites=writes,prevRev=stored.revision,prevCount=stored.objects.length;
 h.pointerdown(r.start);await h.pointerup({...r.start,type:'pointerup'});assert.equal(writes,prevWrites);
 h.pointerdown(r.start);await h.pointerup(r.turn(90));
 assert.equal(writes,prevWrites+1);assert.equal(stored.revision,prevRev+1);assert.equal(stored.objects.length,prevCount);
 assert.deepEqual(cameraStored(),{...camera,angle:80});
 // Reload from server: same marker ID, preserved sector and icon direction.
 await $('siteReload').onclick();selectCamera();assert(handle());
 const cameraGroup=$('siteWorld').children.find(n=>n.attrs['data-object']===camera.id&&!n.attrs['data-camera-rotate']);
 assert.equal(cameraGroup.children.find(n=>n.tag==='image').attrs.transform,'rotate(80 '+camera.x+' '+camera.y+')');
 r=eventAt();h.pointerdown(r.start);h.pointermove(r.turn(-90));h.pointercancel({...r.turn(-90),type:'pointercancel'});
 assert.equal(cameraStored().angle,80);assert.equal(writes,prevWrites+1);
 assert.equal($('siteWorld').children.find(n=>n.attrs['data-object']===camera.id&&!n.attrs['data-camera-rotate']).children.find(n=>n.tag==='image').attrs.transform,'rotate(80 '+camera.x+' '+camera.y+')');
 r=eventAt();h.pointerdown(r.start);await h.pointerup(r.turn(-90));assert.equal(cameraStored().angle,350);assert.equal(writes,prevWrites+2);
 // Existing unsaved edits must not be auto-published by rotating the camera.
 $('siteAdd').onclick({target:{closest:()=>({dataset:{siteAdd:'wall'}})}});selectCamera();r=eventAt();h.pointerdown(r.start);await h.pointerup(r.turn(45));
 assert.equal(writes,prevWrites+2);assert.equal(cameraStored().angle,350);assert(!$('siteCommit').disabled);
 await $('siteCommit').onclick();assert.equal(writes,prevWrites+3);assert.equal(cameraStored().angle,35);
 // A different server edit can merge a single clean camera gesture, preserving remote objects.
 selectCamera();r=eventAt();stored.revision++;stored.objects[0].name='Кухня (новая подпись)';
 h.pointerdown(r.start);await h.pointerup(r.turn(90));
 assert.equal(writes,prevWrites+4);assert.equal(cameraStored().angle,125);assert.equal(stored.objects[0].name,'Кухня (новая подпись)');
 assert($('sitePlanStatus').textContent.includes('объединено'));
 // Busy is not another-device conflict; no retry or write and a manual save preserves the draft.
 selectCamera();r=eventAt();busyOnce=true;let tries=saveAttempts;h.pointerdown(r.start);await h.pointerup(r.turn(45));
 assert.equal(saveAttempts,tries+1);assert.equal(writes,prevWrites+4);assert.equal(cameraStored().angle,125);
 assert(!$('siteCommit').disabled);assert($('sitePlanStatus').textContent.includes('Контроллер занят'));
 await $('siteCommit').onclick();assert.equal(writes,prevWrites+5);assert.equal(cameraStored().angle,170);
 // A concurrent edit to this exact marker refuses auto-save and keeps local draft.
 selectCamera();r=eventAt();stored.revision++;cameraStored().angle=40;
 h.pointerdown(r.start);await h.pointerup(r.turn(90));
 assert.equal(writes,prevWrites+5);assert.equal(cameraStored().angle,40);assert(!$('siteCommit').disabled);assert($('sitePlanStatus').textContent.includes('Экспортируйте черновик'));
 await $('siteReload').onclick();selectCamera();
 // A second revision race never loops, and retains the local draft.
 r=eventAt();stored.revision++;stored.objects[0].name='Кухня (третья подпись)';tries=saveAttempts;conflictOnAttempt=tries+2;
 h.pointerdown(r.start);await h.pointerup(r.turn(30));
 assert.equal(saveAttempts,tries+2);assert.equal(writes,prevWrites+5);assert.equal(cameraStored().angle,40);assert(!$('siteCommit').disabled);
 await $('siteReload').onclick();selectCamera();
 // A draft containing more than the one gesture must not auto-merge.
 $('siteAdd').onclick({target:{closest:()=>({dataset:{siteAdd:'wall'}})}});selectCamera();r=eventAt();stored.revision++;
 h.pointerdown(r.start);await h.pointerup(r.turn(60));tries=saveAttempts;await $('siteCommit').onclick();
 assert.equal(saveAttempts,tries+1);assert.equal(writes,prevWrites+5);assert(!$('siteCommit').disabled);
 await $('siteReload').onclick();selectCamera();
 // An existing registry marker drop also rebases without duplicating or reverting other edits.
 const beforeMove=clone(stored.objects.find(o=>o.device===key));const beforeMoveCount=stored.objects.length;
 stored.revision++;stored.objects[0].name='Кухня (четвёртая подпись)';
 await h.drop({dataTransfer:{getData:()=>key},clientX:120,clientY:300,preventDefault(){}});
 assert.equal(writes,prevWrites+6);assert.equal(stored.objects.length,beforeMoveCount);assert.equal(stored.objects[0].name,'Кухня (четвёртая подпись)');
 const afterMove=stored.objects.find(o=>o.device===key);assert.equal(afterMove.id,beforeMove.id);assert(afterMove.x!==beforeMove.x||afterMove.y!==beforeMove.y);
 assert.equal(afterMove.room,roomAt(stored.objects,afterMove.x,afterMove.y));
 assert(site.allowNavigation('overview'));assert(!site.mount('overview'));assert($('sitemap').hidden);
 assert(site.mount('sitemap'));await site.open();assert(!handle());
 assert(site.mount('siteEditor'));await site.open();selectCamera();r=eventAt();
 writable=false;await site.open();assert(!handle());h.pointerdown(r.start);await h.pointerup(r.turn(90));assert.equal(writes,prevWrites+6);assert.equal(cameraStored().angle,40);
 // The station palette targets the exact cloud source; no guessing from names and no duplicate placement.
 writable=true;const stationKey='yandex:station_test_1';inventory.push({type:'yandex',name:'Станция тест',raw:{source_key:stationKey,type:'devices.types.smart_speaker.yandex.station.test'},online:true,status:'В сети'});
 assert(site.allowNavigation('overview'));assert(!site.mount('overview'));assert.equal(site.focusDevice(stationKey),false);
 assert(site.mount('siteEditor'));await site.open();assert.equal(site.focusDevice('yandex:unknown'),false);assert(site.focusDevice(stationKey));
 const stationButton=$('sitePalette').children.find(x=>x.tag==='button');assert(stationButton.textContent.includes('Станция тест'));const priorStationWrites=writes;
 await stationButton.onclick();assert.equal(writes,priorStationWrites+1);assert.equal(stored.objects.filter(o=>o.device===stationKey&&o.kind==='device').length,1);
 assert(site.focusDevice(stationKey));await $('sitePalette').children.find(x=>x.tag==='button').onclick();assert.equal(writes,priorStationWrites+1);
 console.log('YANDEX STATION MAP PASS: exact source, explicit add, no duplicates, same server plan');
 console.log('CAMERA ROTATION PASS: direct handle, 360° wrap, reload, cancel, clean/draft save, conflict, viewer/writable controls and no duplicate');
 console.log('PLAN CONFLICT PASS: independent merge, busy message/manual retry, same marker conflict, bounded second race, preserve multi-edit draft');

 console.log('WEB ADD PASS: partial inventory, drafts, room, autosave, duplicate and overlap');
 console.log('WEB SYNC PASS: revision polling, drag autosave, cancellation, conflict, draft protection');
 writable=false;await site.open();assert($('siteEdit').hidden&&$('siteEdit').disabled);const beforeDenied=writes;
 h.pointerdown(upStart);h.pointermove({...upStart,clientY:120});await h.pointerup({...upStart,type:'pointerup'});assert.equal(writes,beforeDenied);
 assert(!site.mount('energy'));assert($('sitemap').hidden);assert.equal($('sitemap').parentNode,$('sitePage'));
 deps.activeUser.role='viewer';assert(!site.mount('overview'));assert($('sitemap').hidden);assert(!site.mount('sitemap'));assert($('sitemap').hidden);
 console.log('OVERVIEW PLAN PASS: hidden and no plan API/polling on Overview, separate viewer/editor and ACL retained');
 console.log('MAP EDITOR PASS: saved viewer, live readings, settings edit, undo/redo, revision save and return to viewer');
}
editorSmoke().catch(e=>{console.error(e);process.exitCode=1});

const nav=s.slice(s.indexOf('<nav id="nav"'),s.indexOf('</nav>',s.indexOf('<nav id="nav"')));
const navPages=[...nav.matchAll(/data-page="([^"]+)"/g)].map(m=>m[1]);
assert.deepEqual(navPages,["overview","sitemap","devices","cameras","climate","alerts","systemSettings"]);
assert.equal(new Set(navPages).size,7);
assert(nav.includes('id="sidebarToggle"')&&nav.includes('aria-expanded="true"'));
const tabs=s.slice(s.indexOf('<div id="sectionTabs"'),s.indexOf('<div id="overview" class="page"'));
const tabPages=[...tabs.matchAll(/data-tab-page="([^"]+)"/g)].map(m=>m[1]);
assert.deepEqual(tabPages,["sitemap","devices","discovery","zigbee","climate","energy","alerts","events","systemSettings","integrations","yandex","cloud","userAccounts","diagnostics","systemUpdates"]);
assert.equal(new Set([...navPages,...tabPages,'siteEditor']).size,18);
assert(s.includes("$('siteEdit').onclick=")&&s.includes("page('siteEditor')"));
const mobile=s.slice(s.indexOf('<div id="mobileNav"'),s.indexOf('<p id="mobileConnection"'));
assert.deepEqual([...mobile.matchAll(/data-mobile-page="([^"]+)"/g)].map(m=>m[1]),['overview','devices','cameras','energy','systemSettings']);
const accountPage=s.slice(s.indexOf('<div id="userAccounts"'),s.indexOf('<div id="systemSettings"'));
assert(accountPage.includes('id="userManagement"')&&accountPage.includes('id="userList"'));
assert.equal((s.match(/id="userManagement"/g)||[]).length,1);
assert(s.includes("if(id==='userAccounts'){await loadUsers();return;}"));
const roleCheck=new Function('isAdmin',s.slice(s.indexOf('const sharedPages='),s.indexOf('function applyAccess()'))+';return allowedPage');
assert(!roleCheck(()=>false)('userAccounts')&&!roleCheck(()=>false)('siteEditor'));
assert(roleCheck(()=>true)('userAccounts')&&roleCheck(()=>false)('cameras'));
console.log('WEB NAV PASS: 7 destinations, 18 routes, contextual tabs, five mobile tabs, account and plan permissions');
