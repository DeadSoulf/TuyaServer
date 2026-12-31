async function obsIntegrations(){loadModuleCatalog().catch(()=>{});const box=$('obsIntegrationStats');box.replaceChildren();const [h,c]=await Promise.allSettled([api('health'),api('cloud')]);if(h.status==='fulfilled'){uiTile(box,'Сервер',h.value.status==='ok'?'На связи':h.value.status);uiTile(box,'Локальное управление',h.value.control_enabled?'Разрешено по списку':'Заблокировано')}else uiTile(box,'Сервер','Нет ответа');if(c.status==='fulfilled'){uiTile(box,'Облачные профили',c.value.profiles);uiTile(box,'Последний импорт',c.value.last_sync?formatStamp(c.value.last_sync):'Не выполнялся')}else uiTile(box,'Облачный импорт','Нет данных')}
async function uiLoadEvents(){uiEvents=[];uiRenderEvents();uiEvents=await api('events');uiRenderEvents()}
let edgeRequest=0;
let edgeEpoch=0;
async function edgeSearch(action,target){
 if(!isAdmin())return;
 const who=activeUser,epoch=++edgeEpoch,root=$('edgeFound'),sel=$('edgeScope'),chosen=target??sel.value;
 const live=()=>epoch===edgeEpoch&&isAdmin()&&who===activeUser;
 root.replaceChildren();
 try{
 const data=await api('edge/discovery',{action:'nodes'});
 if(!live())return;
 const nodes=(data.nodes||[]).filter(n=>n.status!=='revoked');
 sel.replaceChildren(new Option('Все узлы Edge',''));
 for(const n of nodes)sel.add(new Option(n.site+' · '+n.node+(n.status==='recent'?'':' · нет связи'),n.node));
 if(chosen&&!nodes.some(n=>n.node===chosen)){root.textContent='Узел недоступен. Выберите объект заново.';return}
 sel.value=chosen;
 if(!nodes.length){root.textContent='Нет подключённых узлов Edge';return}
 if(!action)return;
 const tasks=nodes.filter(n=>!chosen||chosen===n.node);
 const seen=new Set();
 for(const n of tasks){
 const box=el('section'),head=el('h3',n.site+' · '+n.node),note=el('p','Ожидание ответа…'),list=el('div',undefined,'grid');
 root.append(box);box.append(head,note,list);
 const ask=(action,id='',mac='')=>api('edge/discovery',{action,node:n.node,id,mac});
 async function refresh(){
 let d=await ask(action);
 for(let k=0;d.state==='pending'&&k<38;k++){
 await new Promise(r=>setTimeout(r,5000));if(!live())return;
 d=await ask('result',d.id);
 }
 if(!live())return;
 const names={offline:'Нет связи с узлом',unavailable:'Снимок DHCP/ARP недоступен или устарел',expired:'Запустите поиск ещё раз',pending:'Узел не ответил вовремя'};
 if(!['saved','ready'].includes(d.state)){note.textContent=names[d.state]||'Проверьте версию Edge';return}
 let count=0;
 for(const item of d.devices){
 const key=item.site+'/'+item.mac;
 if(seen.has(key))continue;seen.add(key);count++;
 const card=el('article',undefined,'tile'),label=el('b','');
 const added=()=>{label.textContent='✓ Уже добавлено'};
 const info=item.identity;
 const title=info?.hint||item.name||item.model||item.mac;
 card.append(el('h3',title));
 if(info?.source)card.append(el('small',info.source,'subtle'));
 if(info?.network_vendor)card.append(el('p','Сетевой модуль · '+info.network_vendor));
 if(item.name&&item.name!==title)card.append(el('p','Имя в сети · '+item.name));
 card.append(el('p',item.ip+' · '+item.mac),el('p',item.node+' · '+item.protocol.toUpperCase()),label);
 if(item.state==='address_conflict')label.textContent='Конфликт адресов · проверьте DHCP';else if(item.state==='added')added();
 else{
 const moved=item.state==='address_changed';label.textContent=moved?'Изменился IP-адрес':'Новое устройство';
 const btn=el('button',moved?'Обновить адрес':'Добавить в реестр');btn.type='button';
 btn.onclick=()=>run(async()=>{if(!live())return;btn.disabled=true;try{const result=await ask(moved?'update':'add',d.id,item.mac);if(result.state!=='saved')throw Error('Повторите поиск');btn.remove();added();if(who===activeUser&&isAdmin()){const ok=await refreshEdgeList();if(who===activeUser&&isAdmin()){updateDeviceCounts();renderDevices();if(!ok)note.textContent='Сохранено. Не удалось обновить список Edge.'}}}finally{btn.disabled=false}});
 card.append(btn);
 }
 list.append(card);
 }
 note.textContent='Уникальных устройств: '+count+(d.devices.length>=128?' · достигнут лимит снимка':'');
 }
 refresh().catch(e=>{if(live())note.textContent='Ошибка поиска: '+e.message});
 }
 }catch(e){if(live())root.textContent=e.message}
}
$('edgeFind').onclick=()=>edgeSearch('start');
$('edgeSaved').onclick=()=>edgeSearch('saved');
$('edgeScope').onchange=()=>{edgeEpoch++;$('edgeFound').replaceChildren()};
// The monitor is scoped to the current administrator and visible settings
// page. It never sends discovery requests unless a person clicks a node action.
let edgeMonitorOwner=null,edgeMonitorAbort=null,edgeMonitorBusy=false;
let edgeMonitorRows=[],edgeMonitorBaseline=new Map(),edgeMonitorEvents=[];
let edgeMonitorCheckedAt=0,edgeMonitorBaselineAt=0,edgeMonitorFresh=false,edgeMonitorRenderKey='';
const edgeStatusLabels={pending:'Ожидает первого отчёта',recent:'На связи',stale:'Нет свежего отчёта',revoked:'Доступ отозван',clock:'Проверьте время сервера'};
function edgeResetMonitor(){
 edgeRequest++;edgeMonitorAbort?.abort();edgeMonitorAbort=null;edgeMonitorBusy=false;
 edgeMonitorOwner=null;edgeMonitorRows=[];edgeMonitorBaseline=new Map();edgeMonitorEvents=[];
 edgeMonitorCheckedAt=0;edgeMonitorBaselineAt=0;edgeMonitorFresh=false;edgeMonitorRenderKey='';
 $('edgePanel').hidden=!isAdmin();$('edgeRows').replaceChildren();$('edgeNote').textContent='';
 $('edgeMonitorEvents').replaceChildren();$('edgeHistoryNote').textContent='';$('edgeRefresh').disabled=false;
}
function edgeMonitorVisible(){
 return isAdmin()&&!$('panel').hidden&&!$('systemSettings').hidden&&!document.hidden
}
function edgeNormalizeSnapshot(d){
 if(!Array.isArray(d.nodes)||d.nodes.length>128||!Number.isSafeInteger(d.checked_at)||d.checked_at<=0||
  !Number.isSafeInteger(d.skipped)||d.skipped<0||typeof d.truncated!=='boolean')throw Error('Некорректный снимок');
 const ids=new Set(),valid=v=>typeof v==='string'&&/^[A-Za-z0-9][A-Za-z0-9_-]{0,47}$/.test(v);
 const rows=d.nodes.map(n=>{
  if(!n||!valid(n.node)||!valid(n.site)||ids.has(n.node)||!Object.hasOwn(edgeStatusLabels,n.status)||
    !Number.isSafeInteger(n.seen)||n.seen<0)throw Error('Некорректная запись узла');
  ids.add(n.node);
  return {node:n.node,site:n.site,status:n.status,seen:n.seen,version:typeof n.version==='string'?n.version.slice(0,64):null,
   memory_bytes:Number.isSafeInteger(n.memory_bytes)&&n.memory_bytes>=0?n.memory_bytes:null,
   load_1m:Number.isFinite(n.load_1m)&&n.load_1m>=0?n.load_1m:null}
 });
 return {rows,complete:d.skipped===0&&!d.truncated}
}
function edgeTrackSnapshot(rows,checkedAt){
 // Reports that disappear or revert to pending/clock/revoked are not link
 // losses or recoveries. A clock rollback or registration reset re-baselines.
 const next=new Map(),changes=[];
 for(const n of rows){
  const old=edgeMonitorBaseline.get(n.node);next.set(n.node,n);
  if(!old||checkedAt<edgeMonitorBaselineAt||old.site!==n.site||n.seen<old.seen)continue;
  const loss=old.status==='recent'&&n.status==='stale';
  const recovery=old.status==='stale'&&n.status==='recent'&&n.seen>old.seen;
  if(loss||recovery)changes.push({node:n.node,site:n.site,checkedAt,loss});
 }
 edgeMonitorBaseline=next;edgeMonitorBaselineAt=checkedAt;
 if(changes.length){
  edgeMonitorEvents=[...changes,...edgeMonitorEvents].slice(0,20);
  const box=$('edgeMonitorEvents');box.replaceChildren();
  for(const e of edgeMonitorEvents)box.append(el('p',formatStamp(e.checkedAt)+' · '+e.site+' / '+e.node+' — '+(e.loss?'Потеря свежих отчётов':'Свежие отчёты восстановились')));
 }
}
function edgeServerHistory(d){
 if(!Object.hasOwn(d,'history_state'))return false;
 const valid=v=>typeof v==='string'&&/^[A-Za-z0-9][A-Za-z0-9_-]{0,47}$/.test(v);
 const states={ok:'Сервер сохраняет историю каждые 30 секунд, в том числе при закрытой панели.',
  stale:'Последняя сохранённая история; свежего полного снимка нет.',
  waiting:'Сервер ещё не сохранил первый полный снимок.',
  unavailable:'Сохранённая история недоступна.'};
 if(!Object.hasOwn(states,d.history_state)||!Array.isArray(d.history)||d.history.length>100||
  !Number.isSafeInteger(d.history_checked_at)||d.history_checked_at<0||
  d.history.some(e=>!e||!valid(e.node)||!valid(e.site)||!Number.isSafeInteger(e.checked_at)||e.checked_at<=0||typeof e.loss!=='boolean'))
  throw Error('Некорректная история Edge');
 edgeMonitorEvents=d.history.map(e=>({node:e.node,site:e.site,checkedAt:e.checked_at,loss:e.loss}));
 const note=$('edgeHistoryNote');
 note.textContent=states[d.history_state]+(d.history_checked_at?' Проверено '+formatStamp(d.history_checked_at)+'.':'');
 const box=$('edgeMonitorEvents');box.replaceChildren();
 if(!edgeMonitorEvents.length)box.textContent='Переходов связи пока не зафиксировано.';
 for(const e of edgeMonitorEvents)box.append(el('p',formatStamp(e.checkedAt)+' · '+e.site+' / '+e.node+' — '+(e.loss?'Потеря свежих отчётов':'Свежие отчёты восстановились')));
 return true
}
async function edgeOpenNode(node,action,who){
 if(who!==activeUser||!isAdmin()||!edgeMonitorFresh||!edgeMonitorRows.some(n=>n.node===node&&
  n.status!=='revoked'&&(action==='saved'||n.status==='recent')))return;
 await page('discovery',action,node)
}
function edgeRenderMonitor(){
 const key=JSON.stringify([edgeMonitorRows,edgeMonitorFresh]);
 if(key===edgeMonitorRenderKey)return;
 edgeMonitorRenderKey=key;
 const box=$('edgeRows'),who=activeUser;box.replaceChildren();
 for(const n of edgeMonitorRows){
  const card=el('article',undefined,'tile');
  card.append(el('h3',n.node),el('p','Локация: '+n.site),el('b',(edgeMonitorFresh?'':'Последний статус: ')+edgeStatusLabels[n.status]),
   el('p','Последний отчёт: '+(n.seen?formatStamp(n.seen):'—')),
   el('p','Версия: '+(n.version||'—')),
   el('p','Память агента: '+(n.memory_bytes==null?'—':(n.memory_bytes/1048576).toFixed(2)+' МиБ')),
   el('p','Средняя нагрузка за минуту: '+(n.load_1m??'—')));
  if(n.status!=='revoked'){
   const actions=el('div',undefined,'dialog-actions');
   for(const [action,label] of [['saved','Сохранённые устройства'],['start','Найти устройства']]){
    const b=el('button',label);b.type='button';b.disabled=!edgeMonitorFresh||(action==='start'&&n.status!=='recent');
    b.onclick=()=>run(()=>edgeOpenNode(n.node,action,who));actions.append(b)
   }
   card.append(actions)
  }
  box.append(card)
 }
}
async function refreshEdgeNodes(){
 if(!isAdmin()){edgeResetMonitor();return}
 const who=activeUser;
 if(edgeMonitorOwner!==who){edgeResetMonitor();edgeMonitorOwner=who}
 $('edgePanel').hidden=false;
 if(edgeMonitorBusy)return;
 const id=++edgeRequest,note=$('edgeNote'),button=$('edgeRefresh'),abort=new AbortController();
 const live=()=>id===edgeRequest&&isAdmin()&&who===activeUser;
 edgeMonitorAbort=abort;edgeMonitorBusy=true;button.disabled=true;
 const timeout=setTimeout(()=>abort.abort(),8000);
 if(!edgeMonitorCheckedAt)note.textContent='Загрузка…';
 if(!edgeMonitorEvents.length)$('edgeMonitorEvents').textContent='Переходов связи пока не замечено.';
 let problem='';
 try{
  const r=await fetch('/api/edge/nodes',{cache:'no-store',signal:abort.signal});
  if(!live())return;
  if(r.status===401){edgeResetMonitor();showLogin();return}
  if(r.status===403){edgeResetMonitor();$('edgePanel').hidden=true;return}
  if(!r.ok)throw Error('Не удалось получить состояние узлов.');
  const d=await r.json();
  if(!live())return;
  const serverHistory=edgeServerHistory(d);
  if(d.state!=='ok'){problem=({disabled:'Мониторинг доступен в рабочем режиме.',missing:'Реестр пока недоступен.'})[d.state]||'Реестр недоступен.'}
  else{
   const {rows,complete}=edgeNormalizeSnapshot(d);
   if(complete){
    if(!serverHistory)edgeTrackSnapshot(rows,d.checked_at);edgeMonitorRows=rows;edgeMonitorCheckedAt=d.checked_at;edgeMonitorFresh=true;
    const counts={recent:0,stale:0,pending:0,revoked:0,clock:0};
    for(const n of rows)counts[n.status]++;
    note.textContent='Проверено '+formatStamp(d.checked_at)+' · На связи: '+counts.recent+' · Нет свежего отчёта: '+counts.stale+
     ' · Ожидают: '+counts.pending+' · Отозваны: '+counts.revoked+' · Ошибка времени: '+counts.clock+'.';
    edgeRenderMonitor();return
   }
   // Never infer node disappearance or recovery from a partial registry.
   problem='Неполный реестр.'+(d.skipped?' Пропущено записей: '+d.skipped+'.':'')+(d.truncated?' Достигнут лимит.':'');
   if(!edgeMonitorCheckedAt)edgeMonitorRows=rows
  }
 }catch{if(live()){problem='Не удалось получить состояние узлов.';$('edgeHistoryNote').textContent='Последняя полученная история; сервер недоступен.'}}
 finally{clearTimeout(timeout);if(id===edgeRequest){edgeMonitorAbort=null;edgeMonitorBusy=false;button.disabled=false}}
 if(live()){
  edgeMonitorFresh=false;note.textContent=problem+(edgeMonitorCheckedAt?' Последний подтверждённый снимок: '+formatStamp(edgeMonitorCheckedAt)+'.':'')+' Изменения связи не определяются.';
  edgeRenderMonitor()
 }
}
$('edgeRefresh').onclick=refreshEdgeNodes;
setInterval(()=>{if(edgeMonitorVisible())void refreshEdgeNodes()},30000);
document.addEventListener('visibilitychange',()=>{if(edgeMonitorVisible())void refreshEdgeNodes()});
