
/* Site plan editor: server revisions; explicit import/save and authorized manual controls. */
/* Read-only map labels: use decoded ambient measurements, never raw DP or case temperature. */
function siteMapReading(d,elapsed=0){
 if(!d)return '';
 const {transport,kind=''}=d,metrics=Array.isArray(d.metrics)?d.metrics.filter(Boolean):[];
 // Match Android TileTemperature and MapCanvas on the shared device snapshot.
 const temp=metrics.find(m=>{
  if(!['°C','℃','C'].includes(m.unit)||m.label==='Температура корпуса'||['smart_meter','metering_breaker','three_phase_meter'].includes(kind))return false;
  if(transport==='zigbee')return String(m.dp)==='103'||['103','temperature'].includes(String(m.id));
  if(transport==='yandex')return m.id==='temperature';
  if(transport==='esphome'&&(m.kind||m.class))return m.kind==='sensor'&&m.class==='temperature';
  return true
 });
 const hum=metrics.find(m=>m.unit==='%'&&(m.id==='humidity'||String(m.dp)==='101'||m.class==='humidity'||m.label==='Влажность'));
 const valid=m=>d.fresh===true&&elapsed<=45000&&Number.isFinite(m?.value)&&
  (transport!=='yandex'||(Number.isFinite(m.age_seconds)&&m.age_seconds>=0&&m.age_seconds<=1800));
 const fmt=(v,digits)=>new Intl.NumberFormat('ru-RU',{useGrouping:false,maximumFractionDigits:digits,roundingMode:'halfEven'}).format(v);
 const parts=[];
 if(temp||String(kind).includes('climate'))parts.push((valid(temp)?fmt(temp.value,2):'—')+' °C');
 if(hum)parts.push((valid(hum)&&hum.value>=0&&hum.value<=100?fmt(hum.value,3):'—')+' %');
 return parts.join(' · ')
}
function siteRoomAt(objects,x,y){
 return objects.filter(r=>{if(r.kind!=='room')return false;const a=-(r.angle||0)*Math.PI/180,dx=x-r.x,dy=y-r.y,u=dx*Math.cos(a)-dy*Math.sin(a),v=dx*Math.sin(a)+dy*Math.cos(a);return u>=-1e-8&&v>=-1e-8&&u<=r.w+1e-8&&v<=r.h+1e-8}).at(-1)?.id||'';
}
function siteFitBounds(objects){
 if(!objects.length)return {scale:1,ox:0,oy:0};
 let left=Infinity,top=Infinity,right=-Infinity,bottom=-Infinity;
 for(const o of objects){
  const rect=['building','room','wall','door','window','furniture','image'].includes(o.kind),r=o.kind==='camera'?Math.max(o.range,12):12;
  const rad=(o.angle||0)*Math.PI/180,pts=rect?[[0,0],[o.w,0],[0,o.h],[o.w,o.h]].map(([x,y])=>[o.x+x*Math.cos(rad)-y*Math.sin(rad),o.y+x*Math.sin(rad)+y*Math.cos(rad)]):[[o.x-r,o.y-r],[o.x+r,o.y+r]];const a=Math.min(...pts.map(p=>p[0])),b=Math.min(...pts.map(p=>p[1])),c=Math.max(...pts.map(p=>p[0])),d=Math.max(...pts.map(p=>p[1]));
  const label=o.x+(rect?8:16)+Math.min(100,String(o.name||'').length)*8;
  left=Math.min(left,a);top=Math.min(top,b);right=Math.max(right,c,label,o.kind==='device'?o.x+210:o.x);bottom=Math.max(bottom,d,o.y+24);
 }
 const scale=Math.max(.05,Math.min(3,720/Math.max(1,right-left),520/Math.max(1,bottom-top)));
 return {scale,ox:400-(left+right)*scale/2,oy:300-(top+bottom)*scale/2};
}
const site=(()=>{
 const key='tuyaserver.site.v1',names={building:'Строение',room:'Помещение',wall:'Стена',door:'Дверь',window:'Окно',furniture:'Мебель',image:'Фон плана',device:'Устройство',camera:'Камера'};
 let objects=[],selected=null,edit=false,scale=1,ox=0,oy=0,drag=null,inventoryValid=false,plans=[],planId=null,revision=0,planName='Новый план',dirty=false,writable=false,busy=false,loaded=false,seq=0,account=null;const layers=new Set(Object.keys(names));let mapCameras=new Map(),cameraStatusAt=0,mapReadings=new Map(),mapReadBusy=false,mapReadGeneration=0,mapReadAt=0;
 const bound=(v,lo,hi,fallback)=>Number.isFinite(Number(v))?Math.min(hi,Math.max(lo,Number(v))):fallback;
 const currentCamera=k=>{const d=mapCameras.get(k);return d&&Date.now()-cameraStatusAt>60000?{...d,online:false,status:d.raw.enabled?'Данные устарели — обновите карту':'Отключена'}:d};
 const lookup=()=>new Map([...combinedInventory().filter(d=>inventorySources.has(d.type)).map(d=>[orderKey(d),d]),...espMapEntries(),...Array.from(mapCameras.keys(),k=>[k,currentCamera(k)])]);

 function normalize(raw){
  if(!Array.isArray(raw)||raw.length>300)throw Error('Ожидается массив до 300 объектов');
  const ids=new Set(),result=raw.map(o=>{
   if(!o||typeof o.id!=='string'||!/^[A-Za-z0-9_-]{1,80}$/.test(o.id)||ids.has(o.id)||!Object.hasOwn(names,o.kind))throw Error('Некорректный объект или повтор идентификатора');
   ids.add(o.id);
   const text=(v,f)=>Array.from(String(v||f).replace(/[\x00-\x1f\x7f-\x9f]/g,'').trim()).slice(0,100).join('')||f;
   const linked=['device','camera'].includes(o.kind);
   if(o.kind==='image'&&(typeof o.image!=='string'||o.image.length>150000||!/^UklGR[A-Za-z0-9+/]*={0,2}$/.test(o.image)))throw Error('Некорректный фон WebP');
   return {id:o.id,kind:o.kind,name:text(o.name,names[o.kind]),x:bound(o.x,-4000,4000,100),y:bound(o.y,-4000,4000,100),w:bound(o.w,20,1000,120),h:bound(o.h,20,1000,80),angle:bound(o.angle,0,359,0),fov:bound(o.fov,10,180,90),range:bound(o.range,20,600,100),device:linked&&typeof o.device==='string'?o.device.slice(0,400):'',room:linked&&typeof o.room==='string'?o.room:'',...(o.kind==='image'?{image:o.image}:{})}
  });
  if(result.filter(o=>o.kind==='image').length>1)throw Error('Допускается один фон на план');
  const rooms=new Set(result.filter(o=>o.kind==='room').map(o=>o.id));for(const o of result)if(!rooms.has(o.room))o.room='';return result
 }
 const get=()=>objects.find(o=>o.id===selected);
 const shape=o=>['building','room','wall','door','window','furniture','image'].includes(o.kind);
 let editorMode=false,undo=[],redo=[],baseline=null;
 const snapshot=()=>JSON.stringify({name:planName,objects});
 function checkpoint(){const next=snapshot();if(baseline!==null&&next!==baseline){undo.push(baseline);if(undo.length>50)undo.shift();redo=[]}baseline=next}
 function restore(stack,other){if(!editorMode||busy||!stack.length)return;other.push(snapshot());const d=JSON.parse(stack.pop());objects=d.objects;planName=d.name;baseline=snapshot();dirty=true;selected=null;draw();panel();status()}
 function mode(v){editorMode=v;$('sitemap').classList.toggle('site-editor',v);$('siteTitle').textContent=v?'Графический редактор плана':'План дома';$('siteSubtitle').textContent=v?'Перемещение объектов; выберите камеру и потяните ручку ↻ для поворота направления':'Текущие показания и управление устройствами';for(const e of $('sitemap').querySelectorAll('[data-site-editor]'))e.hidden=!v;if(!v){for(const k of Object.keys(names))layers.add(k);for(const c of $('obsMapLayers').querySelectorAll('input'))c.checked=true;selected=null}setEdit(v);selectPlan();draw();panel()}
 function mount(id){
  const visible=isAdmin()&&(id==='sitemap'||id==='siteEditor'),host=$('sitePage'),map=$('sitemap');
  if(map.parentNode!==host)host.append(map);map.hidden=!visible;
  if(visible){resetAccount();mode(id==='siteEditor')}
  return visible
 }
 function allowNavigation(id){if(!editorMode||$('sitemap').hidden||id==='siteEditor')return true;if(busy)return false;if(!discard())return false;if(dirty){dirty=false;loaded=false;objects=[];selected=null;baseline=null;undo=[];redo=[]}mode(false);return true}
 function fit(){const f=siteFitBounds(objects.filter(o=>edit||layers.has(o.kind)));scale=f.scale;ox=f.ox;oy=f.oy;draw()}
 function snap(v){return $('siteSnap').checked?Math.round(v/20)*20:Math.round(v)}
 function add(k,x,y,source='',name='',fromPalette=false){if(!editorMode||busy||!writable||!edit||!Object.hasOwn(names,k))return;
  const existing=source&&objects.find(o=>o.device===source);
  if(existing){
   selected=existing.id;
   if(fromPalette){fit();panel();status('Устройство уже на плане. Выбрана его метка.');return}
   // A drop from the registry moves an existing marker rather than duplicating it.
   const nx=bound(snap(x),-4000,4000,existing.x),ny=bound(snap(y),-4000,4000,existing.y);
   if(nx===existing.x&&ny===existing.y){draw();panel();return}
   const auto=planId&&!dirty,before=auto?structuredClone(existing):null;existing.x=nx;existing.y=ny;existing.room=siteRoomAt(objects,nx,ny);
   save();draw();panel();if(auto)return commitPlan({before,type:'move'});return
  }
  if(objects.length>=300){status('На плане уже 300 объектов');return}
  const auto=source&&planId&&!dirty;
  if(source)name=Array.from(name.trim()).slice(0,100).join('');
  if(fromPalette){
   const room=get()?.kind==='room'?get():null;
   if(room){const a=(room.angle||0)*Math.PI/180;x=room.x+(room.w*Math.cos(a)-room.h*Math.sin(a))/2;y=room.y+(room.w*Math.sin(a)+room.h*Math.cos(a))/2}
   const markers=objects.filter(o=>!shape(o));
   for(let n=0;n<410;n++){
    const a=n*2.4,r=30*Math.sqrt(n),u=snap(x+r*Math.cos(a)),v=snap(y+r*Math.sin(a));
    if(Math.abs(u)>4000||Math.abs(v)>4000||room&&siteRoomAt(objects,u,v)!==room.id||markers.some(o=>Math.hypot(o.x-u,o.y-v)<29))continue;
    x=u;y=v;break
   }
  }
  const geometry=['wall','door','window'].includes(k);const o={id:Date.now().toString(36)+'-'+Math.random().toString(36).slice(2),kind:k,name:name||names[k],x:bound(snap(x),-4000,4000,0),y:bound(snap(y),-4000,4000,0),w:geometry?100:120,h:geometry?20:80,angle:0,fov:90,range:100,device:source,room:''};if(source)o.room=siteRoomAt(objects,o.x,o.y);objects.push(o);selected=o.id;save();draw();panel();if(auto)return commitPlan()}
 function palette(onlySource=null){const box=$('sitePalette');box.replaceChildren();if(!editorMode)return;
  if(!$('deviceInventoryWarning').hidden)box.append(el('small',$('deviceInventoryWarning').textContent));
  let matches=0;const q=$('siteSearch').value.trim().toLowerCase();for(const [k,d] of lookup()){if(onlySource&&k!==onlySource)continue;if(q&&!((d.name+' '+(d.location||'')).toLowerCase().includes(q)))continue;const b=el('button',d.name+(objects.some(o=>o.device===k)?' · на плане':''));b.type='button';b.disabled=!edit||busy;b.draggable=!b.disabled;b.onclick=()=>add(d.type==='camera'?'camera':'device',(400-ox)/scale,(300-oy)/scale,k,d.name,true);b.ondragstart=e=>{e.dataTransfer.setData('application/x-tuyaserver-device',k);e.dataTransfer.effectAllowed='copy'};box.append(b);matches++}if(!matches)box.append(el('small',q?'Ничего не найдено':'Нет доступных устройств. Обновите список.'))}
 $('siteSearch').oninput=()=>palette();
 function focusDevice(source){if(!editorMode||!edit||!writable||busy||!loaded||$('sitemap').hidden)return false;const d=lookup().get(source);if(!d)return false;$('siteSearch').value=d.name;palette(source);const existing=objects.find(o=>o.device===source);if(existing){selected=existing.id;fit();panel()}return true}
 $('siteUndo').onclick=()=>restore(undo,redo);$('siteRedo').onclick=()=>restore(redo,undo);
 $('siteDuplicate').onclick=()=>{const o=get();if(!edit||busy||!o||o.kind==='image'||objects.length>=300)return;const n={...o,id:Date.now().toString(36)+'-'+Math.random().toString(36).slice(2),x:bound(o.x+20,-4000,4000,0),y:bound(o.y+20,-4000,4000,0)};objects.push(n);selected=n.id;save();draw();panel()};
 function status(message=''){
  $('siteSave').textContent=planName+' · '+(dirty?'Есть несохранённые изменения':planId?'Сохранено на сервере · ревизия '+revision:'Новый план');
  $('sitePlanStatus').textContent=message||(busy?'Обмен с сервером…':!loaded?'Загрузите планы с сервера':!writable?'Режим просмотра':dirty?'Черновик не отправлен на сервер':!plans.length?'Нет сохранённых планов. Создайте план в настройках.':editorMode?'Планы: '+plans.length+' из 12':'Готовый план · '+planName);
  $('siteCommit').disabled=busy||!writable||!dirty||!loaded;$('sitePlan').disabled=busy||!loaded;$('siteNew').disabled=busy||!writable||plans.length>=12;$('siteRename').disabled=busy||!writable;$('siteDelete').disabled=busy||!writable||!planId;$('siteReload').disabled=busy;$('siteEdit').disabled=busy||!writable;$('siteImport').disabled=busy||!writable;$('siteLegacy').disabled=busy||!writable;$('siteAdd').hidden=!edit||busy||!writable;$('siteUndo').disabled=!edit||busy||!undo.length;$('siteRedo').disabled=!edit||busy||!redo.length;$('siteDuplicate').disabled=!edit||busy||!get()||get()?.kind==='image';$('siteEdit').hidden=editorMode||!loaded||!writable||!isAdmin();
 }
 function save(){checkpoint();dirty=true;status()}
 function discard(){return !dirty||confirm('Отказаться от несохранённых изменений плана? Перед этим можно экспортировать JSON.')}
 function selectPlan(){const sel=$('sitePlan');sel.replaceChildren();if(editorMode||!plans.length)energyOption(sel,'','Новый план');for(const p of plans)energyOption(sel,String(p.id),p.name);sel.value=planId?String(planId):''}
 function resetView(){selected=null;drag=null;undo=[];redo=[];baseline=snapshot();setEdit(editorMode);fit();panel()}
 function setEdit(v){edit=!!v&&editorMode&&writable&&!busy;for(const c of $('obsMapLayers').querySelectorAll('input'))c.disabled=edit;$('siteEdit').setAttribute('aria-pressed',String(edit));$('siteEdit').textContent='Переместить устройства / редактировать план';svg.classList.toggle('editing',edit);if(!edit&&get()&&!layers.has(get().kind))selected=null;status();panel()}
 async function choose(id,force=false){
  if(busy||!loaded)return;if(!force&&!discard()){selectPlan();return}
  const n=++seq,who=activeUser;busy=true;setEdit(false);status();let message='';
  try{
   const d=id?await api('site-plans/'+id):{id:null,revision:0,name:'Новый план',objects:[]};
   if(n!==seq||who!==activeUser)return;
   const v=normalize(d.objects);planId=d.id;revision=d.revision;planName=d.name;objects=v;dirty=false;selectPlan();resetView()
  }catch(e){if(n===seq&&who===activeUser){selectPlan();message=e.message}}
  finally{if(n===seq&&who===activeUser){busy=false;setEdit(editorMode);status(message);panel()}}
 }
 async function pull(force=false){
  if(busy||force&&!discard())return;
  const n=++seq,who=activeUser;busy=true;setEdit(false);status();let message='';
  try{
   const d=await api('site-plans');if(n!==seq||who!==activeUser)return;
   const id=d.plans.some(p=>p.id===planId)?planId:d.plans[0]?.id||null;
   const p=id?await api('site-plans/'+id):{id:null,revision:0,name:'Новый план',objects:[]};
   if(n!==seq||who!==activeUser)return;
   const v=normalize(p.objects);plans=d.plans;writable=d.writable===true;loaded=true;planId=p.id;revision=p.revision;planName=p.name;objects=v;dirty=false;selectPlan();resetView()
  }catch(e){if(n===seq&&who===activeUser){writable=false;message='Не удалось загрузить планы: '+e.message}}
  finally{if(n===seq&&who===activeUser){busy=false;setEdit(editorMode);status(message);panel()}}
 }
 $('sitePlan').onchange=()=>choose(Number($('sitePlan').value)||null);
 $('siteReload').onclick=()=>pull(true);
 $('siteNew').onclick=async()=>{if(busy||!writable||!discard())return;const name=prompt('Название этажа или территории','Новый план')?.trim().slice(0,100);if(!name)return;planId=null;revision=0;objects=[];planName=name;dirty=true;selectPlan();resetView();status()};
 $('siteRename').onclick=()=>{if(busy||!writable)return;const name=prompt('Название плана',planName)?.trim().slice(0,100);if(name&&name!==planName){planName=name;save();status('Название: '+planName)}};
 $('siteCommit').onclick=commitPlan;
 async function commitPlan(change=null){
  if(busy||!dirty||!writable||!loaded)return;
  const n=++seq,who=activeUser,body={id:planId,revision,name:planName,objects:structuredClone(objects)};
  const current=()=>n===seq&&who===activeUser&&who===account&&isAdmin()&&planId===body.id;
  const busyConflict=e=>e.httpStatus===409&&e.message.startsWith('Контроллер занят');
  busy=true;setEdit(false);status();let message='',rebased=false;
  try{
   let d;
   try{d=await api('site-plans/save',body)}
   catch(e){
    if(!current())return;
    // Only a single clean marker gesture can be retried on a newer revision.
    // A busy controller is not a conflicting revision; keep the draft for retry.
    if(e.httpStatus!==409||busyConflict(e)||!body.id||!change?.before||!['move','rotate'].includes(change.type))throw e;
    const fresh=await api('site-plans/'+body.id);if(!current())return;
    if(fresh.id!==body.id||!Number.isSafeInteger(fresh.revision)||fresh.revision<=body.revision)throw e;
    const merged=normalize(fresh.objects),before=change.before;
    const marker=merged.find(o=>o.id===before.id),after=body.objects.find(o=>o.id===before.id);
    if(!marker||!after||!['device','camera'].includes(marker.kind)||JSON.stringify(marker)!==JSON.stringify(before))throw e;
    // Preserve every latest server object and field except the selected gesture.
    if(change.type==='rotate'){if(marker.kind!=='camera')throw e;marker.angle=after.angle}
    else{marker.x=after.x;marker.y=after.y;if(marker.device)marker.room=siteRoomAt(merged,marker.x,marker.y)}
    // Exactly one retry; the server still performs CAS on fresh.revision.
    d=await api('site-plans/save',{id:body.id,revision:fresh.revision,name:fresh.name,objects:merged});
    if(!current())return;
    objects=merged;planName=fresh.name;undo=[];redo=[];baseline=snapshot();rebased=true;
   }
   if(!current())return;planId=d.id;revision=d.revision;dirty=false;
   const list=await api('site-plans');if(n!==seq||who!==activeUser)return;
   plans=list.plans;writable=list.writable===true;selectPlan();
   message=rebased?'Изменение объединено с актуальным планом и сохранено: '+planName:'Сохранено: '+planName
  }catch(e){
   if(n===seq&&who===activeUser)message=!dirty?'План сохранён, список пока не обновлён':busyConflict(e)?'Контроллер занят. Изменение осталось в черновике; повторите «Сохранить на сервере».':e.httpStatus===409?'Не удалось объединить изменения плана. Экспортируйте черновик и загрузите новую версию с сервера.':e.message+' · черновик можно экспортировать; не повторяйте без проверки'
  }finally{if(n===seq&&who===activeUser){busy=false;setEdit(editorMode);status(message);draw();panel()}}
 };
 $('siteDelete').onclick=async()=>{
  if(busy||!writable||!planId||dirty||!confirm('Удалить план «'+planName+'» с сервера? Устройства останутся в реестре.')){if(dirty)status('Сначала сохраните или отмените черновик');return}
  const n=++seq,who=activeUser;busy=true;setEdit(false);let ok=false,message='';status();
  try{await api('site-plans/remove',{id:planId,revision});if(n!==seq||who!==activeUser)return;ok=true;plans=plans.filter(p=>p.id!==planId);planId=null;revision=0;objects=[];planName='Новый план';dirty=false;selectPlan();resetView()}
  catch(e){if(n===seq&&who===activeUser)message=e.message}
  finally{if(n===seq&&who===activeUser){busy=false;status(message);if(ok)await pull(false)}}
 };
 function importObjects(raw,name){
  if(busy||!writable||!loaded||plans.length>=12||!discard())return;
  const v=normalize(raw);if(!confirm('Импортировать '+v.length+' объектов в новый черновик? На сервере ничего не заменится до сохранения.'))return;
  planId=null;revision=0;planName=String(name||'Импортированный план').trim().slice(0,100)||'Импортированный план';objects=v;dirty=true;selectPlan();resetView();status()
 }
 $('siteImport').onclick=()=>$('siteImportFile').click();
 $('siteImportFile').onchange=async()=>{const f=$('siteImportFile').files[0],who=activeUser;$('siteImportFile').value='';if(!f)return;try{if(f.size>256*1024)throw Error('JSON не более 256 КБ');const d=JSON.parse(await f.text());if(who!==activeUser)return;if(!Array.isArray(d)&&d.schema!==1&&d.schema!==2)throw Error('Неизвестный формат плана');importObjects(Array.isArray(d)?d:d.objects,d.name)}catch(e){status(e.message)}};
 $('siteLegacy').onclick=()=>{try{const raw=JSON.parse(localStorage.getItem(key)||'[]');if(!Array.isArray(raw)||!raw.length){status('Старой карты в этом браузере нет');return}importObjects(raw,'Импорт прежней карты')}catch(e){status(e.message)}};
 window.addEventListener('beforeunload',e=>{if(dirty&&activeUser){e.preventDefault();e.returnValue=''}});
 const svg=$('siteSvg'),world=$('siteWorld'),node=energySVG;
 const measure=document.createElement?.('canvas')?.getContext?.('2d');
 if(measure)measure.font='bold 44px sans-serif';
 async function refreshMapReadings(){
  if(mapReadBusy||!isAdmin()||$('panel').hidden||$('sitemap').hidden||document.hidden)return;
  const who=activeUser,generation=mapReadGeneration;mapReadBusy=true;
  try{const data=await api('site-plans/readings');if(who!==activeUser||generation!==mapReadGeneration)return;
   if(!Array.isArray(data.devices))throw Error('Некорректные показания');
   mapReadings=new Map(data.devices.filter(d=>typeof d?.id==='string').map(d=>[d.id,d]));mapReadAt=performance.now();
  }catch(e){if(who===activeUser&&generation===mapReadGeneration){
   if([401,403].includes(e.httpStatus))mapReadings.clear();
   else mapReadAt=-Infinity;
  }}
  finally{mapReadBusy=false;if(who===activeUser&&generation===mapReadGeneration&&!$('sitemap').hidden&&!drag){draw();if(!edit&&!busy)panel()}}
 }
 function draw(){
  world.replaceChildren();world.setAttribute('transform','translate('+ox+' '+oy+') scale('+scale+')');
  world.append(node('rect',{x:-4000,y:-4000,width:8000,height:8000,fill:editorMode?'url(#siteGrid)':'transparent'}));
  const list=lookup(), roomTemps=new Map(), centered=new Set();
  if(!editorMode&&layers.has('room')&&layers.has('device'))for(const o of objects.filter(o=>o.kind==='device')){
   const roomId=o.room||siteRoomAt(objects,o.x,o.y);
   const value=siteMapReading(mapReadings.get(o.device),performance.now()-mapReadAt);
   const temp=value.split(' · ')[0];
   if(roomId&&temp.endsWith(' °C')){if(!roomTemps.has(roomId))roomTemps.set(roomId,[]);roomTemps.get(roomId).push(temp);centered.add(o.id);}
  }
  for(const o of objects.filter(o=>o.kind==='image'))world.append(node('image',{x:o.x,y:o.y,width:o.w,height:o.h,href:'data:image/webp;base64,'+o.image,transform:'rotate('+o.angle+' '+o.x+' '+o.y+')',preserveAspectRatio:'xMidYMid meet','pointer-events':'none'}));
  for(const kind of ['building','room','wall','window','door','furniture','camera','device'])for(const o of objects.filter(o=>o.kind===kind&&(edit||layers.has(kind)))){
   if(centered.has(o.id))continue;
   const g=node('g',{'data-object':o.id});const active=o.id===selected,stroke=active?'#e4bd78':'#8b7453';
   if(shape(o)){
     const colors={building:'#28241d',room:'#302c26',wall:'#a99b88',door:'#b88d57',window:'#6aabc3',furniture:'#64564b'};
     g.setAttribute('transform','rotate('+o.angle+' '+o.x+' '+o.y+')');
     g.append(node('rect',{x:o.x,y:o.y,width:o.w,height:o.h,rx:kind==='room'||kind==='building'?4:1,fill:colors[kind],stroke,'stroke-width':active?3:1.5}));
     if(kind==='door')g.append(node('path',{d:'M'+o.x+' '+o.y+' v'+o.w+' A'+o.w+' '+o.w+' 0 0 0 '+(o.x+o.w)+' '+o.y,fill:'none',stroke:'#e4bd78','stroke-width':1.5,'pointer-events':'none'}));
     if(edit&&active)g.append(node('rect',{'data-resize':'1',x:o.x+o.w-6/scale,y:o.y+o.h-6/scale,width:12/scale,height:12/scale,fill:'#e4bd78'}));
    }
   else{
    if(kind==='camera'){const a=(o.angle-o.fov/2)*Math.PI/180,b=(o.angle+o.fov/2)*Math.PI/180,r=o.range;g.append(node('path',{d:'M'+o.x+' '+o.y+' L'+(o.x+r*Math.cos(a))+' '+(o.y+r*Math.sin(a))+' A'+r+' '+r+' 0 0 1 '+(o.x+r*Math.cos(b))+' '+(o.y+r*Math.sin(b))+' Z',fill:'#8ee3b5','fill-opacity':.20,stroke:'#8ee3b5','pointer-events':'none'}))}
    const d=o.device.startsWith('camera:')?currentCamera(o.device):inventoryValid?list.get(o.device):null;
    const state=mapReadings.get(o.device);
    const online=kind==='camera'?d?.online:state?.online&&state.fresh&&performance.now()-mapReadAt<=45000;
    g.append(node('circle',{cx:o.x,cy:o.y,r:12,fill:online?'#166534':'#494348',stroke:active?stroke:'#e4bd78','stroke-width':active?3:1.5}));
    g.append(node('image',{x:o.x-11,y:o.y-11,width:22,height:22,href:artworkURL(kind==='camera'?{kind:'camera'}:d||{}),...(kind==='camera'?{transform:'rotate('+o.angle+' '+o.x+' '+o.y+')'}:{}),'pointer-events':'none'}));
   }
   if(edit||!['wall','door','window','furniture'].includes(kind))g.append(node('text',{x:o.x+(shape(o)?8:16),y:o.y+(shape(o)?20:4),fill:'#edf4ff','font-size':13,'pointer-events':edit&&!shape(o)?'visiblePainted':'none'},o.name));
   if(kind==='device'&&o.device){
    const reading=siteMapReading(mapReadings.get(o.device),performance.now()-mapReadAt);
    if(reading)g.append(node('text',{x:o.x+16,y:o.y+20,fill:'#edf4ff',stroke:'#28241d','stroke-width':3,'paint-order':'stroke','stroke-linejoin':'round','font-size':14,'font-weight':700,'pointer-events':edit?'visiblePainted':'none'},reading));
   }
   world.append(g);
  }
  for(const r of objects.filter(o=>o.kind==='room'&&roomTemps.has(o.id))){
   const a=r.angle*Math.PI/180,x=r.x+(r.w*Math.cos(a)-r.h*Math.sin(a))/2,y=r.y+(r.w*Math.sin(a)+r.h*Math.cos(a))/2;
   const rows=roomTemps.get(r.id);
   const widest=Math.max(1,...rows.map(t=>measure?.measureText(t).width||t.length*26));
   const size=Math.min(44,44*r.w*.85/widest,r.h/(rows.length*1.5));
   rows.forEach((v,i)=>world.append(node('text',{x,y:y+(i-(rows.length-1)/2)*size*1.2,fill:'#edf4ff',opacity:.45,'font-size':size,'font-family':'sans-serif','font-weight':700,'text-anchor':'middle','dominant-baseline':'central','pointer-events':'none'},v)));
  }
  // The selected camera's handle sits above all markers, independent of plan zoom.
  const camera=get();
  if(edit&&writable&&!busy&&camera?.kind==='camera'){
   const a=camera.angle*Math.PI/180,distance=12+27/scale,x=camera.x+distance*Math.cos(a),y=camera.y+distance*Math.sin(a);
   const g=node('g',{'data-object':camera.id,'data-camera-rotate':'1',cursor:'grab'});
   g.append(node('line',{x1:camera.x,y1:camera.y,x2:x,y2:y,stroke:'#e4bd78','stroke-width':2/scale,'stroke-dasharray':4/scale+' '+3/scale,'pointer-events':'none'}));
   g.append(node('circle',{cx:x,cy:y,r:11/scale,fill:'#25231f',stroke:'#e4bd78','stroke-width':2/scale}));
   g.append(node('text',{x,y,fill:'#e4bd78','font-size':15/scale,'font-weight':700,'text-anchor':'middle','dominant-baseline':'central','pointer-events':'none'},'↻'));
   g.append(node('title',{},'Повернуть направление камеры на плане'));
   world.append(g);
  }
  $('siteZoom').textContent=Math.round(scale*100)+'%';
 }
 function panel(){
  const o=get(),list=lookup(),box=$('siteFields');$('siteInspector').hidden=!editorMode&&!o?.device;$('siteDuplicate').disabled=!edit||busy||!o||o.kind==='image';palette();$('siteList').replaceChildren();box.replaceChildren();$('siteStatus').textContent='';
  for(const x of objects.filter(x=>edit||layers.has(x.kind))){const b=el('button',x.name+' · '+names[x.kind]);b.setAttribute('aria-pressed',String(x.id===selected));b.onclick=()=>{selected=x.id;draw();panel()};$('siteList').append(b)}
  if(!objects.length)$('siteList').append(el('p','Нет объектов. Включите редактирование.'));
  if(!o)return;
  if(o.room){const room=objects.find(r=>r.id===o.room&&r.kind==='room');if(room)box.append(el('small','Помещение: '+room.name,'subtle'))}
  if(o.device){const d=o.device.startsWith('camera:')?currentCamera(o.device):inventoryValid?list.get(o.device):null;$('siteStatus').textContent=d?d.name+' · '+d.status:'Устройство не найдено или данные не обновлены';if(d){box.append(artworkImage(d));const b=el('button',d.type==='camera'?'Открыть видео':'Подробнее об устройстве');b.onclick=()=>d.type==='camera'?run(()=>openMapCamera(d.raw.id)):openInventoryDetail(d);box.append(b);if(!editorMode&&!edit&&!busy&&o.kind==='device'&&canOperate()&&d.raw.profile?.fresh&&(d.type==='zigbee'&&d.raw.relay_control?.permitted||d.type==='wifi'&&d.raw.pilot?.permitted)){const control=el('button','Управление реле…');control.onclick=()=>run(()=>mapSwitch(o.device));box.append(control)}}}
  if(!edit||busy||!writable)return;
  function field(label,k,type,lo,hi){const l=el('label',label),i=el('input');i.type=type;i.value=o[k];if(type==='number'){i.min=lo;i.max=hi;i.step='1'}else i.maxLength=100;i.onchange=()=>{o[k]=type==='number'?bound(i.value,lo,hi,o[k]):i.value.trim().slice(0,100)||names[o.kind];save();draw();panel()};l.append(i);box.append(l)}
  field('Название','name','text');field('X','x','number',-4000,4000);field('Y','y','number',-4000,4000);
  if(shape(o)){field('Ширина','w','number',20,1000);field('Высота','h','number',20,1000);field('Поворот, °','angle','number',0,359)}
  else{const l=el('label','Привязка к устройству'),s=el('select');energyOption(s,'','Без привязки');for(const [k,d] of list)if((d.type==='camera')===(o.kind==='camera'))energyOption(s,k,d.name+(d.location?' · '+d.location:''));if(o.device&&!list.has(o.device))energyOption(s,o.device,'Сохранённая привязка (нет в реестре)');s.value=o.device;s.onchange=()=>{o.device=s.value;const d=list.get(s.value);if(d){if(o.name===names[o.kind])o.name=d.name;o.room=siteRoomAt(objects,o.x,o.y)}save();draw();panel()};l.append(s);box.append(l)}
  if(['device','camera'].includes(o.kind)){const l=el('label','Помещение на плане'),s=el('select');energyOption(s,'','Без помещения');for(const r of objects.filter(x=>x.kind==='room'))energyOption(s,r.id,r.name);s.value=o.room||'';s.onchange=()=>{o.room=s.value;save();draw();panel()};l.append(s);box.append(l)}
  if(o.kind==='camera'){box.append(el('small','Перетащите круглую ручку ↻ возле камеры для поворота сектора. Это не PTZ.'));field('Направление, ° (0 = вправо)','angle','number',0,359);field('Угол обзора, °','fov','number',10,180);field('Дальность, условные единицы','range','number',20,600)}
  const del=el('button','Удалить объект','danger');del.onclick=()=>{if(!confirm('Удалить объект карты? Устройство из реестра не удаляется.'))return;objects=objects.filter(x=>x.id!==selected);for(const x of objects)if(x.room===selected)x.room='';selected=null;save();draw();panel()};box.append(del);
 }
 function point(e){const p=svg.createSVGPoint();p.x=e.clientX;p.y=e.clientY;return p.matrixTransform(svg.getScreenCTM().inverse())}
 function zoom(n,p={x:400,y:300}){if(drag)return;n=bound(n,.05,3,1);ox=p.x-(p.x-ox)*n/scale;oy=p.y-(p.y-oy)*n/scale;scale=n;draw()}
 $('obsMapLayers').onchange=e=>{const k=e.target.dataset.layer;if(!Object.hasOwn(names,k))return;if(e.target.checked)layers.add(k);else{layers.delete(k);if(get()?.kind===k)selected=null}draw();panel()};
 $('siteEdit').onclick=()=>{if(busy||!writable||!isAdmin())return;return run(()=>page('siteEditor'))};
 $('sitePlus').onclick=()=>zoom(scale*1.2);$('siteMinus').onclick=()=>zoom(scale/1.2);$('siteFit').onclick=fit;$('siteResetView').onclick=()=>{scale=1;ox=oy=0;draw()};
 svg.addEventListener('wheel',e=>{e.preventDefault();zoom(scale*(e.deltaY<0?1.12:1/1.12),point(e))},{passive:false});
 svg.addEventListener('pointerdown',e=>{
  if(e.button!==0||busy||drag)return;
  const id=e.target.closest('[data-object]')?.dataset.object,p=point(e),resize=!!e.target.closest('[data-resize]'),rotate=!!e.target.closest('[data-camera-rotate]');
  if(rotate&&(!edit||!writable||objects.find(x=>x.id===id)?.kind!=='camera'))return;
  if(id){
   selected=id;
   if(!edit){panel();draw();const o=get();if(o?.kind==='camera'&&o.device.startsWith('camera:')&&mapCameras.has(o.device))run(()=>openMapCamera(mapCameras.get(o.device).raw.id));return}
  }else if(!edit)selected=null;
  const o=id?get():null;
  if(id&&!o)return;
  // Capture on the stable SVG before replacing the selected marker's DOM.
  try{svg.setPointerCapture(e.pointerId)}catch{return}
  drag={pointerId:e.pointerId,id:id||null,p,ox,oy,x:o?.x,y:o?.y,w:o?.w,h:o?.h,angle:o?.angle,before:o&&['device','camera'].includes(o.kind)?structuredClone(o):null,resize,rotate,scale,changed:false};
  e.preventDefault?.();panel();draw()
 });
 function moveDrag(e){
  if(!drag||e.pointerId!==drag.pointerId)return;
  const p=point(e),dx=p.x-drag.p.x,dy=p.y-drag.p.y;
  if(!drag.changed&&dx===0&&dy===0)return;
  drag.changed=true;
  if(drag.id){
   const o=objects.find(x=>x.id===drag.id);
   if(o&&edit&&writable&&!busy){
    if(dx===0&&dy===0)Object.assign(o,{x:drag.x,y:drag.y,w:drag.w,h:drag.h,angle:drag.angle});
    else if(drag.rotate){
     const cx=drag.x*drag.scale+drag.ox,cy=drag.y*drag.scale+drag.oy;
     // Preserve the initial pointer offset; a touch near the pivot cannot define an angle.
     if(Math.hypot(p.x-cx,p.y-cy)>3){
      const delta=Math.atan2(p.y-cy,p.x-cx)-Math.atan2(drag.p.y-cy,drag.p.x-cx);
      o.angle=((Math.round(drag.angle+delta*180/Math.PI)%360)+360)%360;
     }
    }
    else if(drag.resize){const a=o.angle*Math.PI/180;o.w=bound(snap(drag.w+(dx*Math.cos(a)+dy*Math.sin(a))/drag.scale),20,1000,20);o.h=bound(snap(drag.h+(-dx*Math.sin(a)+dy*Math.cos(a))/drag.scale),20,1000,20)}
    else{o.x=bound(snap(drag.x+dx/drag.scale),-4000,4000,0);o.y=bound(snap(drag.y+dy/drag.scale),-4000,4000,0)}
   }
  }else{ox=drag.ox+dx;oy=drag.oy+dy}
  draw()
 }
 svg.addEventListener('pointermove',moveDrag);
 function finish(e){
  if(!drag||e.pointerId!==drag.pointerId)return;
  if(e.type==='pointerup')moveDrag(e);
  const start=drag,o=objects.find(x=>x.id===start.id);drag=null;
  if(!o)return;
  if(e.type!=='pointerup'||!edit||!writable||busy){
   Object.assign(o,{x:start.x,y:start.y,w:start.w,h:start.h,angle:start.angle});draw();panel();return
  }
  const moved=!start.resize&&!start.rotate&&(o.x!==start.x||o.y!==start.y);
  const rotated=start.rotate&&o.kind==='camera'&&o.angle!==start.angle;
  const auto=(moved||rotated)&&planId&&!dirty&&['device','camera'].includes(o.kind);
  if(moved&&o.device)o.room=siteRoomAt(objects,o.x,o.y);
  if(snapshot()!==baseline)save();
  panel();
  if(auto)return commitPlan({before:start.before,type:rotated?'rotate':'move'})
 }
 for(const type of ['pointerup','pointercancel','lostpointercapture'])svg.addEventListener(type,finish);
 $('siteAdd').onclick=e=>{const k=e.target.closest('[data-site-add]')?.dataset.siteAdd;add(k,(380-ox)/scale,(280-oy)/scale)};
 svg.addEventListener('dragover',e=>{if(edit&&e.dataTransfer.types.includes('application/x-tuyaserver-device')){e.preventDefault();e.dataTransfer.dropEffect='copy'}});
 svg.addEventListener('drop',e=>{if(!edit)return;const k=e.dataTransfer.getData('application/x-tuyaserver-device'),d=lookup().get(k);if(!d)return;e.preventDefault();const p=point(e);return add(d.type==='camera'?'camera':'device',(p.x-ox)/scale,(p.y-oy)/scale,k,d.name)});
 $('siteExport').onclick=()=>{const url=URL.createObjectURL(new Blob([JSON.stringify({schema:2,name:planName,objects},null,2)],{type:'application/json'})),a=el('a');a.href=url;a.download='tuyaserver-map.json';a.click();setTimeout(()=>URL.revokeObjectURL(url),1000)};
 async function mapSwitch(source){
 if(!canOperate()||relayBusy||!inventoryValid||editorMode||edit||busy)return;
 const who=activeUser;relayBusy=true;liveEpoch++;
 try{
  const d=await api('cards/live');if(who!==activeUser||$('sitemap').hidden)return;
  const zig=source.startsWith('zigbee:'),raw=(zig?d.zigbee.nodes:d.wifi).find(x=>x.source_key===source);
  const dp=zig?'1':raw?.pilot?.dp,v=raw?.dps?.[dp],permitted=zig?raw?.relay_control?.permitted:raw?.pilot?.permitted;
  if(!raw?.profile?.fresh||!permitted||typeof v!=='boolean'||!canOperate())throw Error('Нет свежего подтверждённого состояния или разрешения');
  if(!confirm((v?'Выключить':'Включить')+' «'+(raw.display_name||raw.name||'устройство')+'»?'))return;
  if(zig)await api('zigbee/'+encodeURIComponent(raw.gateway_id)+'/relay-switch',{cid:raw.cid,expected:v,value:!v});
  else await api('devices/'+encodeURIComponent(raw.id)+'/switch',{dp,expected:v,value:!v});
  msg('Команда подтверждена')
 }catch(e){msg(e.message+' · не повторяйте без проверки')}
 finally{relayBusy=false;inventoryValid=false;if(who===activeUser){try{await loadDevices();inventoryValid=!loadingDevices&&$('deviceInventoryWarning').hidden}catch{}draw();panel()}}
 }
 function resetAccount(){if(account!==activeUser){mapReadGeneration++;mapReadings.clear();mapCameras.clear();cameraStatusAt=0;account=activeUser;seq++;busy=false;loaded=false;dirty=false;plans=[];objects=[];planId=null;revision=0;planName='Новый план';writable=false;selectPlan();resetView()}}
 async function open(){if(!isAdmin()||$('sitemap').hidden)return;resetAccount();
 inventoryValid=false;mapReadings.clear();mapCameras.clear();cameraStatusAt=0;draw();panel();const who=activeUser;if(!loaded||!dirty)await pull(false);if(who!==activeUser||!isAdmin())return;try{const [registry,stats]=await Promise.all([api('cameras'),api('frigate/status').catch(()=>null)]);if(who!==activeUser||!isAdmin())return;const states=new Map((stats?.cameras||[]).map(c=>[c.id,c.state]));for(const c of registry.cameras||[])if(!c.archived&&/^cam_[0-9a-f]{32}$/.test(c.id)){const online=!!c.enabled&&states.get(c.id)==='receiving';mapCameras.set('camera:'+c.id,{type:'camera',kind:'camera',raw:c,name:c.name,location:'',online,status:!c.enabled?'Отключена':online?'Видео поступает':states.has(c.id)?'Видео не подтверждено':'Нет данных'});}cameraStatusAt=Date.now();}catch{}try{await espRefresh();await loadDevices();if(who!==activeUser)return;inventoryValid=!loadingDevices&&$('deviceInventoryWarning').hidden}catch(e){inventoryValid=false}draw();panel();await refreshMapReadings()}
 $('siteRefresh').onclick=()=>run(()=>open());
 // Check only revisions until the visible plan changes. Never replace an edit in flight.
 let polling=false,offline=false;
 async function syncPlan(){
  const n=seq,who=activeUser,id=planId;
  const current=()=>n===seq&&who===activeUser&&who===account&&isAdmin()&&id===planId&&
   !document.hidden&&!$('panel').hidden&&!$('sitemap').hidden&&!busy&&!dirty&&!drag&&
   !$('siteFields').contains(document.activeElement);
  if(polling||!current())return;
  polling=true;
  try{
   if(!loaded){await pull(false);return}
   const list=await api('site-plans');
   if(!current())return;
   const entry=list.plans.find(p=>p.id===id);
   if(!entry&&(id||list.plans.length&&!editorMode)){await pull(false);return}
   if(entry&&entry.revision!==revision){
    const fresh=await api('site-plans/'+id);
    if(!current()||fresh.id!==id)return;
    objects=normalize(fresh.objects);planName=fresh.name;revision=fresh.revision;
    undo=[];redo=[];baseline=snapshot();if(!get())selected=null;
    writable=list.writable===true;setEdit(editorMode);draw()
   }else if(writable!==(list.writable===true)){writable=list.writable===true;setEdit(editorMode)}
   if(JSON.stringify(plans)!==JSON.stringify(list.plans)){plans=list.plans;selectPlan();status()}
   if(offline){offline=false;status()}
  }catch(e){if(current()){offline=true;status('Не удалось обновить план. Повторим автоматически.')}}
  finally{polling=false}
 }
 setInterval(syncPlan,5000);
 setInterval(()=>{if(isAdmin()&&!$('panel').hidden&&!$('sitemap').hidden&&!document.hidden&&!busy&&!drag){draw();void refreshMapReadings()}},20000);
 return {open,mode,mount,allowNavigation,focusDevice,updateEsp(){if(!$('sitemap').hidden&&!edit&&!busy&&!drag){draw();panel()}}};
})();
