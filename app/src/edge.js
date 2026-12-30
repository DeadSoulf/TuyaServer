async function obsIntegrations(){loadModuleCatalog().catch(()=>{});const box=$('obsIntegrationStats');box.replaceChildren();const [h,c]=await Promise.allSettled([api('health'),api('cloud')]);if(h.status==='fulfilled'){uiTile(box,'Сервер',h.value.status==='ok'?'На связи':h.value.status);uiTile(box,'Локальное управление',h.value.control_enabled?'Разрешено по списку':'Заблокировано')}else uiTile(box,'Сервер','Нет ответа');if(c.status==='fulfilled'){uiTile(box,'Облачные профили',c.value.profiles);uiTile(box,'Последний импорт',c.value.last_sync?formatStamp(c.value.last_sync):'Не выполнялся')}else uiTile(box,'Облачный импорт','Нет данных')}
async function uiLoadEvents(){uiEvents=[];uiRenderEvents();uiEvents=await api('events');uiRenderEvents()}
let edgeRequest=0;
let edgeEpoch=0;
async function edgeSearch(action){
 if(!isAdmin())return;
 const who=activeUser,epoch=++edgeEpoch,root=$('edgeFound'),sel=$('edgeScope'),chosen=sel.value;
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
async function refreshEdgeNodes(){
 const id=++edgeRequest,box=$('edgeRows'),note=$('edgeNote');
 $('edgePanel').hidden=!isAdmin();box.replaceChildren();note.textContent='';
 if(!isAdmin())return;
 note.textContent='Загрузка…';
 try{
  const d=await api('edge/nodes');
  if(id!==edgeRequest||!isAdmin())return;
  if(d.state!=='ok'){note.textContent=({disabled:'Доступно в рабочем режиме.',missing:'Реестр ещё не создан.'})[d.state]||'Реестр недоступен.';return}
  const labels={pending:'Ожидает первого отчёта',recent:'На связи',stale:'Нет отчёта более 3 минут',revoked:'Доступ отозван',clock:'Проверьте время сервера'};
  note.textContent=[d.nodes.length?'Состояние по времени получения отчёта.':'Узлов для отображения нет.',d.skipped?'Пропущено записей: '+d.skipped+'.':'',d.truncated?'Показана только часть реестра.':''].filter(Boolean).join(' ');
  for(const n of d.nodes){
   const card=el('article',undefined,'tile');
   card.append(el('h3',n.node),el('p','Локация: '+n.site),el('b',labels[n.status]||'Неизвестно'),
    el('p','Последний отчёт: '+(n.seen?new Date(n.seen*1000).toLocaleString('ru-RU'):'—')),
    el('p','Версия: '+(n.version||'—')),
    el('p','Память агента: '+(n.memory_bytes==null?'—':(n.memory_bytes/1048576).toFixed(2)+' МиБ')),
    el('p','Средняя нагрузка за минуту: '+(n.load_1m??'—')));
   box.append(card)
  }
 }catch{if(id===edgeRequest&&isAdmin())note.textContent='Не удалось получить состояние узлов.'}
}
$('edgeRefresh').onclick=refreshEdgeNodes;
