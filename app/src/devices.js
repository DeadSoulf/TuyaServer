function fill(d){$('key').disabled=!secretAllowed;$('key').placeholder=secretAllowed?'':'Требуется защищённое соединение';$('did').value=d.id;$('dname').value=d.name||d.id;$('ip').value=d.address||'';$('ver').value=['3.4','3.5'].includes(d.version)?d.version:'';$('key').value=''}
let selected=null,controlEnabled=false;
function state(d){if(d.profile?.kind==='gateway'&&d.gateway_status?.result==='ok')return gatewayFresh(d.gateway_status)?'Шлюз отвечает':'Последний ответ шлюза';return !d.has_key?'Нет ключа':(isAdmin()&&!d.address)||!d.version?'Нет IP/протокола':d.profile?.fresh?'В сети':d.connection==='online'?'Данные устарели':d.connection==='offline'?(d.profile?.kind==='gateway'?'Шлюз: нет ответа DP':'Нет связи'):'Ожидание'}
function renderDP(ds){
 const d=ds.find(x=>x.id===selected);$('dpPanel').hidden=!d;if(!d)return;
 $('dpTitle').textContent=d.name+' — Data Points';$('dpInfo').textContent=state(d)+(d.checked_at?' · проверка '+formatStamp(d.checked_at):'')+' · последние полученные значения';$('dpRows').replaceChildren();
 for(const [dp,val] of Object.entries(d.dps||{})){
  const r=$('dpRows').insertRow();cell(r,dp+(d.profile?.labels?.[dp]?' · '+d.profile.labels[dp]:d.mapping?.[dp]?.code?' · '+d.mapping[dp].code:''));cell(r,d.profile?.kind==='smart_meter'&&dp==='106'?'Скрыт':JSON.stringify(val));const t=cell(r,'');
  if(dp===d.pilot?.dp&&d.pilot?.permitted&&typeof val==='boolean')wifiRelayButton(t,d);
 }
}
let deviceData=[],deviceView='cards',loadingDevices=false,showAllMetrics=false;let favorites=new Set(),favoritesReady=false,favoriteOnly=false,favoriteBusy=false,favoriteEpoch=0;let cardPrefs={},cardPrefsReady=false,cardPrefEditing=null,cardPrefBusy=false;let savedOrder={order:[],revision:0},orderReady=false,orderBusy=false,orderDraft=[],orderItems=new Map(),orderDrag=null,orderDefault=false,orderBaseRevision=0;let yandexData={devices:[],checked_at:null},visibilityBusy=false,yandexLoading=false,yandexRevision=0;
function el(tag,text,cls){const n=document.createElement(tag);if(text!==undefined)n.textContent=text;if(cls)n.className=cls;return n}
function driverStatus(driver){if(!driver)return '';const states={active:'активен',candidate_read_only:'предварительный профиль, только чтение',credentials_required:'нужен локальный ключ',awaiting_read:'ожидает подтверждённого чтения',awaiting_capabilities:'нет подтверждённых функций',event_mapping_required:'требуется привязка событий кнопок',diagnostic_only:'только диагностика',unknown:'не определён'};return (driver.title||'Драйвер')+' · '+(states[driver.state]||'состояние не определено')}
function switchReason(reason){return ({view_only:'Для вашей учётной записи разрешён только просмотр. Обратитесь к администратору.',credentials_required:'Не задан ключ устройства или шлюза.',awaiting_read:'Нет подтверждённого текущего состояния. Обновите показания.',disabled:'Управление отключено в настройках сервера.',policy_or_allowlist:'Управление не разрешено политикой или списком устройств.',unsupported_profile:'Управление не предусмотрено подтверждённым профилем.',available:'Ручное управление доступно.'})[reason]||'Управление недоступно.'}
function statusTag(d){const fresh=d.profile?.fresh||(d.profile?.kind==='gateway'&&gatewayFresh(d.gateway_status));return el('span',(fresh?'● ':'○ ')+state(d),'status '+(fresh?'online':'offline'))}
function openDetail(id){$('directTechnical').open=false;meterTab='home';meterRequest++;$('meterMessage').textContent='';selected=id;$('detailMessage').textContent='';$('pilotResult').textContent='';$('dpDetails').open=false;renderDetail();if(!$('detailDialog').open)$('detailDialog').showModal()}
function renderLegacyDetail(){const d=deviceData.find(x=>x.id===selected);if(!d)return;$('detailTitle').textContent=d.display_name||d.name;$('detailMeta').replaceChildren();const pairs=[['Расположение',d.display_location||'—'],['Исходное имя',d.name],['Модель',d.model||'—'],['Связь',state(d)],['IP',d.address||'—'],['Протокол',d.version||'—'],['Local Key',d.has_key?'Получен':'Нет'],['Проверка',formatStamp(d.checked_at)],['Device ID',d.id],['Категория',d.category||'—'],['Product ID',d.product||'—'],['Получено DP',Object.keys(d.dps||{}).length]];for(const m of d.profile?.metrics||[])pairs.push([m.label,String(m.value)+' '+m.unit+(d.profile.fresh?'':' (последнее)')]);if(d.profile?.kind==='smart_meter')pairs.push(['Пакет измерений DP6',d.profile.phase_report?'Получен '+d.profile.phase_report.age_seconds+' с назад':'Нет свежих данных']);if(d.profile?.relay!==null&&d.profile?.relay!==undefined)pairs.push(['Реле (последнее состояние)',d.profile.relay?'Включено':'Выключено']);for(const x of d.profile?.details||[])if(!x.group)pairs.push([x.label,x.value]);for(const [k,v] of pairs){const t=el('div');t.append(el('small',k),el('strong',v));$('detailMeta').append(t)}if(d.profile?.kind==='smart_meter'){const groups=new Map();for(const x of d.profile.details||[]){if(!x.group)continue;if(!groups.has(x.group))groups.set(x.group,[]);groups.get(x.group).push(x)}for(const name of ['Управление','Защита','Учёт энергии','Измерения','Экран','Устройство']){const rows=groups.get(name);if(!rows?.length)continue;const section=el('details',undefined,'sys-param-group');section.style.gridColumn='1/-1';section.open=name==='Защита'||name==='Управление';section.append(el('summary',name+' · '+rows.length));const grid=el('div',undefined,'sys-param-grid');for(const x of rows){const item=el('div');item.append(el('small',x.label),el('strong',x.value));grid.append(item)}section.append(grid);$('detailMeta').append(section)}}if(d.profile?.kind==='three_phase_meter'){const box=el('div');box.style.gridColumn='1/-1';box.append(el('strong','Показания по фазам'));const scroll=el('div',undefined,'scroll'),table=el('table'),header=table.insertRow();for(const h of ['Фаза','Напряжение, В','Ток, А','Мощность, Вт'])cell(header,h);const values=new Map(d.profile.metrics.map(m=>[m.dp,m.value]));for(const [phase,...ids] of [['A','125','126','127'],['B','128','129','130'],['C','131','132','133']]){const r=table.insertRow();cell(r,phase);for(const id of ids)cell(r,values.get(id)??'—')}scroll.append(table);box.append(scroll);if(!d.profile.fresh)box.append(el('small','Последние сохранённые данные'));$('detailMeta').append(box)}if(d.profile?.note){const box=el('div',d.profile.note);box.style.gridColumn='1/-1';$('detailMeta').append(box)}$('pilotPanel').hidden=!isAdmin()||!d.pilot?.eligible;$('pilotInfo').textContent=d.pilot?.permitted?'Ручное управление доступно.':switchReason(d.pilot?.reason);$('refreshDetail').disabled=!canOperate()||!d.has_key||!d.version||(isAdmin()&&!d.address);renderDP(deviceData)}
function openEdit(d){if(!isAdmin())return;if($('detailDialog').open)$('detailDialog').close();$('deviceForm').reset();fill(d||{id:'',name:'',address:'',version:''});$('did').readOnly=!!(d&&deviceData.some(x=>x.id===d.id));$('editTitle').textContent=d&&deviceData.some(x=>x.id===d.id)?'Настройки: '+(d.name||d.id):'Добавить устройство';$('editMessage').textContent='';if(d?.version&&!$('ver').value)$('editMessage').textContent='Версия протокола не поддерживается. Проверьте версию устройства перед сохранением.';
$('editDialog').showModal()}

let meterTab='home',meterRequest=0,meterPolling=false;
function meterTile(label,value,unit=''){
 const t=el('div',undefined,'meter-detail-tile');t.append(el('small',label),el('strong',typeof value==='number'&&Number.isFinite(value)?energyNum(value)+(unit?' '+unit:''):'—'));return t
}
function renderDetail(){
 renderLegacyDetail();
 const d=deviceData.find(x=>x.id===selected),isMeter=d?.profile?.kind==='smart_meter';
 $('meterDetail').hidden=!isMeter;$('detailLegacy').hidden=!!isMeter&&meterTab!=='settings';
 if(!d){if($('detailDialog').open)$('detailDialog').close();return}const desc=deviceDescriptor(d,d.profile?.kind==='gateway'?'gateway':'wifi');detailSettings($('directSettings'),desc);
 const main=$('directSummary');main.replaceChildren();main.hidden=isMeter;
 if(!isMeter){main.append(el('p',state(d),'subtle'));if(d.profile?.driver)main.append(el('small',driverStatus(d.profile.driver),'subtle'));if(d.pilot?.eligible&&!d.pilot?.permitted)main.append(el('p',switchReason(d.pilot.reason),'subtle'));const grid=el('div',undefined,'meter-detail-grid');for(const m of d.profile?.metrics||[])grid.append(meterTile(m.label,m.value,m.unit||''));if(grid.children.length)main.append(grid);if(typeof d.profile?.relay==='boolean')main.append(el('strong',d.profile.relay?'Включено':'Выключено'));const controls=el('div',undefined,'relay-card-actions');wifiRelayButton(controls,d);if(controls.children.length)main.append(controls);if(!grid.children.length&&d.profile?.kind!=='gateway'&&typeof d.profile?.relay!=='boolean')main.append(el('small','Нет подтверждённых показаний','subtle'));}
 if(isMeter)renderMeterDetail(d)
}
let obsDetailConsumption=null;
function obsDetailUsage(){
 const account=activeUser,now=performance.now(),cached=obsDetailConsumption;
 if(cached&&cached.account===account&&now-cached.at<30000)return cached.promise;
 const entry={account,at:now,promise:null};
 entry.promise=api('energy/consumption').catch(e=>{if(obsDetailConsumption===entry)obsDetailConsumption=null;throw e});
 obsDetailConsumption=entry;return entry.promise;
}
function renderMeterDetail(d,force=false){
 const tabs=$('meterTabs'),area=$('meterContent'),p=d.profile||{},id=d.id;
 tabs.replaceChildren();
 for(const [key,label] of [['home','Главная'],['timer','Таймер'],['settings','Настройки'],['energy','Энергия'],['journal','Журнал']].filter(([key])=>isAdmin()||['home','energy'].includes(key))){
  const b=el('button',label);b.type='button';b.setAttribute('role','tab');b.setAttribute('aria-selected',String(meterTab===key));b.onclick=()=>{meterTab=key;meterRequest++;$('meterMessage').textContent='';$('detailLegacy').hidden=key!=='settings';renderMeterDetail(d,true)};tabs.append(b)
 }
 if(!force&&meterTab!=='home'&&area.dataset.device===id&&area.dataset.tab===meterTab)return;
 area.dataset.device=id;area.dataset.tab=meterTab;area.replaceChildren();const req=++meterRequest,valid=()=>req===meterRequest&&selected===id&&area.dataset.tab===meterTab;
 if(meterTab==='home'){
  const phaseAge=obsPhaseAge(d);const values=new Map((p.metrics||[]).filter(m=>!m.dp.startsWith('6.')||Number.isFinite(phaseAge)&&m.source_ts===p.phase_ts).map(m=>[m.dp,m.value]));
  area.append(el('p',state(d)+(p.fresh?'':' · последние данные'),'meter-detail-status subtle'));if(p.driver)area.append(el('small',driverStatus(p.driver),'subtle'));
  const grid=el('div',undefined,'meter-detail-grid');
  for(const [dp,label,unit] of [['6.voltage','Напряжение','В'],['6.current','Ток','А'],['131','Температура процессора','°C'],['6.power','Мощность','Вт']])grid.append(meterTile(label,values.get(dp),unit));
  area.append(grid);
  const controls=el('div',undefined,'meter-power-area'),v=p.relay,dp=d.pilot?.dp,allowed=canOperate()&&d.pilot?.permitted&&dp==='16'&&typeof v==='boolean';
  const power=el('button','⏻',v===true?'is-on':'');power.type='button';power.disabled=!allowed||relayBusy;power.setAttribute('aria-label',v===true?'Выключить питание':'Включить питание');
  power.onclick=async()=>{if(relayBusy||!allowed)return;relayBusy=true;liveEpoch++;power.disabled=true;$('meterMessage').textContent='Отправляем команду…';try{await api('devices/'+encodeURIComponent(id)+'/switch',{dp,value:!v,expected:v});$('meterMessage').textContent='Команда подтверждена.'}catch(e){$('meterMessage').textContent=e.message}finally{relayBusy=false;try{await loadDevices()}catch(e){$('meterMessage').textContent='Не удалось обновить состояние. Проверьте устройство.'}if(power.isConnected)power.disabled=!allowed}};
  controls.append(power,el('strong',v===true?'Включено':v===false?'Выключено':'Состояние неизвестно'));
  if(!allowed)controls.append(el('small',d.pilot?.permitted?'Нет подтверждённого состояния':switchReason(d.pilot?.reason),'subtle'));
  area.append(controls);
  const totals=el('div',undefined,'meter-detail-grid'),today=meterTile('За сегодня',null,'кВт·ч');totals.append(today,meterTile('Всего энергии',values.get('1'),'кВт·ч'));area.append(totals);
  const coverage=el('small','Загружаем расход за сегодня…','subtle');area.append(coverage);
  obsDetailUsage().then(data=>{if(!valid())return;const t=data.devices.find(x=>x.id===id)?.periods?.today;today.querySelector('strong').textContent=typeof t?.kwh==='number'?energyNum(t.kwh)+' кВт·ч':'—';coverage.textContent=t?.count?'Учтено '+energyNum(t.covered_seconds/3600)+' ч из '+energyNum(t.elapsed_seconds/3600)+' ч. Возможны пропуски.':'За сегодня нет учтённых интервалов.'}).catch(e=>{if(valid())coverage.textContent=e.message});
  if(!values.has('6.voltage'))area.append(el('small','Нет свежего пакета измерений напряжения, тока и мощности.','subtle'));else area.append(el('small','Фазные измерения: '+Math.floor(phaseAge)+' с назад','subtle'));
  if(canOperate())button(area,'Обновить показания',async()=>{try{$('meterMessage').textContent=await refreshWifiCard(id)}catch(e){$('meterMessage').textContent=e.message}});
 }else if(meterTab==='timer'){
  area.append(el('p','Таймер устройства пока не подключён. Чтение и запись расписания требуют проверенной схемы команд.','subtle'));
 }else if(meterTab==='settings'){
  if(isAdmin()&&d.pilot?.permitted)button(area,'Настройки реле и защиты',async()=>openFactory(d));
  area.append(el('p','Технические параметры и диагностика ниже.','subtle'));
 }else if(meterTab==='energy'){
  const row=el('div',undefined,'meter-detail-tabs'),period=el('select'),metric=el('select');
  for(const [k,l] of [['day','24 часа'],['month','30 дней'],['year','365 дней']])energyOption(period,k,l);
  for(const [k,l] of [['usage','Расход, кВт·ч'],['1','Всего энергии'],['6.voltage','Напряжение'],['6.current','Ток'],['6.power','Мощность'],['131','Температура']])energyOption(metric,k,l);
  period.setAttribute('aria-label','Период');metric.setAttribute('aria-label','Показатель');row.append(metric,period);area.append(row);
  const info=el('p','Загрузка истории…','subtle'),plot=el('div',undefined,'meter-detail-plot');plot.id='meterPlot';plot.hidden=true;const svg=energySVG('svg',{id:'meterChart',viewBox:'0 0 800 300',role:'img','aria-label':'График показаний'});plot.append(svg);area.append(info,plot);
  let seq=0;const load=async()=>{const n=++seq;info.textContent='Загрузка истории…';plot.hidden=true;try{const h=await api('energy/history?'+new URLSearchParams({did:id,metric:metric.value,period:period.value}));if(!valid()||seq!==n)return;const s=h.summary;info.textContent=s.count?(h.metric.id==='usage'?'Расход за учтённые интервалы: '+energyNum(s.total)+' кВт·ч · учтено '+energyNum(s.covered_seconds/3600)+' ч':'Последнее: '+energyNum(s.last)+' '+h.metric.unit+' · записей '+s.count):'История пока отсутствует.';drawEnergy(h,'meterChart','meterPlot')}catch(e){if(valid()&&seq===n)info.textContent=e.message}};
  metric.onchange=period.onchange=load;load();
 }else if(meterTab==='journal'){
  const info=el('p','Загрузка журнала…','subtle');area.append(info);
  api('events').then(events=>{if(!valid())return;const rows=events.filter(e=>String(e.message).includes(id));info.textContent=rows.length?'Последние события HomeAiServer по устройству':'В последних 100 событиях сервера нет записей по этому устройству.';for(const e of rows)area.append(el('p',formatStamp(e.ts)+' — '+String(e.message).split(id).join(d.display_name||d.name)))}).catch(e=>{if(valid())info.textContent=e.message});
 }
}
setInterval(async()=>{if(meterPolling||relayBusy||loadingDevices||document.hidden||!$('detailDialog').open||$('meterDetail').hidden||meterTab!=='home'||$('factoryDialog').open)return;const id=selected,epoch=liveEpoch;meterPolling=true;try{const data=await api('cards/live');if(epoch!==liveEpoch||selected!==id||!$('detailDialog').open||meterTab!=='home'||relayBusy)return;deviceData=data.wifi;renderDetail()}catch(e){if(epoch===liveEpoch&&selected===id&&$('detailDialog').open&&meterTab==='home'){const d=deviceData.find(x=>x.id===id);if(d?.profile){d.profile.phase_ts=null;d.profile.metrics=(d.profile.metrics||[]).filter(m=>!m.dp.startsWith('6.'));d.profile.summary_metrics=(d.profile.summary_metrics||[]).filter(m=>!m.dp.startsWith('6.'));renderDetail()}$('meterMessage').textContent='Нет свежего ответа сервера.'}}finally{meterPolling=false}},10000);
function wifiCard(d){const tile=el('article',undefined,'device-card'),top=el('div',undefined,'top'),head=el('div');head.append(artworkHeading(d,d.display_name||d.name),el('small',d.model||'Модель неизвестна'));top.append(head,statusTag(d));tile.append(top,el('span',d.profile?.kind==='gateway'?'Шлюз · Wi-Fi':'Wi-Fi','transport-label'));const p=d.profile||{};if(p.relay!==null&&p.relay!==undefined)tile.append(el('p',(p.fresh?'Реле: ':'Последнее состояние: ')+(p.relay?'Включено':'Выключено')));if(p.summary_metrics?.length){const grid=el('div',undefined,'metrics');for(const m of p.summary_metrics){const metric=el('div',undefined,'metric');metric.append(el('small',m.label),el('strong',String(m.value)+' '+m.unit));grid.append(metric)}tile.append(grid);if(!p.fresh)tile.append(el('small','Последние сохранённые показания'));if(p.note)tile.append(el('small',p.note))}else{tile.append(el('small',p.kind==='gateway'?'Дочерние устройства во вкладке Zigbee':p.provisional?'Профиль предварительный':'Профиль не определён'));if(p.note)tile.append(el('small',p.note))};const b=el('button','Подробнее','detail-btn');b.onclick=()=>openDetail(d.id);tile.append(b);return tile}

let edgeList=[],edgeListEpoch=0;
function projectEdge(rows){
 const items=new Map();
 for(const r of rows){
  if(!r||!r.site||!r.node||!r.mac)continue;
  const mac=r.mac.toUpperCase(),key='edge:'+r.site+':'+mac;
  const info=r.identity||{},name=info.hint||r.name||r.model||mac;
  const raw={...r,source_key:key};
  items.set(key,{type:'edge',raw,name,location:'Edge · '+r.site,model:r.model||info.network_vendor||r.vendor||'',category:r.protocol||'',searchId:[mac,r.ip,r.node,r.site,r.vendor,info.network_vendor].join(' '),online:false,status:'В реестре Edge'});
 }
 return [...items.values()]
}
async function refreshEdgeList(){
 const who=activeUser,seq=++edgeListEpoch;
 if(!isAdmin()){edgeList=[];return true}
 try{
  const data=await api('edge/discovery',{action:'all'});
  if(seq!==edgeListEpoch||who!==activeUser||!isAdmin())return true;
  if(data.state==='missing'){edgeList=[];return true}
  if(data.state!=='saved'||!Array.isArray(data.devices))return false;
  edgeList=projectEdge(data.devices);return true
 }catch(e){return false}
}
function openEdgeInfo(d){
 if(!isAdmin())return;
 const r=d.raw,body=$('edgeInfoBody');body.replaceChildren(el('h2',d.name));
 for(const [key,value] of [['Объект',r.site],['Узел',r.node],['Имя в сети',r.name],['IP',r.ip],['MAC',r.mac],['Источник',r.protocol?.toUpperCase()],['Сетевой модуль',r.identity?.network_vendor||r.vendor],['Модель',r.model],['Снимок',r.seen?new Date(r.seen*1000).toLocaleString('ru-RU'):'']])if(value)body.append(el('p',key+' · '+value));
 const did=r.route_approved===true&&/^[A-Za-z0-9_-]{1,128}$/.test(r.native_device_id||'')?r.native_device_id:'';
 if(did){
  const who=activeUser,known=deviceData.find(x=>x.id===did);
  body.append(el('small','Адресный маршрут Tuya через Edge разрешён. Показания и управление доступны только после аутентифицированной проверки драйвером и выдачи обычных прав.'));
  const b=el('button',known?'Открыть устройство':'Подключить Tuya Wi-Fi');b.onclick=()=>{if(!isAdmin()||who!==activeUser)return;$('edgeInfo').close();const current=deviceData.find(x=>x.id===did);if(current)openDetail(did);else openEdit({id:did,name:d.name,address:r.ip,version:''})};body.append(b)
 }else body.append(el('small','Это запись DHCP/ARP. Сначала подтвердите протокол устройства и разрешите адресный маршрут Edge; управление до проверки не доступно.'));
 $('edgeInfo').showModal()
}
function combinedInventory(){
 const direct=deviceData.map(d=>({type:d.profile?.kind==='gateway'?'gateway':'wifi',name:d.display_name||d.name,location:d.display_location||'',model:d.model||'',category:d.category||'',searchId:d.id,raw:d,online:!!(d.profile?.fresh||(d.profile?.kind==='gateway'&&gatewayFresh(d.gateway_status))),status:state(d)}));
 const children=zigbeeData.nodes.map(n=>{const g=zigbeeData.gateways.find(x=>x.id===n.gateway_id)||n.gateway_status,fresh=gatewayFresh(g);return {type:'zigbee',name:n.display_name||n.name||'Узел '+n.cid,location:n.display_location||'',model:n.model||'',category:n.category||'',searchId:n.cid,raw:n,gateway:g,online:!!(fresh&&n.online===1),status:n.online===null?'Статус неизвестен':(fresh?'':'Последний статус: ')+(n.online===1?'В сети по данным хаба':'Не в сети по данным хаба')}});
 const cloud=yandexData.devices.filter(n=>n.visible===true).map(n=>({type:'yandex',name:n.display_name||n.name,location:n.display_location||n.room||'',model:n.device_info?.model||yandexDeviceType(n),category:n.type,searchId:n.id,raw:n,online:isYandexStation(n)&&yandexData.cache_fresh===true&&n.state==='online',status:isYandexStation(n)?stationStatus(n):'Облачные данные'}));
 const nativeEdge=isAdmin()?edgeList.filter(d=>d.raw.route_approved===true&&direct.some(x=>x.raw.id===d.raw.native_device_id)):[];
 for(const d of direct){const match=nativeEdge.find(x=>x.raw.native_device_id===d.raw.id);if(match){d.edge=match.raw.site;d.searchId+=" "+match.searchId}}
 const rank=new Map(savedOrder.order.map((k,i)=>[k,i]));return [...direct,...children,...cloud,...(isAdmin()?edgeList.filter(x=>!nativeEdge.includes(x)):[])].sort((a,b)=>(rank.get(orderKey(a))??Infinity)-(rank.get(orderKey(b))??Infinity)||a.name.localeCompare(b.name,'ru')||orderKey(a).localeCompare(orderKey(b)));
}
const metricNames={volume:['Громкость',' %'],mute:['Без звука',''],motion:['Движение',''],noise:['Шум',''],zigbee_coordinator:['Zigbee-координатор',''],smoke:['Дым',''],water_leak:['Протечка',''],voice_activity:['Голосовая активность',''],color_setting:['Цвет освещения',''],dishwashing:['Режим мойки',''],on_off:['Питание',''],zigbee_node:['Zigbee-узел',''],assistant_response_style:['Стиль ответа Алисы',''],kids_pro:['Детский режим',''],screen_brightness:['Яркость экрана',''],custom_spotter:['Фраза активации',''],motion_setting:['Настройки движения',''],temperature:['Температура',' °C'],humidity:['Влажность',' %'],battery_level:['Заряд',' %'],brightness:['Яркость',' %'],on:['Включено',''],open:['Открыто',''],pause:['Пауза',''],controls_locked:['Блокировка',''],temperature_k:['Цветовая температура',' K'],signal_level:['Уровень сигнала',''],work_speed:['Скорость','']};
const unitNames={'unit.percent':' %','unit.temperature.celsius':' °C','unit.temperature.kelvin':' K','unit.pressure.pascal':' Па','unit.pressure.mmhg':' мм рт. ст.','unit.watt':' Вт','unit.volt':' В','unit.ampere':' А','unit.kilowatt_hour':' кВт·ч','unit.illumination.lux':' лк','unit.density.mcg_m3':' мкг/м³','unit.ppm':' ppm'};
const stateNames={detected:'Обнаружено',not_detected:'Не обнаружено',high:'Высокий',normal:'Нормальный',low:'Низкий',open:'Открыто',closed:'Закрыто',empty:'Пусто',full:'Полный',leak:'Протечка',dry:'Сухо',intensive:'Интенсивный',eco:'Экономичный',quiet:'Тихий',auto_60:'Авто 60°'};
const signalNames={excellent:'Отличный',ok:'Хороший',weak:'Слабый',bad:'Плохой',unknown:'Неизвестно'};
function displayValue(value){if(value===null||value===undefined)return 'Нет данных';if(typeof value==='boolean')return value?'Да':'Нет';if(typeof value==='object')return 'Составной параметр';return Object.prototype.hasOwnProperty.call(stateNames,value)?stateNames[value]:String(value)}
function signalQuality(v){const q=v?.signal_quality;if(!q||typeof q!=='object')return 'Нет данных';return Object.prototype.hasOwnProperty.call(signalNames,q.status)?signalNames[q.status]:'Неизвестно'}
function isSmoke(n){return n?.type==='devices.types.sensor.smoke'||/датчик\s+дыма/i.test(n?.name||'')}
function valueText(v,n){
 const instance=v.instance,m=Object.prototype.hasOwnProperty.call(metricNames,instance)?metricNames[instance]:[instance||v.type,''];
 if(instance==='open'&&isSmoke(n))return ['Параметр open (не определён)',displayValue(v.value)+(typeof v.value==='number'&&v.unit==='unit.percent'?' %':'')];
 if(instance==='zigbee_node')return ['Качество связи',signalQuality(v.value)];
 if(instance==='motion_setting'&&typeof v.value==='object'&&v.value!==null)return ['Последнее событие движения',displayValue(v.value.last_event)];
 if(instance==='on'&&typeof v.value==='boolean')return ['Питание',v.value?'Включено':'Выключено'];
 return [m[0],displayValue(v.value)+(typeof v.value==='number'?(unitNames[v.unit]??(v.unit?' '+v.unit:m[1])):'')]
}
function metricRows(n){
 const order=['temperature','humidity','battery_level','signal_level','smoke','water_leak','on','brightness','temperature_k','open','motion_setting','zigbee_node'];
 const values=(n.values||[]).filter(v=>v.value!==null&&v.value!==undefined&&(typeof v.value!=='object'||['zigbee_node','motion_setting'].includes(v.instance)));
 return values.sort((a,b)=>(order.indexOf(a.instance)<0?99:order.indexOf(a.instance))-(order.indexOf(b.instance)<0?99:order.indexOf(b.instance))).map(v=>({instance:v.instance,type:v.type,pair:valueText(v,n)}))
}
function smokeUnverified(n){return isSmoke(n)&&!(n.values||[]).some(v=>v.instance==='smoke'&&v.type==='devices.properties.event'&&['detected','not_detected'].includes(v.value))}
function appendMetrics(target,n){
 const grid=el('div',undefined,'metrics');
 for(const {instance,pair:[label,value]} of metricRows(n)){const m=el('div',undefined,'metric');m.append(el('small',label),el('strong',value));grid.append(m)}
 if(grid.children.length)target.append(grid);
}
function cloudAgeText(){const ts=Date.parse(yandexData.checked_at||'');if(!Number.isFinite(ts))return 'Нет синхронизации';const age=Math.max(0,Date.now()-ts);return age>300000?'Кэш устарел · '+Math.floor(age/60000)+' мин. назад':'Получено '+Math.floor(age/60000)+' мин. назад'}
function renderYandexAuto(){const a=yandexData.sync||{},when=a.next_attempt?formatStamp(a.next_attempt,{timeStyle:'short'}):'—';$('yandexAutoStatus').textContent='Автообновление каждые 2 мин. · '+cloudAgeText()+' · '+(a.result==='disabled'?'отключено':a.result==='syncing'?'выполняется':a.result==='error'?'ошибка: '+a.error:a.result==='ok'?'последний запрос успешен':'ожидание')+' · следующий запрос: '+when}
function yandexCard(d){
 const n=d.raw,t=el('article',undefined,'device-card yandex-card'),top=el('div',undefined,'top'),head=el('div');
 head.append(artworkHeading(d,d.name),el('small',d.model));top.append(head,el('span','Яндекс · облако','transport-label'));
 t.append(top,el('small',cloudAgeText()+' · доступность не проверена'));
 appendMetrics(t,n);
 if(smokeUnverified(n))t.append(el('small','Состояние дыма не передано','sensor-notice'));
 if(!metricRows(n).length)t.append(el('small','Нет простых показаний. Функции в подробностях.'));
 if(Array.isArray(n.functions))t.append(el('small','Функций и свойств: '+n.functions.length));
 const b=el('button','Подробнее','detail-btn');b.onclick=()=>openYandexDevice(n);t.append(b);return t
}
function functionDetails(f,n){
 const p=f.parameters||{},st=f.state||{},instance=st.instance||p.instance||f.type.split('.').at(-1),[label,value]=valueText({instance,type:f.type,value:st.value,unit:p.unit},n);
 const t=el('div',undefined,'function-entry'),head=el('div',undefined,'function-head');head.append(el('strong',label),el('span',f.kind==='properties'?'Свойство':'Умение','transport-label'));t.append(head,el('small',f.type));
 t.append(el('p',value));
 if(instance==='zigbee_node'&&st.value?.signal_quality){const q=st.value.signal_quality;if(q.status!=='unknown'){if(typeof q.rssi==='number')t.append(el('small','RSSI: '+q.rssi+' дБм'));if(typeof q.lqi==='number')t.append(el('small','LQI: '+q.lqi));}if(typeof st.value.channel==='number')t.append(el('small','Канал: '+st.value.channel));}
 if(instance==='motion_setting'&&st.value?.last_event)t.append(el('small','Это событие движения, не обнаружение дыма.'));
 if(instance==='open'&&isSmoke(n))t.append(el('small','Назначение параметра не подтверждено. Не считать зарядом или показателем дыма.'));
 if(instance==='screen_brightness'){if(typeof st.brightness_level==='number')t.append(el('small','Уровень яркости: '+st.brightness_level));if(typeof st.brightness_auto_mode_enabled==='boolean')t.append(el('small','Автояркость: '+displayValue(st.brightness_auto_mode_enabled)))}
 if(instance==='kids_pro'){for(const [key,label] of [['kids_search_enabled','Детский поиск'],['kids_content_enabled','Детский контент']])if(typeof st[key]==='boolean')t.append(el('small',label+': '+displayValue(st[key])))}
 if(instance==='assistant_response_style'&&typeof st.response_style==='string')t.append(el('small','Стиль: '+(st.response_style==='default'?'Обычный':st.response_style)));
 if(Array.isArray(p.color_scene?.scenes))t.append(el('small','Световые сцены: '+p.color_scene.scenes.map(x=>x.name||x.id).join(', ')));

 const options=[...(Array.isArray(p.modes)?p.modes:[]),...(Array.isArray(p.events)?p.events:[])].map(x=>displayValue(x?.value??x));if(options.length)t.append(el('small','Варианты: '+options.join(', ')));
 if(p.range&&typeof p.range==='object')t.append(el('small','Диапазон: '+[p.range.min,p.range.max].map(x=>x??'—').join(' — ')+(p.range.precision!==undefined?' · шаг '+p.range.precision:'')+(unitNames[p.unit]||'')));
 t.append(el('small',(f.retrievable===true?'Чтение поддерживается':f.retrievable===false?'Прямое чтение не заявлено':'Чтение не уточнено')+' · '+(f.reportable===true?'Уведомления поддерживаются':f.reportable===false?'Уведомления не заявлены':'Уведомления не уточнены')));
 if(typeof f.last_updated==='number'&&f.last_updated>0)t.append(el('small','Обновление источника: '+formatStamp(f.last_updated)));
 const details=el('details'),summary=el('summary','Технические параметры');details.append(summary,el('pre',JSON.stringify({parameters:p,state:f.state},null,2)));t.append(details);return t
}
function openYandexDevice(n){detailSettings($('yandexSettings'),deviceDescriptor(n,'yandex'));$('yandexDeviceTitle').textContent=n.display_name||n.name;$('yandexDeviceMeta').textContent=[n.display_location||n.room,yandexDeviceType(n),n.device_info?.manufacturer,n.device_info?.model].filter(Boolean).join(' · ');$('yandexDeviceTimestamp').textContent='Последний импорт: '+(yandexData.checked_at||'—');const box=$('yandexDeviceValues');box.replaceChildren();for(const {pair:[label,value]} of metricRows(n)){const m=el('div');m.append(el('small',label),el('strong',value));box.append(m)}if(!metricRows(n).length)box.append(el('p','Нет простых показаний'));if(smokeUnverified(n))box.append(el('p','Состояние дыма не передано','sensor-notice'));const functions=$('yandexFunctions');functions.replaceChildren();for(const f of n.functions||[])functions.append(functionDetails(f,n));if(!n.functions?.length)functions.append(el('p',Array.isArray(n.functions)?'API не объявляет функции для этого устройства.':'Нажмите «Синхронизировать» во вкладке Яндекс для обновления описания функций.'));$('yandexControlBox').replaceChildren();yandexControlEpoch++;if(activeUser?.owner===true&&n.visible){button($('yandexControlBox'),'Проверить функции управления',()=>run(()=>yandexControlLoad(n)));}$('yandexDeviceDialog').showModal()}

let yandexControlEpoch=0,yandexControlBusy=false,yandexAuthBusy=false;
async function yandexAuthorize(finish){
 if(yandexAuthBusy||activeUser?.owner!==true)return;
 yandexAuthBusy=true;const account=activeUser.username;
 $('yandexAuthorizeStart').disabled=$('yandexAuthorizeFinish').disabled=true;
 try{
  const r=await api('yandex/authorize/'+(finish?'finish':'start'),{});
  if(activeUser?.username!==account)return;
  if(finish){$('yandexAuthorizeMessage').textContent=r.pending?'Сначала подтвердите код на сайте Яндекса.':r.control_scope?'Доступ к управлению подтверждён.':'Яндекс выдал только чтение.';if(!r.pending){$('yandexAuthorizeLink').hidden=true;await loadYandexAccount()}}
  else{$('yandexAuthorizeMessage').textContent='Код: '+r.user_code+'. Откройте Яндекс, подтвердите доступ и нажмите «Завершить авторизацию».';$('yandexAuthorizeLink').href=['https://oauth.yandex.ru/device','https://ya.ru/device'].includes(r.verification_url)?r.verification_url:'https://oauth.yandex.ru/device';$('yandexAuthorizeLink').hidden=false}
 }catch(e){$('yandexAuthorizeMessage').textContent=e.message}
 finally{yandexAuthBusy=false;$('yandexAuthorizeStart').disabled=$('yandexAuthorizeFinish').disabled=false}
}
$('yandexAuthorizeStart').onclick=()=>yandexAuthorize(false);
$('yandexAuthorizeFinish').onclick=()=>yandexAuthorize(true);
async function yandexControlLoad(n){
 if(yandexControlBusy||activeUser?.owner!==true||!n.visible)return;
 const epoch=++yandexControlEpoch,account=activeUser.username,box=$('yandexControlBox');
 yandexControlBusy=true;box.replaceChildren(el('p','Получаем текущее состояние…'));
 const valid=()=>epoch===yandexControlEpoch&&activeUser?.username===account&&$('yandexDeviceDialog').open;
 try{
  const r=await api('yandex/device',{id:n.id});if(!valid())return;
  box.replaceChildren(el('p',r.online?'● На связи':'Нет ответа устройства'));
  if(!r.controls?.length){box.append(el('p',isYandexStation(n)?'Официальный API не объявляет подтверждаемых команд для этой станции. Музыка, громкость и голосовые команды требуют отдельно авторизованного локального медиаканала.':'API не объявляет поддерживаемые команды.'));return}
  if(!r.control_scope){box.append(el('p','Подтвердите iot:control во вкладке Яндекс.'));return}
  const permit=el('button',r.allowed?'Запретить управление':'Разрешить управление');
  permit.onclick=async()=>{if(yandexControlBusy||!valid()||!confirm((r.allowed?'Запретить':'Разрешить')+' управление устройством «'+n.name+'»?'))return;yandexControlBusy=true;try{await api('yandex/permit',{id:n.id,enabled:!r.allowed});}catch(e){msg(e.message)}finally{yandexControlBusy=false;if(valid())await yandexControlLoad(n)}};
  box.append(permit);if(!r.allowed||!r.online)return;
  const names={on:'Питание',brightness:'Яркость',volume:'Громкость',pause:'Пауза',mute:'Без звука'};
  for(const c of r.controls){const row=el('div',undefined,'energy-toolbar');row.append(el('span',(names[c.instance]||c.instance)+': '+(typeof c.value==='boolean'?(c.value?'вкл':'выкл'):c.value)));
   let input=null;if(typeof c.value==='number'){input=el('input');input.type='number';input.min=c.min;input.max=c.max;input.step=c.step;input.value=c.value;row.append(input)}
   const send=el('button',typeof c.value==='boolean'?(c.value?'Выключить':'Включить'):'Применить');
   send.onclick=async()=>{if(yandexControlBusy||!valid())return;const value=input?Number(input.value):!c.value;if(input&&(!input.value.trim()||!input.checkValidity()||!Number.isFinite(value))||value===c.value)return;if(!confirm('Изменить '+(names[c.instance]||c.instance)+' устройства «'+n.name+'»?'))return;yandexControlBusy=true;try{const result=await api('yandex/action',{id:n.id,instance:c.instance,expected:c.value,value});msg(result.confirmed?'Состояние подтверждено Яндексом':'Результат не подтверждён; не повторяйте команду автоматически.')}catch(e){msg(e.message)}finally{yandexControlBusy=false;if(valid())await yandexControlLoad(n)}};
   row.append(send);box.append(row);
  }
 }catch(e){if(valid())box.replaceChildren(el('p',e.message),(()=>{const b=el('button','Повторить проверку');b.onclick=()=>run(()=>yandexControlLoad(n));return b})())}
 finally{yandexControlBusy=false}
}

$('closeYandexDevice').onclick=()=>{yandexControlEpoch++;$('yandexDeviceDialog').close()};
function transportName(d){if(d.type==='edge')return 'Edge';const name=d.type==='zigbee'?'Zigbee':d.type==='gateway'?'Шлюз':d.type==='yandex'?'Яндекс':'Wi-Fi';return d.edge?'Edge · '+name:name}

function currentDevice(d){
 const key=orderKey(d);return combinedInventory().find(x=>orderKey(x)===key)||d
}
// Local product-style renders; embedded to keep the signed HTML package self-contained.
const devicePictures=Object.freeze({"station":"UklGRk4EAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAQUxQSC4BAAABkGNr27FXX2x2SWnMwlZl27VtmxNgaZT/SmUnZxKxXr/t8z3HWisiJsD4Y9EpLKG8vn1gbm6gvb48IdQJlWtE8/691uT945MqRT8/3onW9/vN4a4o3HJ2OP/UoB+cb2e7muU7RYnUJkpCJ33McJxgRJtO2JgDmP8N0SjJlR9QyDPTSNlTEIjtF67R8htbiDSqEbMUiE2JSW5CnGvU5xAHuCwQa7hWIRZxLf6PaIRhYkMQhZ+YPgshvHF5QxhtHA9vMUDrbgUWcVMLU9N5JBUGpQ47q2E8ijqWHrh54nGpo8gDxrDyy2hdf5XCDCFf11vT/awMeFv/6J5DqhgMU/SwJ9rf1jDfK3nI8qi0oIwLrQVnVGj1aBlK8jIw2wfGlNS3DczNDbTVl8QE2hs/rVZQOCD6AgAAMBEAnQEqQABAAD5RHo1Eo6GhFAwHVDgFBLEAZoH643kAHS38wH63ev/6AP/V6gHSLc+p+0fwTfuH+1XtJNHDXA3gjHmHAeAMY80HPT/AZQDmU276ASw73U5VR5ogOD489CpRqSW9ZU6vq7mnro0iVaZ0ifnxhReoPD+ekFkPcfIAxh8blYcaPeHIBu8jyxiUbgAA/v+YCP/9f/dASsJ//jYIX5ANaaUzbuHw2ZOSH+X/+xnNx5Is3E2c1pKX6Sla/a6u+iQID99ngMdEMhjtUpSI2nCSlO/B9GTxbkv1rtzhvebcfxgfW37jJZTsjX1B0n3Mn+vXl9y2ppOCJOYX7pHoaGQGAnL/u2W3bPuhNYtR1E/iIKo2d0c9HC03dWGzk9RqooFmL8Lnzv6HDusWmh07xlbLJPHttUm2XeA4KVU232ltBL0eRj3SRdexTWvy6+cRPZc8rGHYRegFpfSJFYMgvxHvjC4o/yp+OkUboV9JqZXwXxrAL4kqu/Jjsx/wpH4bittS0d+1V4RZdvLkvlB9AselddOOfLlSPaB7pwqd+164ypRJ/oRE9MFzE7H7+f8LvHu6Uc3yz7UQ2E6Uk+VghpSHmiwUOtzPoUX4umDoeFXQCz/Jp8IObM+oLr08of59MGpHcfQ1yWxiU+b7+fd0KeSTcbdvXBFtvTR1gz2X/Ak0yet9etq37WWAyD/4a0zap2KZjx6BVX0nDj9vqkgY3IjXC3AWSCkbJX4Fys5ZqpgYmJJuN2BjDA6qcdfYX6h9sH7CIkiACOlHopR4WTHaGLja7VK3H+DMR0+Y6xVL1U877gZR9y7ozgwWz6q7KJMRu9VdU3niA/stNtvrqebamoKyLG7AglLsr+fAvWHXPwjjOgqrHJ5xs4uwPnX5BYY0HjCSuy796i+MQOMDciubvGebiryH+fNvGTcNCm2zJH2kq0vlJJoE7/6gPHgEfQNUTqQPMNVNSw/V7i6wzwPnnBow8/Kzvygv5Vos4mRyvoCcql8IAAAA","smoke":"UklGRoYBAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAVlA4TGcBAAAvP8APEDegJgAShgj0LwXOBr7mIROwWH/NXC4JBBBBUdtGTPnzWwBuUbjf/AeA/72VLckRIeoBcmzbbRs4NMDBqAFo6DXJT+8V0IACGnBg/zUA/7/34biN6D8DSTIYzVKLy/ER4X/RJE0diNFTx3Somt1DXeniyZtdMdXE4cq+kMgY5Ik7N+59Vt1hkKm6x2hvnxlqHb0oRdui3tb7lBIohdOyRaSIZq6pgy6w55EMizlPAHBrPgQSNWjN3XCRNBrG5dbOZBDApQzl9Vo017KU3aVwxsbb1kgdbNtLF9W37fv50jG57/s06s3SmMh9P4h97OzBz+cvw/PcKdH53ohljc73TnLQWt3v7bMhC3/v9RJEdH03glij67uTbDlkId+t6XMA+P4bDdB6/ju1R1RzOORQzeG1R1aD5zMhi+A8Mw4qcLae2Qr/+1k5tSxG56zcE6si22QjJDVzhCP5CBKcYnXHMPwpCgA=","water":"UklGRhQBAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAVlA4TPUAAAAvP8APEC+gmJEkaPxhhmGIrv2uiGIAaKD8YbIJod+xIRAEkAQQxbqz7DXG/AcA/78lzTGYAuwEcCs2ApMBhD1ByAA2RwZwuQH60v7DRJXkvj8j+j8B8o84ES1BsuUmukaB1IQmFzLoGUWLTWh6IdFzmoAWrhaZvUJRNE5t1kBLVishx9faJM+Q5PhK+4En6I6vsz3W8cNRtT/iV2Fw/FS3p6/G66Ed0LLb9YyS3ijb9LVMvVEwu7cd9SEFuknqkXhIULFaaPYCSAy5lRD0FFpiIrMg2YkeAiQPvBncNwNagUyzu2N2l1qzizyaXX4pzybus8lPCgA=","wall_switch":"UklGRhgBAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAVlA4TPoAAAAvP8APEC+gkG0EaP56R3EAH4paAAiY/K1iSCKC9akJQIAx+ocTw02A+Q8A/ycjhV2lwU1s23HjwgTueD4BOQQSEcgiAr94/MFIVl7WOqL/E7D8x828HjX7Orq2Yr63UTu5SltHxX4fXE++0iaqcZ+7OOpc3Xi+7jOXivFcpzYH/0lKekmqf0EqAMmnoFe4UgxTLgUgQOHiIE0ZR+gzxESGLRDxiuz0CoHI+FUZHZ1wZQDChUCQQYYrSEkgVwqkIIUJBb3ClgpAwkaq5wWkJF4y/19Ux3mq1M1Q96lLdZap4tifcA+W5ruvo5Otja7NdW/LuNnXg8W1Ln8h","scene2":"UklGRtAAAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAVlA4TLEAAAAvP8APEC+gIAAZhv452V8esgCTCczfKJXeADrUBEDCcNGF3oQbGmL+A8Avu0/aRngCq9i2lWAFtMADCvAKYAW0fxe7552H8xXRf0Vu2zZy3X1b/oNzH6o6WUZGMnASysJlNSoBIoTUgGppcYOZRaWQbrESNaTLEFHIKAN6BRguS5mxaE1Sap3x0AN+y2XOxcq9sXzv8L3FQJ0AK9P/57vhc4GGzx0+t+jco3OTz93LyAEA","scene3":"UklGRs4AAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAVlA4TLAAAAAvP8APEC+gIAAZhv452V8esgCTCczfKJXeADrUBEDCcNGF3oQbGmL+A8Avu0/aRngCq8i2m9AMVANJMEAM0AxU/17qzQ0dfiL6z8Bt20Zy093ePv/BuQ4VzbaMAskgknBbOM2BUoAIISWgmEpcYMZNpZBmCrGpLp2aiGwbYUArFuRyVRijNUmuteSx1eCnWNnI8nPBzxUDdQCsdP9/7xXvCzS87/C+Rfse7Zu8755GDg==","breaker":"UklGRj4DAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAQUxQSKsAAAARX6C2jSQ1dznDM8UfEQH28Pstp2WH21rb1uTHpXLXirSMkCWgdx3AreMfAHfqtPi/X768OF1E/yeAfZOJ4ojzZqPUaDRKGaMG2ZtQHdbgLNSHNLgQwk8XgnVgio52RY0FKCFAjgtqKFBHWp0RrzQbzA4zwfQww99DD5NgK5ii+zJOMPmKYjKpw8gXipF2oOhhhmdTdCAlyeh7dV6mYSqdLpUaDc7ni4XEvkgAVlA4IGwCAABQDQCdASpAAEAAPtVeqVCoJKOiphVbEQAaiWkAEWE9NYyxX93PJkH63Lc1uFVR0r3xg8ayfNAlvg4prNi5jPj/bIGsCfMrblryrEBMhDMcCrC0/ihHZ4URxqrKwu9gt5ZYJDtdn2qy79vMS6ncWSPhfJdAAP79UUX/73zn52qUOsZvFXnX5AfSrTTZU1OOX8+WTPoWI47ICS4nvszOSmQO16VCFKwpRifNSuvYn2CsaNXWWMZJi7OJ3ZGWcpsQcMQX4Ltra/h353wduyVdBUb8aKLv72uLmjQQ/7wm9VSEoAXffS79xJ2lIxTw4mMz89DSFIkTj5PBR7bo2t22oI4H0PueI2irMSfUNW9mVYtERMFDRIVvcl3lcI2V7WSXWiSZkTvQTopiMFb1LednJp9pECT6wPSnWOaKWgoVRnlZiz+m/C0729ThSWLSzBdf3DMnoNgAntQb3NvW6PmIJZxl6HKzHai0updvrGZ5tNqHTqi7YJ6JseORTGDOfJ4uGoAAAAxdHQ+ut5WxSLp34Xpxqn9zrn5/fLYSSCYhUlAJ6Q59CRKxUn3ixEeSHQXim+bVEkpLcWJHRyeu9aCYxN8OcsA9coBceIjgOtL3dDL+NJY0M5H49EAvvM0YrFbLQ6T9ql+c/7rw7M5hKmVK5IxKe3Q6KxkkCWwRz7f0HDnE6fnyTNb2Z78G0N4+GvX5RuANAq6mcpHzobX42JWJ46oES2CztMku6ZUhogz3LPQ8gDohRGH2Z54CEGge1jQnycWOZtSpnqcv0zACABx3+ZnoN4YpKLOOf8cmLfuABmxgl6rhb+pNun+JxnwIAA==","camera":"UklGRpIDAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAQUxQSBIBAAARX6CgbRs2NwiT/t8iIsAEk77UgwFl27blyft+MmnfFknuDo3k8hccojvNyfqRl3BLc3n+HnvuG68R/Z8A888MRseSnxHsl0Xelx1a8CQfHrisR6m6Zjlnomyj9FY07y4jK+pBQm1F926xGwFjWAGZhWoFfbfIKSQ+ksHiSAHrQMpYyupqhejrhhhR3RIjpttmxL/W6aeFjNinRXSnDE+3xLC6IcK50dcSZgFTxmqQAhZBMphFQujAoEtQB9QLxSBTQXwogKYsEDwLPANsC9HRhQxPd8vwdWlGRJf5DlFd9jvEvl1Ul2FEdCHD0fUS1gyYx6LIUBmZNvBQJfVWpSKrjYbYZxP1AwMDAw3JujHH/KEBVlA4IFoCAACQDgCdASpAAEAAPtVap1CoJCMiqBQMAQAaiWkAFcAdp+PeVByR8qLoD5jH7Msday7Ix4qm3AhjTML6VgWAC8TgDtNfDPkizSKv6DWHe9UTcZuW4uHiKSxfoIyr9xw4E5mtW5Js2gY3kxUXkQ5fCKchyOVdqTe/cNq0uEW5AAD+3y9H9uaL0xOR8hOfW8dTMxyQHFcdlTyeUgEOe8G0ebpIU0QNLlY3x3/LcHiWEL+GObitqRWXyPTr6TgGyvpTQiEzq/v0rqulo+8HfEu6doppSqM8TebeZUJ5Dmn/MxUevwZ5Hp22HxRNprL4/t3Ze7WokT0j6H8Q8611oJP5eUv06XOiH8X4+yRE5VLoqRh3VlvD0N/Ccy8Yxpt3VYjxX5EiGhF8mQiaJ8qAUJCAg9Qgok25FNIpjZu5y8EYIb4bbG/AmiA+KkfE0CGWaRa+J8KHci6vI9+/w60C6UV/ob1Euzdjb7KUgQo0rYerQcVNe6kPqtUQx9LkkqH3U/s5srV2O7vTtN8KP9HesqMSiTvvtA4BrGct5eZG/r9Ioa4R0ht9ULJzN6+Wu0c4rEIzVE9CFike2jpxrwQXJFst2GR0gzCbirDRj0KxNPpPNmNlitFw4rEVwVhLsgeB6BoeF7lUzLr78GM4A9QNO+rt6XPkcfGLxMsb7BF8U9j0UJjmt6tHm4dTX340RHQctVJtBL6HBIv3VVUAq7y6/0UBp15hXzhrlo2rv+EWyyoCAirvcNMKimlKwtJkm1ZAAAWKYWGOvOFQo+Np4M0TtmqnASHXnhmYeX3002QAAA==","climate":"UklGRk4DAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAQUxQSMMAAAARX6CobSM2VgL99faIiEAWZ9xln4Cybdvy5Jlvbd/iqlZf9uTa3Y3m7g7JfgLfF3Hev8f3vDdp0CL6PwH0h5jqrfYbUY9iAAXvxc+a+rQ2yLqkKl9CUgtIlL+FvIX3KYAT1p6AmjmvGDfnC5NjBAX2klEGaYwVkDDo3aGMS5/p38+ot4cy6DVBGuknQJsMJyjHoE+Mg/OCMXGakAmxPxE23gpgQpKH3zKbRhkK9U6fvxkjI0GVcKZ3+qSqF3H6VadCSzUAVlA4IGQCAAAQDgCdASpAAEAAPtVmrFEoJSQ/ogsz8BqJaQDTLEK/5n+AEDFWuZqyu1unTM1bfwFCVn6mGAtHxFy2rRt4FtHDAshtOacwocbjmgjDDrfhFwp/8oCC5kOVQRwZDmuDYrnj4Wy0uAERwM3NQQr9Ss0sUIp/IpKsvGgAAPs14lYRYuqLAKIfJ7GaTO0RKFTR0nYmCEogPGAqRjzK/wNeijYfRf7ZId7nCDzhCAlQa93Cl/oHATGi0CaTOmX9riKGxPvg27nwBTxekswrDZAAjzuZGhHFDWTK+LhLlWvpMjXpaUnPTv6HdtpW7tAgdgnu/c/s/3HiPifrlWvY1gpExO1mRweavW0708N/OEXdF4xNEtHsG+XTnzMWkv5uinU0gxpu2nqOgQL9O33ob8dw1AWh/eIsNENmY0VZtwkgx06Uw83E15/gF/WZfD0RDJsLS7X3oFzhqOzfagMhnd0IeEF8Nk7QPcDbbYdq7rIZoV5ehYG1cK5TyxW4W+zvcSOyYywh0ubWZJcBXhVA6ZOAlwJmnXyQdBroJ6kcbYVvvzyd38jvYsviP6EZ5LPWRsv7D6Cd7vYy4xvW0FFvf6ppPygEV4pWh1KWziBpS1bd9/+lCPd9D8LkJhMQFWE8nNKevMB+8C1SrlZu2wpBeoUf3AktwNwGCBTpi02gCeIEI45pjOppIW70AadGW3RiWMVCvrRlTlHf/DlrsSrfZ+ESYMKsTYkfkTfV1/TGs+90SpZWr4fom2OEPZ3LZ8svlxNpHvDs14Z0/TrB+O3ml+/LhJN1Nqw2IQrb8fDimq60OKH9xAAxAAA=","door":"UklGRkgCAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAQUxQSLsAAAARX6CojRQ4thpO4EdEBHrr2yV/ANXaplXV4NB2prm7Q3KvNE+aSOyK3ACd5FrlyNwezD+nsU6K6P8EwCcxN5VluW/lW+LrJNcC32t4ekhs8nxTUMkxQbKO404zcvzQPAxBpNdBUoj0RDKXq1NgJtD8QrwpaSuBl9o/M/z709NmHFpaj0NByzCkgS79ktZ7xJFCAJ6kptSwgvCGZATOIEnFAndCGniDP2/GCibInH4R8VZWAL/JHIko4eMIAFZQOCBmAQAAsAoAnQEqQABAAD7NVKRMJ6SjojH1XbDwGYlpAAUVHuARAFeIkxa2J6XJ1c10Tw8ZVTIBFp395j9dLYRtoB1aDOq8AP29fVZ4J97/NHpNbmjrO0lgB/lA/UX/Q3w/AAD+/EPc/9AKFm1v+g1+bjAhhYHPvmZ5nqtaIkXbewT4N9/e0ArStKNmlaTtfzQkIDD2Vw5wAWAI7kme7JfGBp72IcSZqsQUC6t99wteCv/htTlOdKwkgMtwOV5FDJLHuaxYRFcWsYVwmHa8g9uQiCIVoOTz0sJ33rocN1igy/iwUWtEBC52s3LgRrPJ/7BLE+9SYnIuDnZ2dYtxOyugFJljr0nxhsHH38xvzrKd6Vik49KT13bGmReP5lHRvoO7fr8YBuc513RF/RIDK/3vUOtznvfPmrhgBw96fERtZY76WHVOv20Nq9Z4awd0CxXDLbdpKCNAdozGmHFEa6lx+LKrUSw7bmQAAA==","garage":"UklGRqQDAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAQUxQSMoAAAARX6CgbSQUvwNmiIiAWMWc+aEBHNu2ljUPh861hAnoABxql7j27vancndPSqSOftPL975LFaki+j8B9HtoT1dziXDI4UAVW+Lbbufudmepplea+RKK916FEaHeNbLsHwDRz9IE1MB5xdgY9i9MPyMpsPuMKVBXJ9NAQi87QRlkLyjj/7ETlKFnepkG6upkI6B9kkdA/Qz6xAQ5rxgTR4PsE9f+ifCzaAuwSoqXSvsGFRrfvu1wVgyEdIQykws77Y64K+iolw6Hjn7SVlA4ILQCAACwDgCdASpAAEAAPtVio02oJaMiKhmdEQAaiWcAzoATHAFv6M/Y1u/cPwafo/QA/Stro/mpLjcheFL+HtobDpi9aLhs/xCGMEU/JdLizy1no9ULhSnzMfRQUZrVP3vOPOjY0X2qf1zioahCoyLfQad5dV7MF+jsIVLPuFC9cAAA/r62b30uojd3m0y119zCa9frgSlFlkdBC5yZWWIdUg5eQsvYVAhQLvQ59z18tHkKasV41qegA7Rme/oZAmgr5jAAmWICb2ddCeGNJErHzMMnK5B6N591R7aJlp1yN7C7P8YyU9YbxB1egCAtDe/kxNg9oM2v4fTTh3Reis1kap+bnWszB27d++ifDFeJtZa1zVqk64AXCDEqJpgHPeFhALARtVTFEe3YmhstEJz1oRPvm7IH8p9RPOCiCytMqFQ/VMdAQYe3noQoz5lCh3b+89rFiW/CaXCD00yrEdY9i77gwPR059vvfP/t/rF/36iysOakcC2RqNZ1h1HYldXTYN6MhN5BH2lbafePWRAit04gxc2JZbpaCWngGcZntyPgoV536amEix8B8kdAJoYNJif5KOmvYdtII4cETcosipfTkDhoY0iYtmDl+udUiW7OYL/yh0U+547GMFbzSYnVyKfTLwR7GwNB1zV5n1LDCs5etIcZogNPTHH96Mex10OmPwlO0lWJEOjPOsee9GQzEoTvv3Q8XfE0vL3fJds6uCYq//Ww6WFmi/85ldZUtgAY08JVylSSQpoDs9vQXcTTagTxBwWekv/FxS61wLD7QIxyEzDLlDDSGQm7OCs0tpK3BSjHEj5q0OSWlRz+/q2+65Pn0S1GyMohdPDxWZ2rYLTIOLIP98Ngb4QdevoZ88fesuO9gRFoMV/2vgbBM0r/yHKibbP7uphxD6/0LtD/ggrHWpAAAA==","gateway":"UklGRmIDAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAQUxQSMoAAAARX6CgjSQ1dQaYniEiAtrA3HH+DANU27ZVNyccyZ4+g5k5aTUzKkaX1jVVAVUGx3Dv7/Wdu8ugIvo/AfR7aGtMDKaSfocdFb2Qr1/39vdW0nql4Rep2HcrDAmp3DewbM8SWGC1JVTPecJYGR6JDTCWQBuMA1CfcQOSOq1blF7rDmX4P3T7Vem0jkB90t4FbTCqoADDJjBWBj1iDJw2ZJa4HoGwsOgQMEt827nSul6BbGOtzpVgTOsJafMmmsutzpXoZehNbXYd/aQBVlA4IHICAABwDgCdASpAAEAAPtVeqFEoJCOiphVbsQAaiWcA0uwLZa0Gpq7W4xMY/WZf1VPV+TQdbX7jCNAppXe+XDmQO15tVpIb8Ft1nbV50aD293lRUQafucJ5cRtIAOdWlv8V/HAsrUStyrGwihN86tQ7HCef6SaKXJLvSQNeUbYAAP78/3z/f/qqI8sreiZt5PjkyDSZhX/uECetBX8eVoz+vi3fsw6PmlN10JIpAHXVOlGn3P+GhQzVzC6uOv3PLc5kG+FuNU/VtRw/OEbvUvsrVw9xmnzDM3l9e7caA57/k40H1PBm4nunWhqwjAg6MUK6bPIB41pUdZYQvJgNEvUo6G+jAVqItyvSETijCcABHS8GLmI4y2NtBvc5ZjrM/qlN8bMO04fp44H9uag4GHYtzzZZXMPbhb1x9m5w/cGQlGu1UEpRRgM4spoxUrh1Fb1Zq8cYzPNNjdEe/vR4jgCut0pSj3FP0tRNAxm75iE3aMLcTqrd2bxW68Z2G/v+fufWXvLPP6RKrinsx8tKsJnADJ2M1jkewMohuZABXwfTB4ot9vuvAo6QlYeZlIF+eg35MTd4txohMl+7UVUqvJXM7JJA/7ibZQ5DJf4DIT0YuDg1dRYSZiV0WTOeEu23xssoDl64YAzL6fTHW1CvEJGfm7DWy1Bzy/66q/2oUIADTyTMKNIEIYTUZlFBZ4XiqRBgoOpVIE1f2Uz5KDlQ21eZasStTSjyjwOil+A4tFVf3TQujo7GaqNeuaM/KhVPjhW1UcvnjdADbdQtrRJ5/KQgusXrgdazPP8sLcx/P/+DCqWecYP+BDngWLunYlMlU/6VHWQAAA==","generic":"UklGRloDAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAQUxQSMcAAAARX6CgbRsWF8TbjYgA/cywJwIc27aWNQ/rXSuHAcAAHAYAnbuTpNIqqdxdKjqr4vINL+t736WKVBH9nwD6PTQmUlG/z2SCxSfi+3x2f7e71k5blOpfQnEeVqgJoIHl+UQMWGcCque8Y9wMj8AWGFXQAeMUNNfIxiChlT2hdP/nHhc2Rmllp6C5RrYCeiB5DFRgGL8wbga9YgycLcgBcY2fCCeLtgEDUrxSOtCqUG7ndsbZ1BLS6I3kV3fvZuI+q6FFmnwa+kkDAFZQOCBsAgAAUA0AnQEqQABAAD7VaqtRKCYjoqQYCkkAGolnANHAC42uZr6vJuVTL/05afp/j/pYAVIj7yXZ9oh3Kpp34GQ004M7023UPhr8vpn4P9giyg6rZkxsrcj42o4+eHzFA8K5Tjgs3eFHvw18VzoZj36t2spaAAD+Raf/5Zrbhoz3P52VmqYW5+sY4Xf1i5VBtZk0dIQcQl3M2ivpzEAuNTiNzVUjCQgTUkufr1YFv7m/rwk3udxP6kTqPxuDWvhNrPQo0mvee8gdqhXGAcWtOPsBIgn/C6oSqVbUePPPI6x0S/pFgAhgQpiQ2DYRCqEUgHl2QROdRjDkLona9IOjWPiP1gKqlYRQPzdG0kwYLbgSDOnJMBVAF9lPe3Ujcew86bIAbS4EHUnxnHXx0zTtj579ORC/XkY47kibPb4Bq791yQc4LdX/HxJzkgnxMQwI5lKPY13BjkWR1L2iMd1PU3G47XNSQZqb7OVY6D807U/qenZn0klyzIVoEwab6BxpYEVbGp1jTCibrHlvWZEvdPUSDYbAbMjfVtP2hJWkwXWc/zVj5k0xmO5SrHfiTxyWTuo/8Btfk0u7wnRwCbYd6PpNKqYZWAg0M0Pvof7+KmVVZ6hNFe3H95ug56+ynPPk+B/9eN51TW8Y/2//8sNeNGLDeqKjKM+36VxE1QRuIKHDz5GMR62dFU+VBksz+cY2cmpmimoMpLAvLpJdukOxm44MJH1WvFt8zJPlGNW/+flJK26VHR/SG5uc5afBbJfXy+h5K5aN1riiESH1E6eTTNLDvrs4u82Wv/xO5dKJ3sczohX6aiMlvzn/S1AjIAA=","meter":"UklGRpoDAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAQUxQSMcAAAARX6CgbRs2VAzdvxERSPcN1Xc24Ni2tTz5vri7V2nTBUagA3B3d3eHivS406fC4XvTy3qCQxXR/wlQ3+7qGi2zB5CWeZx46ZB59t5NCHU8b3CVLZ6enRUMQHGkuakmSsqfGCAmCaFXIF9o3C4wunHPHB2oLHBeoGZZihpzywJyln9fWmpCYXdZMqis4XCj1BOHC/fwFTlxe2K9H8EhZsPVMlwofAVDjhAypHZNUAclLs5MqQ2tyOXVNY1DNrWwXzg9O1uzqJ8jAFZQOCCsAgAA0A4AnQEqQABAAD7VXKZOKCSjoi4W2ckAGolnHAAO19b7xgtqKxJ3K5HkkcundDqE7ot+rq/qsSk6vnLwXf4eEagpN5AP4sMleEzIksC/VVyHuv2td1oL3nAnG0AegDG9IKzNxBOJGp/ZXeIw2uaEBGTV/PiBbXUbXQ5IFZYnwAD+/ob2P/w05GdQMPbXpxjacgteEnK2H+9HizN9FOPL04DyEzKi/KVHr0d/fqpe3RBcls26NOPY83BRhpzqmRIuHRrPidD+hI6itdhof38s4Csyult0kmrTHKDmJXMNGZ40K/fgZkvYNHfZt8gCFthvYuErLriS818s8zOxklZh+GauHSJNj+3IxFRvnyT8JNGOR0+nWtjXZBsDKaDX7g75UiTpke78Dyt41Eifw4pFOzXmPsV/HOzxQAcBVqjElzLxEEnRQI18pUdXg4S4UUnwpgR5lWe98h5EHK7nJxwWHXR0RXnRBUdUods1NCTxOeUaSwJMf3xMLD/Tvb9GL2f4KAEaI+IaVzdGGsUQPt3I0jpXdW86TsQkcJE/ZfrRbYeClkPVli768k9ZxUj8AMOFFOKmmNnC7gFqhy+zhbNabcjzG89WSZhK+KlXkdlmOykxUZRR/A51qGS+TYNsOlaSdy6QiR+icRiQdZGVVgpY1AA7GZOU+riTiHdhIleyYw1HdLVA2qFR8kHZXtro6bc+9kNdjHlsnZ4y82SWZTN/9rav0PYsDzVaMdXGAxludXcYefJbQc66cjtWh7WV6vxNyy69+avtCCS2buSo7Mmob6X+io9zUE8tOzxCzYvJo8AhCV6b76Rq6w7ueC8MVPOqeBkYunxbXo9kYOzxMbKwUbbn1wZUjl5N6T69LufqEcWLqtnc62D4X73G//yR5Jyle8IS8AZ3BRJi4QQA","switch":"UklGRgYDAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAQUxQSL8AAAARX6CgbRs2VApnfxERiOrp/Nsn4Ni2tTx58aTTAdgE3Dt39xZ3qNzd3aGCjvw98n3j+9/30iFNRP8nAH4Q7Q6TqR+2PcZ7veenw4XRVtLnVAgNfHPBY43ANhd/UaFcjIBHUG+cUlJivki4HuHitFHEHNEK4pJIQrwScWXfVP8elHKXRJJCbpPoBOQrRHmEkdEYEPBBo8JckUwC1sYotCi4JsiC4J1QVyECsfmDx3cmIwWB1mj3xBvDC4eLVvhBBABWUDggIAIAADANAJ0BKkAAQAA+1VaiTCgkoyIwGAz5ABqJZw3IBbhnCl+QMh/mJZw0kb9QFBohe2zLFw80+19Se66xHubUXR1Pu61wM3na5aZhWxM6YrjaZT9+bFFnQuWE7RLMMcaf2JnvSuz1yx2Pt3WhrP4VrOiAAAD+320nyebonLDLfH8hy257SA+XwXcjHpr/zDFsnSJDhQug2zp+QSZeSAfDH/dokn3yYJXYi/Bq65ACmrwAbiCyjPTk+E8WVwfUipP1oU4LfxbzDDahZ11yepWrovFGFYqlPASvv+N0yA9k/4U2Twnu+IML0yY8/UDJTT3ekg8HbCuKS7xgxBec3J5ftvF0GYKAkaGGqS9V2oEdm/6wvUgYP7LK6qy3dmdMJsz6/CUZnn9ZxyW6eQ2Vy1aNPYzZOMTRPc8ed0wU5vhzJhlCFgcQZmyMNSIE8h6j//ckvtRzNd4JahKR/Wv+Ad/EpMAw6S+aIDF7RXL1kCUidFoamYV5J5RzxjEbyAR+EWG6cJFyVIUQGNMI14ENIP/+WhDJdpfe+9r5DIBjbxAk1v73q9V2LzYQj5kzJySDQ7FxZ6Ru/QMIb00RFm2JrO/8srSsjOT/gPzwq0Nzs5ogDOK4WspukmHIvLB7kUbI96i3OXvjSTuxCv7ygec0llo90UfMhZ7z7BriMDdNX8g879TasLmMA6s3TeJSMVkeY0Rd/oZrvS/fCCmTlV+XsuiQAAA=","threephase":"UklGRsgDAABXRUJQVlA4WAoAAAAQAAAAPwAAPwAAQUxQSNwAAAARX6CgbRs2VQ7t/omIgPE/nZ5FQNW2fV3z4ZL+EEn8/hHZkDRfd2kuR7DmFu0ELK0hzeH3Hd74fTLfUkT/JwC+UOPTTJqVtRih7GMzxDl66SUpra1hjPN63pqidDO9BKf70Dn3icNcL0/zNiyyF0ilGgqek7ooOkE4ROGg48BKRR0DlI6NKqHW/NcV/vcSU4u/l5JaVq2kNv/lleRiaqH34tlPKzgKxM7BOZTKuTpSYdeN0AS4vYHIZoAAq/WGZZ0HgZ4yfqW6YfHh+Pbxqd6w9yEQNX4Q3qZMAL5MVlA4IMYCAAAwDgCdASpAAEAAPtViqk+oJaOiKBgKAQAaiWkA1UQQtb2HNq+e7DUH/V/faf2ZV2vu8fa7rhSmutYWrIIiUjp5wrN3dTk2nLX9+8a+bfLgVO25gOjdADGDWf63rRhLRgje7mnQSF9fFEAlSsf8emwVtLA1GOP3gIoQAAD+/dtH/SJKfjTiAU5/ryeBmEaZtTn26UBlM9/4cvvV//E3R1EbXcwtBhz2L80ss2HkKisJoSFR76qS+F7n0mgQnOxnWGRuSL2JlTah3uLRxR30bpBqAf5pMlGolNvRd7R5FeReOPdhLdva0BR1vxsLgZuHqJPBmSFkLAG600q7weTlUOsGRrP5fbSuwVdFYN8skcH4iDTPInGkySf7v7Ks/1vM0ikazBNlZ5cjIeEWd2buYouN1ZJbfGMz8CRt6BK7RbcA+xLOpKb3F3eqb97pw3PMmmbnUsxHeqgoX0VfiYGeivQUvDj02fYZQreAsDhhte9V+Q9rEwS5+YkodIIrdRf1uECDglnYZBZtHoeI2SDMZmH2EsFm2tLiUsTCP1xdkrhyXBYmnv9t/oSINX9X2sO5RiL6FYj+rOkStM20iPPd4+nlCAnS/dz/SVlIa9PzV/Nvu2DH0BlnVCh9gpJzY9+nQ8nW/2EFCAyrAs5DoImGQLVU9VZQJXZJm/4SILmHvRAy4qfFzz88s1EnHU8J6qfK9T7DMJj4HQsqlYR4yIw7ULiyzqa0t3itz+C+VNwZK+BtJfSzgir5f2hyW959kRC59P/HaUHhryM4pyvUo/3C7Vccs1Cb8IHCa8c+Wz3yg/7lzFTFFo90LImdEuoy2ndA3xBd9EAzHkHBdSB65ERXu5q0tzTOZcvR8qq1mXI00dnbFHghnwvKAGkJax3q9u57mYbv1i28c87IxmYsIh3JQ/BBf8Sbqvkdwyzj6f/w99iCKvJBcFAAAA=="});
// Original local illustrations for the device catalogue; never fetch provider artwork.
const yandexIllustrations=Object.freeze({
 mini3pro:'<rect x="9" y="21" width="46" height="30" rx="12" fill="#3b4557"/><ellipse cx="32" cy="21" rx="23" ry="10" fill="#566173"/><path d="M10 23q22 12 44 0" stroke="#b88aff" stroke-width="3"/><rect x="22" y="33" width="20" height="9" rx="2" fill="#a7bbd8"/><path d="M24 37h16" stroke="#e9f0ff"/>',
 midi:'<rect x="13" y="12" width="38" height="44" rx="10" fill="#344052"/><ellipse cx="32" cy="12" rx="19" ry="8" fill="#546477"/><path d="M14 15q18 10 36 0" stroke="#bc9aff" stroke-width="3"/><path d="M21 26v22m7-22v22m8-22v22m7-22v22" stroke="#6e7d91" opacity=".5"/><rect x="22" y="31" width="20" height="10" rx="2" fill="#a7bbd8"/><path d="M24 35h16" stroke="#eff6ff"/>',
 light2:'<rect x="11" y="19" width="42" height="33" rx="15" fill="#8b7aa8"/><rect x="11" y="14" width="42" height="20" rx="10" fill="#a997ca"/><circle cx="26" cy="39" r="2.8" fill="#f4e9ff"/><circle cx="38" cy="39" r="2.8" fill="#f4e9ff"/>',
 bulb:'<path d="M17 25a15 15 0 1 1 30 0c0 8-9 11-9 20H26c0-9-9-12-9-20Z" fill="#ffe3a3" stroke="#bb985a"/><path d="M27 48h10m-10 4h10m-8 4h6" stroke="#b9c6d8" stroke-width="3"/><path d="M25 21q2-6 8-6" stroke="#fff6db"/>',
 ceiling:'<ellipse cx="32" cy="28" rx="25" ry="11" fill="#58687c"/><path d="M7 28v9c0 6 11 11 25 11s25-5 25-11v-9" fill="#c5d7ed"/><ellipse cx="32" cy="37" rx="25" ry="11" fill="#fff0bb" stroke="#b7a77e"/>',
 strip:'<path d="M9 17h31q10 0 10 10t-10 10H23q-10 0-10 10t10 10h31" stroke="#64748b" stroke-width="10"/><path d="M9 17h31q10 0 10 10t-10 10H23q-10 0-10 10t10 10h31" stroke="#b5c7ff" stroke-width="5" stroke-dasharray="5 4"/>',
 switch3:'<rect x="9" y="10" width="46" height="44" rx="7" fill="#d2dce7" stroke="#90a2b8"/><rect x="13" y="15" width="12" height="34" rx="2" fill="#f2f5f8"/><rect x="26" y="15" width="12" height="34" rx="2" fill="#f2f5f8"/><rect x="39" y="15" width="12" height="34" rx="2" fill="#f2f5f8"/><path d="M16 20h6m7 0h6m7 0h6" stroke="#8ca2be"/>',
 dishwasher:'<rect x="12" y="7" width="40" height="50" rx="4" fill="#c8d3df" stroke="#8294aa"/><rect x="15" y="10" width="34" height="9" rx="2" fill="#45566a"/><circle cx="44" cy="14.5" r="2" fill="#a8e0c1"/><path d="M19 24h26" stroke="#63758b" stroke-width="3"/><rect x="17" y="29" width="30" height="23" rx="2" fill="#dce5ef"/>',
 washer:'<rect x="12" y="7" width="40" height="50" rx="5" fill="#d9e2ee" stroke="#879bb3"/><rect x="15" y="10" width="34" height="10" rx="2" fill="#738398"/><circle cx="43" cy="15" r="3" fill="#dbe7f4"/><circle cx="32" cy="37" r="14" fill="#33495e" stroke="#7d91a8" stroke-width="4"/><path d="M20 37q11 8 24 0" stroke="#80c5e6" stroke-width="3"/>',
 vacuum:'<circle cx="32" cy="32" r="24" fill="#bfcbd9" stroke="#8799ac"/><path d="M13 42q19 12 38 0" stroke="#52647a" stroke-width="5"/><circle cx="32" cy="22" r="7" fill="#8194aa" stroke="#d8e2ec"/><path d="M27 38h10" stroke="#3e566d" stroke-width="3"/>',
 sensor:'<rect x="18" y="9" width="28" height="46" rx="12" fill="#d9e4f0" stroke="#91a2ba"/><circle cx="32" cy="27" r="8" fill="#8da4bf"/><circle cx="32" cy="27" r="4" fill="#c4d7ef"/><path d="M25 44h14" stroke="#748aa3" stroke-width="2"/>'
});
function yandexIllustration(d={}){
 const r=d.raw||d,t=String(r.type||'').toLowerCase(),m=String(r.device_info?.model||r.model||'').trim().toUpperCase();
 if(!t.startsWith('devices.types.'))return null;
 if(t==='devices.types.smart_speaker.yandex.station.pickle')return 'mini3pro';
 if(t==='devices.types.smart_speaker.yandex.station.cucumber')return 'midi';
 if(t==='devices.types.smart_speaker.yandex.station.plum')return 'light2';
 if(t==='devices.types.light.ceiling')return 'ceiling';
 if(t==='devices.types.light.strip')return 'strip';
 if(t==='devices.types.light')return 'bulb';
 if(t==='devices.types.switch'&&m==='QS-ZIGBEE-S10-3C-L')return 'switch3';
 if(t==='devices.types.dishwasher')return 'dishwasher';
 if(t==='devices.types.washing_machine')return 'washer';
 if(t==='devices.types.vacuum_cleaner')return 'vacuum';
 if(t==='devices.types.sensor')return 'sensor';
 return null;
}
function yandexDeviceType(d){
 const t=String(d.type||''),key=yandexIllustration(d);
 const labels={mini3pro:'Станция Мини 3 Про',midi:'Станция Миди',light2:'Станция Лайт 2',ceiling:'Потолочный светильник',strip:'Светодиодная лента',bulb:'Лампа',switch3:'Выключатель',dishwasher:'Посудомоечная машина',washer:'Стиральная машина',vacuum:'Робот-пылесос',sensor:'Датчик'};
 if(key)return labels[key];
 const types={smoke:'Датчик дыма',climate:'Датчик климата',garage:'Ворота',scene2:'Сценарный выключатель (2 клавиши)',scene3:'Сценарный выключатель (3 клавиши)',breaker:'Автомат',switch:'Выключатель',station:'Умная колонка',door:'Датчик открытия',water:'Датчик протечки',generic:'Устройство'};
 return types[artworkType(d)]||t.replace('devices.types.','')||'Устройство';
}
function artworkType(d={}){
 const r=d.raw||d,k=String(r.profile?.kind||d.kind||r.kind||r.type||d.type||'').toLowerCase(),name=String(d.name||r.display_name||r.name||'').toLowerCase(),model=String(r.device_info?.model||d.model||r.model||'').trim().toUpperCase();
 const cat=String(r.category||d.category||'').toLowerCase();
 if(model==='YG500A_SDK'||cat==='ywbj'||k==='smoke')return 'smoke';
 if(model==='WATER SENSOR'||cat==='sj'||k==='water'||k==='leak')return 'water';
 if(model==='SWITCH OF SCENE-2KEY'||k==='scene2')return 'scene2';
 if(model==='SWITCH OF SCENE 3KEY'||k==='scene3')return 'scene3';
 if(model==='1-GANG TOUCH SWITCH')return 'wall_switch';
 if(model==='TEMPERATURE AND HUMIDITY SENSOR')return 'climate';
 if(k==='three_phase_meter'||model==='KWS-306WF')return 'threephase';
 if(k==='smart_meter'||model==='TO-Q-SYS-JWT')return 'meter';
 if(k==='metering_breaker'||model==='TO-Q-SY1-JWT')return 'breaker';
 if(k==='gate_candidate'||k.includes('garage')||model==='CKM-T'||name.includes('ворота'))return 'garage';
 if(k.includes('contact')||k.includes('door')||k.endsWith('.open'))return 'door';
 if(k.endsWith('.smoke'))return 'smoke';
 if(k.includes('climate')||k.includes('temperature')||k.includes('humidity')||k==='wsdcg'||(d.type==='esphome'&&(r.entities||[]).some(e=>e.class==='temperature')))return 'climate';
 if(k.includes('camera')||name.includes('камера'))return 'camera';
 if(k.includes('speaker'))return 'station';
 if(k.includes('gateway')||k.includes('hub')||d.type==='gateway'||model==='CYGW-ZG1')return 'gateway';
 if(k==='relay'||k==='kg'||k==='wxkg'||k.startsWith('scene')||k.includes('switch')||typeof r.profile?.relay==='boolean'||typeof r.relay==='boolean')return 'switch';
 return 'generic';
}
function artworkURL(d){const k=yandexIllustration(d);if(k)return 'data:image/svg+xml,'+encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round">'+yandexIllustrations[k]+'</svg>');return 'data:image/webp;base64,'+devicePictures[artworkType(d)]}
function artworkImage(d){const im=el('img',undefined,'device-picture');im.src=artworkURL(d);im.alt='';im.width=48;im.height=48;im.decoding='async';return im}
function artworkHeading(d,label){const h=el('h3',undefined,'device-art-heading');h.append(artworkImage(d),el('span',label||d.name||'Устройство'));return h}
function deviceTitleButton(d,label=d.name){
 const b=el('button',undefined,'meter-open-title device-title-link');b.append(artworkImage(d),el('span',label));b.type='button';b.title='Открыть устройство: '+d.name;b.setAttribute('aria-label','Открыть устройство: '+d.name);b.onclick=()=>openInventoryDetail(currentDevice(d));return b
}
function openInventoryDetail(d){if(d.type==='edge')return openEdgeInfo(d);if(d.type==='zigbee')openZigbee(d.raw);else if(d.type==='yandex')openYandexDevice(d.raw);else if(d.type==='esphome')run(()=>page('discovery'));else openDetail(d.raw.id)}
function detailSettings(target,d){
 target.replaceChildren();if(!isAdmin())return;
 const latest=()=>currentDevice(d);
 if(d.type!=='yandex'||d.raw.visible===true)button(target,'Имя и расположение',async()=>{const x=latest();openLabel(x.raw,x.type)});
 if(d.type!=='yandex'||d.raw.visible===true)button(target,'Параметры карточки',async()=>openCardPreferences(latest()));
 if(d.type==='gateway')button(target,'Найти дочерние устройства',async()=>{const status=$('detailMessage');status.textContent='Запрашиваем шлюз…';try{const r=await api('zigbee/'+encodeURIComponent(d.raw.id)+'/scan',{});status.textContent='Найдено '+r.found+'; онлайн '+r.online;await loadZigbee();await loadDevices()}catch(e){status.textContent=e.message}});
}
function deviceDescriptor(raw,type){
 return combinedInventory().find(x=>labelKey(x.raw,x.type)===labelKey(raw,type))||{type,raw,name:raw.display_name||raw.name||'Устройство',location:raw.display_location||raw.room||'',model:raw.model||'',status:type==='yandex'?'Облачные данные':'Статус неизвестен',online:false}
}

function zigbeeMetricGrid(n){const grid=el('div',undefined,'metrics');for(const m of n.profile?.metrics||[]){const x=el('div',undefined,'metric');x.append(el('small',m.label),el('strong',String(m.value)+(m.unit?' '+m.unit:'')));grid.append(x)}return grid}
function zigbeeNotice(n){const p=n.profile||{};if(['smoke','water'].includes(p.kind))return 'Состояние тревоги не определено';if(['scene2','scene3'].includes(p.kind))return 'События кнопок пока не расшифрованы';if(!p.metrics?.length)return 'Нет расшифрованных показаний';return p.fresh?'Последние локальные показания':'Сохранённые показания · актуальность не подтверждена'}
function zigbeeCard(d){const n=d.raw,tile=el('article',undefined,'device-card'),top=el('div',undefined,'top'),head=el('div');head.append(artworkHeading(d,d.name),el('small',n.profile?.title||d.model||'Модель не определена'));top.append(head,el('span',(d.online?'● ':'○ ')+d.status,'status '+(d.online?'online':'offline')));tile.append(top,el('span','Zigbee','transport-label'),el('small','Шлюз: '+(d.gateway?.name||'Неизвестен')));const metrics=zigbeeMetricGrid(n);if(metrics.children.length)tile.append(metrics);tile.append(el('small',zigbeeNotice(n),['smoke','water'].includes(n.profile?.kind)?'sensor-notice':'subtle'));if(n.profile?.unmapped?.length)tile.append(el('small','Нерасшифрованных DP: '+n.profile.unmapped.length));if(n.read_at)tile.append(el('small','Чтение: '+formatStamp(n.read_at)));const b=el('button','Подробнее','detail-btn');b.onclick=()=>openZigbee(n);tile.append(b);return tile}
function rawDPTable(raw){
 const wrap=el('div',undefined,'scroll'),table=el('table'),header=table.insertRow();for(const t of ['DP','Описание','Значение'])cell(header,t);
 const p=raw.profile||{},known=new Map((p.metrics||[]).map(m=>[m.dp,m.label]));
 for(const [dp,value] of Object.entries(raw.dps||{})){const r=table.insertRow();cell(r,dp);cell(r,known.get(dp)||p.labels?.[dp]||raw.mapping?.[dp]?.code||'Назначение не подтверждено');cell(r,JSON.stringify(value))}
 if(!Object.keys(raw.dps||{}).length){const r=table.insertRow();cell(r,'Нет сохранённых DP').colSpan=3}
 wrap.append(table);return wrap
}
function orderKey(d){return d.raw.source_key||labelKey(d.raw,d.type)}
function renderOrder(focusKey=null,direction=null){
 const grid=$('orderGrid');grid.replaceChildren();let focusButton=null;
 for(const [i,key] of orderDraft.entries()){
  const d=orderItems.get(key),card=el('article',undefined,'order-card');card.dataset.orderKey=key;card.draggable=!orderBusy;
  const identity=el('div',undefined,'order-identity');identity.append(el('strong',d.name),el('small',(d.location||'Без расположения')+' · '+transportName(d)));const marker=el('span',String(i+1),'order-position');card.append(marker,identity);
  const actions=el('div',undefined,'order-actions');
  for(const [delta,arrow,label] of [[-1,'↑','Переместить раньше'],[1,'↓','Переместить позже']]){
   const b=el('button',arrow);b.type='button';b.title=label;b.setAttribute('aria-label',label+': '+d.name);b.disabled=orderBusy||i+delta<0||i+delta>=orderDraft.length;b.onclick=()=>swapOrder(key,orderDraft[i+delta],delta);actions.append(b);if(key===focusKey&&direction===delta&&!b.disabled)focusButton=b;
  }
  card.append(actions);card.ondragstart=e=>{if(orderBusy){e.preventDefault();return}orderDrag=key;e.dataTransfer.effectAllowed='move';e.dataTransfer.setData('text/plain',key);card.classList.add('dragging')};
  card.ondragend=()=>{orderDrag=null;for(const n of grid.children)n.classList.remove('dragging','drop-target')};
  card.ondragover=e=>{if(orderDrag&&orderDrag!==key&&!orderBusy){e.preventDefault();e.dataTransfer.dropEffect='move';card.classList.add('drop-target')}};
  card.ondragleave=()=>card.classList.remove('drop-target');
  card.ondrop=e=>{e.preventDefault();if(orderDrag&&!orderBusy)swapOrder(orderDrag,key);orderDrag=null};
  grid.append(card)
 }
 if(focusButton)focusButton.focus();
 $('orderSave').disabled=orderBusy;$('orderReset').disabled=orderBusy;$('orderCancel').disabled=orderBusy;$('orderClose').disabled=orderBusy;
}
function swapOrder(a,b,direction=null){
 if(orderBusy||a===b)return;const i=orderDraft.indexOf(a),j=orderDraft.indexOf(b);if(i<0||j<0)return;
 [orderDraft[i],orderDraft[j]]=[orderDraft[j],orderDraft[i]];orderDefault=false;orderDrag=null;renderOrder(a,direction);$('orderMessage').textContent='Порядок изменён. Сохраните изменения.';
}
function openOrder(){
 if(!orderReady||loadingDevices||orderBusy)return;const all=combinedInventory().filter(d=>d.type!=='edge');orderItems=new Map(all.map(d=>[orderKey(d),d]));orderDraft=all.map(orderKey);orderBaseRevision=savedOrder.revision;orderDefault=false;orderDrag=null;$('orderMessage').textContent='';renderOrder();$('orderDialog').showModal();
}
$('arrangeCards').onclick=openOrder;
$('orderReset').onclick=()=>{if(orderBusy)return;orderDraft=[...orderItems.keys()].sort((a,b)=>orderItems.get(a).name.localeCompare(orderItems.get(b).name,'ru')||a.localeCompare(b));orderDefault=true;renderOrder();$('orderMessage').textContent='Алфавитный порядок. Нажмите «Сохранить порядок».';
};
$('orderClose').onclick=$('orderCancel').onclick=()=>{if(!orderBusy)$('orderDialog').close()};
$('orderDialog').addEventListener('cancel',e=>{if(orderBusy)e.preventDefault()});
$('orderDialog').onclose=()=>{orderDrag=null;orderDraft=[];orderItems=new Map();if(!$('panel').hidden)loadDevices().catch(()=>{})};
$('orderSave').onclick=async()=>{if(orderBusy)return;orderBusy=true;renderOrder();try{savedOrder=await api('device-order',{order:orderDefault?[]:orderDraft,revision:orderBaseRevision});$('orderDialog').close();renderDevices();msg('Порядок карточек сохранён')}catch(e){$('orderMessage').textContent=e.message}finally{orderBusy=false;if($('orderDialog').open)renderOrder()}};
function cardFields(d){
 const raw=d.raw,p=raw.profile||{},out=[];
 if(d.type==='yandex'){
  for(const m of metricRows(raw))out.push({key:'cloud:'+m.type+':'+m.instance,label:m.pair[0],value:m.pair[1],kind:'metric',brief:false});
  out.slice(0,3).forEach(x=>x.brief=true);
 }else{
  const summary=new Set((p.summary_metrics||[]).slice(0,3).map(m=>m.dp));
  for(const [i,m] of (p.metrics||[]).entries())out.push({key:'dp:'+m.dp,label:m.label,value:String(m.value)+(m.unit?' '+m.unit:''),kind:'metric',brief:d.type==='zigbee'?i<3:summary.has(m.dp)});
  if(d.type!=='zigbee'&&p.relay!==null&&p.relay!==undefined)out.push({key:'relay',label:p.fresh?'Реле':'Последнее состояние реле',value:p.relay?'Включено':'Выключено',kind:'metric',brief:true});
  if(p.kind==='smart_meter'){
   for(const [dp,label,unit] of [['6.voltage','Напряжение','В'],['6.current','Ток','А'],['6.power','Мощность','Вт']]){
    const existing=out.find(x=>x.key==='dp:'+dp);
    if(existing){existing.group='Измерения';existing.phase=true;existing.brief=dp==='6.power';if(!Number.isFinite(obsPhaseAge(raw)))existing.value='Нет свежих данных'}
    else out.push({key:'dp:'+dp,label,value:'Нет свежих данных',kind:'metric',brief:dp==='6.power',group:'Измерения',phase:true});
   }
   for(const x of p.details||[]){
    if(!x.dp||x.dp==='106'||!x.group)continue;
    out.push({key:'dp:'+x.dp,label:x.label,value:p.fresh?String(x.value):String(x.value)+' (последнее)',kind:'metric',brief:false,advanced:true,group:x.group});
   }
  }else for(const [i,x] of (p.details||[]).entries())out.push({key:'detail:'+i,label:x.label,value:String(x.value),kind:'detail',brief:false});
 }
 if(d.type==='yandex')out.push({key:'count',label:'Количество функций и свойств',value:'Функций и свойств: '+(raw.functions||[]).length+' · все в подробностях',kind:'meta',brief:true});
 else{
  const count=Object.keys(raw.dps||{}).length;
  out.push({key:'count',label:'Количество полученных DP',value:'Получено DP: '+count+' · '+(p.metrics||[]).length+' измерений расшифровано',kind:'meta',brief:true});
  out.push({key:'raw',label:'Таблица всех полученных DP',kind:'raw',brief:false});
 }
 return [...new Map(out.map(x=>[x.key,x])).values()];
}
function preferenceFor(d){return Object.prototype.hasOwnProperty.call(cardPrefs,orderKey(d))?cardPrefs[orderKey(d)]:{hidden:null,revision:0}}
// detail:999 is a reserved display-preference marker, never a visible field.
// Old hidden-only lists did not explicitly choose advanced fields.
const EXTENDED_PREF_MARKER='detail:999';
function visibleCardFields(d){
 const f=cardFields(d).filter(x=>x.kind==='metric'),pref=preferenceFor(d);
 if(pref.hidden!==null){
  const extended=pref.hidden.includes(EXTENDED_PREF_MARKER);
  return f.filter(x=>!pref.hidden.includes(x.key)&&(!x.advanced||extended));
 }
 return f.filter(x=>!x.advanced&&(showAllMetrics||x.brief));
}
function openCardPreferences(d){
 if(!isAdmin())return;if(cardPrefBusy||loadingDevices||!cardPrefsReady){msg('Дождитесь обновления настроек карточек.');return}
 const f=cardFields(d).filter(x=>x.kind==='metric'),pref=preferenceFor(d),visible=new Set(visibleCardFields(d).map(x=>x.key));
 cardPrefEditing={source:orderKey(d),revision:pref.revision,fields:f,hidden:new Set(pref.hidden||[]),extended:d.raw.profile?.kind==='smart_meter'};
 $('cardPrefName').textContent=d.name+' · '+(d.location||'Без расположения');$('cardPrefMessage').textContent=pref.hidden===null?'Сейчас используется общий режим. Сохранение создаст индивидуальные настройки.':'Индивидуальные настройки карточки.';
 const area=$('cardPrefFields');area.replaceChildren();
 const groups=new Map();
 for(const item of f){const name=item.group||'Измерения и состояние';if(!groups.has(name))groups.set(name,[]);groups.get(name).push(item)}
 for(const [name,items] of groups){
  if(cardPrefEditing.extended)area.append(el('h4',name,'card-pref-group-title'));
  for(const item of items){
   const row=el('label',undefined,'card-pref-field'),cb=el('input');cb.type='checkbox';cb.checked=visible.has(item.key);cb.dataset.field=item.key;row.append(cb,el('span',item.label));if(item.value!==undefined)row.append(el('small',item.value));area.append(row)
  }
 }
 $('cardPreferencesDialog').showModal()
}
function cardPrefChecks(){return [...$('cardPrefFields').querySelectorAll('input[type="checkbox"]')]}
function cardPrefSetAll(value){if(!cardPrefBusy)for(const c of cardPrefChecks())c.checked=value}
$('cardPrefAll').onclick=()=>cardPrefSetAll(true);$('cardPrefNone').onclick=()=>cardPrefSetAll(false);
$('cardPrefClose').onclick=$('cardPrefCancel').onclick=()=>{if(!cardPrefBusy)$('cardPreferencesDialog').close()};
$('cardPreferencesDialog').addEventListener('cancel',e=>{if(cardPrefBusy)e.preventDefault()});
$('cardPreferencesDialog').onclose=()=>{cardPrefEditing=null;if(!$('panel').hidden)loadDevices().catch(()=>{})};
async function saveCardPreferences(reset=false){
 if(cardPrefBusy||!cardPrefEditing)return;
 const edit=cardPrefEditing,hidden=new Set(edit.hidden);if(edit.extended)hidden.add(EXTENDED_PREF_MARKER);for(const c of cardPrefChecks()){if(c.checked)hidden.delete(c.dataset.field);else hidden.add(c.dataset.field)}
 cardPrefBusy=true;const buttons=['cardPrefSave','cardPrefReset','cardPrefClose','cardPrefCancel','cardPrefAll','cardPrefNone'];
 for(const id of buttons)$(id).disabled=true;for(const c of cardPrefChecks())c.disabled=true;
 try{const result=await api('card-preferences',{source:edit.source,hidden:reset?null:[...hidden],revision:edit.revision});cardPrefs={...cardPrefs,[result.source]:{hidden:result.hidden,revision:result.revision}};$('cardPreferencesDialog').close();renderDevices();msg('Параметры карточки сохранены')}
 catch(e){$('cardPrefMessage').textContent=e.message}
 finally{cardPrefBusy=false;for(const id of buttons)$(id).disabled=false;for(const c of cardPrefChecks())c.disabled=false}
}
$('cardPrefSave').onclick=()=>saveCardPreferences(false);$('cardPrefReset').onclick=()=>saveCardPreferences(true);

function refreshStatusText(result){
 return result.phase_received===true?'Состояние и измерения DP6 обновлены.':result.phase_received===false?'Состояние обновлено. Свежий пакет напряжения, тока и мощности DP6 не получен.':'Состояние обновлено.'
}
async function refreshWifiCard(id){
 liveEpoch++;
 const result=await api('devices/'+encodeURIComponent(id)+'/status',{});
 // Fetch the actual current inventory rather than skip an update if a full refresh is busy.
 const rows=await api('devices');
 if(!$('panel').hidden){deviceData=rows;updateDeviceCounts();renderDevices();if($('detailDialog').open)renderDetail()}
 return refreshStatusText(result)
}
let factoryDevice=null,factoryBusy=false;
async function openFactory(raw){
 if(!isAdmin())return;factoryDevice=raw.id;$('factoryTitle').textContent='Настройки реле — '+(raw.display_name||raw.name);$('factoryFields').replaceChildren();$('factoryMessage').textContent='';$('factoryDialog').showModal();await refreshFactory()
}
function factoryRender(data){
 const area=$('factoryFields');area.replaceChildren();const groups=new Map();
 for(const s of data.fields){if(!groups.has(s.group))groups.set(s.group,[]);groups.get(s.group).push(s)}
 for(const [name,items] of groups){
  const section=el('details',undefined,'sys-param-group');section.open=name==='Защита'||name==='Экран';section.append(el('summary',name));
  for(const s of items){
   const row=el('div',undefined,'factory-row'),label=el('label',s.label),input=el(s.kind==='number'?'input':'select');let options=s.options||[];
   if(s.kind==='number'){input.type='number';input.min=s.minimum/s.scale;input.max=s.maximum/s.scale;input.step=1/s.scale;input.value=s.value/s.scale;label.append(el('small',' '+(s.unit||'')+' · '+input.min+'–'+input.max))}
   else{for(const [i,[v,txt]] of options.entries()){const o=el('option',txt);o.value=String(i);o.selected=typeof v===typeof s.value&&v===s.value;input.append(o)}}
   label.append(input);row.append(label);
   button(row,'Сохранить',async()=>{
    if(factoryBusy)return;
    const value=s.kind==='number'?(input.value===''?NaN:Math.round(Number(input.value)*s.scale)):options[Number(input.value)]?.[0];
    if(s.kind==='number'&&(!input.checkValidity()||!Number.isFinite(value))){$('factoryMessage').textContent='Введите значение в допустимом диапазоне';return}
    factoryBusy=true;$('factoryRefresh').disabled=true;$('factoryClose').disabled=true;
    try{const next=await api('devices/'+encodeURIComponent(factoryDevice)+'/factory-settings/write',{dp:s.dp,value,expected:s.value});factoryRender(next);$('factoryMessage').textContent='Сохранено: '+s.label+' (подтверждено устройством)'}
    catch(e){$('factoryMessage').textContent=e.message}
    finally{factoryBusy=false;$('factoryRefresh').disabled=false;$('factoryClose').disabled=false}
   });
   if(s.safety&&data.relay!==false){input.disabled=true;row.lastElementChild.disabled=true}
   section.append(row)
  }
  area.append(section)
 }
 if(data.relay!==false)area.prepend(el('p','Защиты и восстановление питания доступны после выключения реле.','sensor-notice'))
}
async function refreshFactory(){
 if(factoryBusy||!factoryDevice)return;factoryBusy=true;$('factoryRefresh').disabled=true;$('factoryClose').disabled=true;$('factoryMessage').textContent='Читаем настройки…';
 try{factoryRender(await api('devices/'+encodeURIComponent(factoryDevice)+'/factory-settings/read',{}));$('factoryMessage').textContent='Настройки прочитаны'}
 catch(e){$('factoryMessage').textContent=e.message}
 finally{factoryBusy=false;$('factoryRefresh').disabled=false;$('factoryClose').disabled=false}
}
$('factoryRefresh').onclick=()=>refreshFactory();$('factoryClose').onclick=()=>{if(!factoryBusy)$('factoryDialog').close()};
$('factoryDialog').addEventListener('cancel',e=>{if(factoryBusy)e.preventDefault()});
$('factoryDialog').onclose=()=>{factoryDevice=null;loadDevices().catch(()=>{})};
let relayBusy=false;
function zigbeeRelayPanel(n,compact=false){
 const area=el('div',undefined,'relay-card-panel'),actions=el('div',undefined,'relay-card-actions'),r=n.relay_control||{},v=n.dps?.['1'],name=n.display_name||n.name||n.cid;
 const path='zigbee/'+encodeURIComponent(n.gateway_id)+'/';
 if(!r.eligible)return area;
 if(!compact)area.append(el('small',r.permitted?'Ручное управление доступно':switchReason(r.reason),'subtle'));
 if(!canOperate())return area;
 async function action(route,body,success){
  if(relayBusy)return;liveEpoch++;relayBusy=true;
  try{await api(path+route,{cid:n.cid,...body});msg(success);if($('zigbeeDialog').open&&zigbeeSelected?.did===n.gateway_id&&zigbeeSelected?.cid===n.cid)$('zigbeeActionStatus').textContent=success}
  catch(e){msg(e.message);if($('zigbeeDialog').open&&zigbeeSelected?.did===n.gateway_id&&zigbeeSelected?.cid===n.cid)$('zigbeeActionStatus').textContent=e.message}
  finally{
   try{await loadZigbee();await loadDevices();if($('zigbeeDialog').open&&zigbeeSelected?.did===n.gateway_id&&zigbeeSelected?.cid===n.cid){const fresh=zigbeeData.nodes.find(x=>x.gateway_id===n.gateway_id&&x.cid===n.cid);if(fresh)zigbeeProfile(fresh)}}
   catch(e){msg('Не удалось обновить состояние. Проверьте устройство перед повторной командой.')}
   relayBusy=false;
  }
 }
 if(r.permitted){
  if(typeof v==='boolean'){button(actions,v?'Выключить':'Включить',async()=>action('relay-switch',{expected:v,value:!v},'Команда подтверждена.'));const b=actions.lastElementChild;b.classList.add('relay-power',v?'relay-on':'relay-off');b.setAttribute('aria-label',(v?'Выключить ':'Включить ')+name);}
  else area.append(el('small','Нет данных о состоянии. Обновите показания.','sensor-notice'));
 }
 if(!compact||typeof v!=='boolean'&&r.permitted)button(actions,'Проверить состояние',async()=>action('read',{},'Состояние обновлено.'));
 if(!compact||actions.children.length)area.append(actions);return area.children.length?area:null
}
function wifiRelayButton(container,raw){
 const dp=raw.pilot?.dp,v=raw.dps?.[dp];
 if(!canOperate()||!raw.pilot?.permitted||typeof v!=='boolean')return;
 button(container,v?'Выключить':'Включить',async()=>{
  if(relayBusy)return;liveEpoch++;relayBusy=true;
  try{await api('devices/'+encodeURIComponent(raw.id)+'/switch',{dp,value:!v,expected:v});msg('Команда подтверждена.');if($('detailDialog').open&&selected===raw.id)$('detailMessage').textContent='Команда подтверждена.'}
  catch(e){msg(e.message);if($('detailDialog').open&&selected===raw.id)$('detailMessage').textContent=e.message}
  finally{try{await loadDevices()}catch(e){msg('Не удалось обновить состояние. Проверьте устройство.')}relayBusy=false}
 });
 const b=container.lastElementChild;b.classList.add('relay-power',v?'relay-on':'relay-off');b.setAttribute('aria-label',(v?'Выключить ':'Включить ')+(raw.display_name||raw.name));
}
function relayCardPanel(d){
 const raw=d.raw,p=raw.profile||{};if(!canOperate())return null;
 if(d.type==='zigbee'&&p.kind==='relay')return zigbeeRelayPanel(raw,true);
 if(d.type==='wifi'&&p.control_profile&&raw.pilot?.permitted){
  const area=el('div',undefined,'relay-card-panel'),actions=el('div',undefined,'relay-card-actions');
  wifiRelayButton(actions,raw);if(!actions.children.length)button(actions,'Обновить состояние',async()=>{msg(await refreshWifiCard(raw.id))});area.append(actions);return area
 }
 return null
}
function favoriteButton(d){
 const key=orderKey(d),b=el('button',favorites.has(key)?'★':'☆','favorite-star');b.type='button';b.disabled=!favoritesReady||favoriteBusy;
 b.setAttribute('aria-label',(favorites.has(key)?'Убрать из избранного: ':'Добавить в избранное: ')+d.name);b.setAttribute('aria-pressed',String(favorites.has(key)));
 b.onclick=()=>run(async()=>{if(favoriteBusy||!favoritesReady)return;favoriteBusy=true;favoriteEpoch++;b.disabled=true;
 try{const r=await api('favorites',{source:key,enabled:!favorites.has(key)});favorites=new Set(r.sources)}
 finally{favoriteBusy=false;favoriteEpoch++;renderDevices();if(!$('zigbee').hidden)renderZigbee()}
 });return b
}
function renderFavoriteHome(all){
 const box=$('favoriteCards'),ds=all.filter(d=>favorites.has(orderKey(d)));box.replaceChildren();for(const d of ds)box.append(compactDevice(d));
 $('favoriteHomeEmpty').hidden=ds.length>0;$('favoriteHomeEmpty').textContent=favoritesReady?'Отметьте звёздочкой нужные устройства.':'Избранное пока не загружено.';
}
function renderRoomQuick(all){
 const box=$('roomQuick'),loc=$('deviceLocation');box.replaceChildren();
 function chip(text,active,fn){const b=el('button',text,'room-chip');b.type='button';b.setAttribute('aria-pressed',String(active));b.onclick=fn;box.append(b)}
 chip('Все',!favoriteOnly&&!loc.value,()=>{favoriteOnly=false;loc.value='';renderDevices()});
 chip('★ Избранное',favoriteOnly,()=>{favoriteOnly=!favoriteOnly;loc.value='';renderDevices()});
 for(const name of [...new Set(all.map(d=>d.location).filter(Boolean))].sort((a,b)=>a.localeCompare(b,'ru')))chip(name,!favoriteOnly&&loc.value==='loc:'+name,()=>{favoriteOnly=false;loc.value='loc:'+name;renderDevices()});
 if(all.some(d=>!d.location))chip('Без комнаты',!favoriteOnly&&loc.value==='__unassigned__',()=>{favoriteOnly=false;loc.value='__unassigned__';renderDevices()});
}
$('favoriteBrowse').onclick=()=>{favoriteOnly=false;$('deviceLocation').value='';run(()=>page('devices'))};
function compactDevice(d){
 const card=el('article',undefined,'device-card compact-card'),head=el('div',undefined,'compact-head'),identity=el('div',undefined,'compact-identity'),title=el('h3');
 title.append(deviceTitleButton(d));identity.append(title,el('small',[d.location,transportName(d)].filter(Boolean).join(' · '),'device-location'));
 if(d.type==='edge'){
  head.append(identity);card.append(head,el('span',d.status,'compact-status'),el('p',d.raw.ip+' · '+d.raw.node),el('small',d.raw.mac));return card
 }
 head.append(identity,favoriteButton(d));card.append(head);card.dataset.liveKey=orderKey(d);card.append(cardLiveBody(d));return card
}
function cardLiveBody(d){
 const raw=d.raw,p=raw.profile||{},card=el('div',undefined,'card-live-body');
 const cloud=d.type==='yandex',status=cloud?'Облако':d.online?'В сети':d.status.includes('устарели')||d.status.includes('Последний статус')||d.status.includes('Последний ответ')?'Данные устарели':d.status.includes('Не в сети')||d.status.includes('Нет связи')?'Не в сети':d.status;
 const stale=!cloud&&p.metrics?.length&&!p.fresh||cloud&&(!Number.isFinite(Date.parse(yandexData.checked_at||''))||Date.now()-Date.parse(yandexData.checked_at)>300000);
 const statusLine=el('span',status+(stale&&status!=='Данные устарели'?' · данные устарели':''),'compact-status '+(stale?'attention':cloud?'cloud':d.online?'online':'attention'));statusLine.title=d.status;card.append(statusLine);
 const fields=visibleCardFields(d),grid=el('div',undefined,'compact-values');
 for(const m of fields){
  const isRelay=m.key==='relay'||d.type==='zigbee'&&p.kind==='relay'&&m.key==='dp:1';
  const item=el('div',undefined,'compact-value'+(isRelay?' compact-relay-state':''));
  if(!isRelay)item.append(el('small',m.label));
  item.append(el('strong',m.value));
  if(isRelay){item.classList.toggle('is-on',m.value==='Включено');item.setAttribute('aria-label','Реле: '+m.value)}
  grid.append(item)
 }
 if(grid.children.length)card.append(grid);
 if(d.type==='zigbee'&&['smoke','water'].includes(p.kind))card.append(el('small','Состояние тревоги неизвестно','sensor-notice'));
 else if(d.type==='zigbee'&&['scene2','scene3'].includes(p.kind))card.append(el('small','События не подтверждены','sensor-notice'));
 else if(cloud&&smokeUnverified(raw))card.append(el('small','Состояние дыма неизвестно','sensor-notice'));
 if(!grid.children.length&&cardFields(d).filter(x=>x.kind==='metric').length===0&&!['smoke','water','scene2','scene3'].includes(p.kind))card.append(el('small','Нет показаний','subtle'));
 const panel=relayCardPanel(d);if(panel)card.append(panel);
 // A signature covers displayed values, status, and relay authorization/state only.
 card.dataset.liveSignature=JSON.stringify([statusLine.textContent,statusLine.className,fields.map(m=>[m.key,m.label,m.value]),p.kind,cloud&&smokeUnverified(raw),raw.pilot?.permitted,raw.pilot?.dp,raw.relay_control?.permitted,raw.dps?.[raw.pilot?.dp||'1']]);
 return card
}
function renderCards(ds){const area=$('deviceCards');area.replaceChildren();for(const d of ds)area.append(compactDevice(d))}
function updateDeviceCounts(){const all=combinedInventory();$('count').textContent=all.length;$('navDeviceCount').textContent=all.length;$('onlineCount').textContent=all.filter(d=>d.online).length;$('keyedCount').textContent=deviceData.filter(d=>d.has_key).length}
function obsDeviceSummary(all){const box=$('obsDeviceStats');box.replaceChildren();const local=all.filter(d=>d.type!=='yandex');for(const [label,value,filter] of [['Всего устройств',all.length,'all'],['Локально на связи',local.filter(d=>d.online).length,'online'],['Требуют внимания',local.filter(d=>d.type!=='edge'&&!d.online).length,'other'],['Облачные записи',all.length-local.length,'cloud']]){const b=el('button',undefined,'tile obs-device-stat');b.type='button';b.append(el('small',label),el('b',String(value)));b.dataset.obsFilter=filter;b.setAttribute('aria-pressed',String($('deviceFilter').value===filter));b.onclick=()=>{favoriteOnly=false;obsGroupActive='';obsGroupOptions();$('deviceFilter').value=filter;$('deviceTransport').value='all';$('deviceLocation').value='';$('deviceSearch').value='';renderDevices()};box.append(b)}}
function renderDevices(){const q=$('deviceSearch').value.trim().toLowerCase(),f=$('deviceFilter').value,t=$('deviceTransport').value,all=combinedInventory(),loc=$('deviceLocation'),prior=loc.value;loc.replaceChildren();energyOption(loc,'','Все расположения');energyOption(loc,'__unassigned__','Без расположения');for(const l of [...new Set(all.map(d=>d.location).filter(Boolean))].sort((a,b)=>a.localeCompare(b,'ru')))energyOption(loc,'loc:'+l,l);if([...loc.options].some(o=>o.value===prior))loc.value=prior;renderRoomQuick(all);renderFavoriteHome(all);renderOverviewRooms(all);obsDeviceSummary(all);const ds=all.filter(d=>(!obsGroupActive||obsGroups.find(g=>g.id===obsGroupActive)?.keys.includes(orderKey(d)))&&(!favoriteOnly||favorites.has(orderKey(d)))&&(!q||[d.name,d.location,d.raw.name,d.model,d.category,d.searchId,d.gateway?.display_name||d.gateway?.name||'',d.raw?.room||''].join(' ').toLowerCase().includes(q))&&(!loc.value||(loc.value==='__unassigned__'?!d.location:loc.value==='loc:'+d.location))&&(t==='all'||d.type===t||t==='edge'&&!!d.edge)&&(f==='all'||(f==='online'?d.online:f==='cloud'?d.type==='yandex':d.type!=='yandex'&&d.type!=='edge'&&!d.online)));obsVisibleKeys=ds.map(orderKey);$('obsGroupCreate').disabled=!ds.length||obsGroups.length>=40;$('deviceSummary').textContent='Показано '+ds.length+' из '+all.length+' · Wi-Fi: '+all.filter(d=>d.type==='wifi').length+' · шлюзы: '+all.filter(d=>d.type==='gateway').length+' · Zigbee: '+all.filter(d=>d.type==='zigbee').length+' · Яндекс: '+all.filter(d=>d.type==='yandex').length+' · Edge: '+all.filter(d=>d.type==='edge'||d.edge).length+' · локально на связи: '+all.filter(d=>d.online).length;$('linkSummary').textContent='В общий список добавлены '+yandexData.devices.filter(d=>d.visible).length+' из '+yandexData.devices.length+' устройств Яндекса. Выбор можно изменить во вкладке «Яндекс».';$('deviceCards').hidden=deviceView!=='cards';$('deviceList').hidden=deviceView!=='list';$('emptyDevices').hidden=ds.length>0;for(const [id,v] of [['cardsView','cards'],['listView','list']]){$(id).classList.toggle('active',deviceView===v);$(id).setAttribute('aria-pressed',String(deviceView===v))}if(deviceView==='cards')renderCards(ds);else{$('deviceRows').replaceChildren();for(const d of ds){const r=$('deviceRows').insertRow();cell(r,'').append(deviceTitleButton(d));cell(r,d.location||'—');cell(r,transportName(d));cell(r,d.model||'—');cell(r,d.status);const actions=cell(r,'');button(actions,'Открыть',()=>openInventoryDetail(currentDevice(d)));}}}
let inventoryFlight=null,inventorySources=new Set();
async function loadDevices(force=false){
 const who=activeUser;
 if(inventoryFlight){
  if(!force)return inventoryFlight;
  await inventoryFlight;
  if(who!==activeUser)return;
 }
 if(!inventoryFlight)inventoryFlight=fetchDeviceList().finally(()=>{inventoryFlight=null});
 return inventoryFlight
}
async function fetchDeviceList(){if($('orderDialog').open||$('cardPreferencesDialog').open)return;liveEpoch++;loadingDevices=true;$('arrangeCards').disabled=true;const rev=yandexRevision;try{const favEpoch=favoriteEpoch;const [direct,children,links,ordering,prefs,favs,edges]=await Promise.allSettled([api('devices'),api('zigbee'),api('yandex/account'),api('device-order'),api('card-preferences'),api('favorites'),refreshEdgeList()]);if($('panel').hidden)return;const warning=[];if(!edges.value)warning.push('Не удалось обновить Edge');
inventorySources=new Set();
if(direct.status==='fulfilled'){inventorySources.add('wifi');inventorySources.add('gateway')}
if(children.status==='fulfilled')inventorySources.add('zigbee');
if(links.status==='fulfilled'&&!visibilityBusy&&!yandexLoading&&rev===yandexRevision)inventorySources.add('yandex');
if(favEpoch===favoriteEpoch&&!favoriteBusy){favoritesReady=favs.status==='fulfilled';if(favoritesReady)favorites=new Set(favs.value.sources);else warning.push('Не удалось обновить избранное')}cardPrefsReady=prefs.status==='fulfilled';if(cardPrefsReady)cardPrefs=prefs.value.cards;else warning.push('Не удалось обновить настройки карточек');orderReady=[direct,children,links,ordering].every(x=>x.status==='fulfilled')&&!visibilityBusy&&!yandexLoading&&rev===yandexRevision;if(ordering.status==='fulfilled')savedOrder=ordering.value;else warning.push('Не удалось обновить порядок карточек');if(direct.status==='fulfilled')deviceData=direct.value;else warning.push('Не удалось обновить Wi-Fi');if(children.status==='fulfilled'){zigbeeData=children.value;updateZigbeeCounts(zigbeeData)}else warning.push('Не удалось обновить Zigbee');if(links.status==='fulfilled'&&!visibilityBusy&&!yandexLoading&&rev===yandexRevision)yandexData=links.value;else if(links.status==='rejected')warning.push('Не удалось обновить Яндекс');$('deviceInventoryWarning').hidden=!warning.length;$('deviceInventoryWarning').textContent=warning.length?warning.join('; ')+'. Отображается последний доступный список.':'';updateDeviceCounts();renderDevices();if($('detailDialog').open)renderDetail()}finally{loadingDevices=false;$('arrangeCards').disabled=!orderReady||!combinedInventory().length}}
$('allMetrics').onclick=()=>{showAllMetrics=!showAllMetrics;$('allMetrics').setAttribute('aria-pressed',String(showAllMetrics));$('allMetrics').classList.toggle('active',showAllMetrics);$('allMetrics').textContent=showAllMetrics?'Все показания':'Краткие показания';renderDevices()};$('allMetrics').classList.remove('active');$('deviceSearch').oninput=renderDevices;$('deviceLocation').onchange=()=>{favoriteOnly=false;renderDevices()};$('deviceFilter').onchange=renderDevices;$('deviceTransport').onchange=renderDevices;$('cardsView').onclick=()=>{deviceView='cards';renderDevices()};$('listView').onclick=()=>{deviceView='list';renderDevices()};
$('addDevice').onclick=()=>run(async()=>{if(!isAdmin())return;const who=activeUser;await page('discovery');if(who===activeUser&&isAdmin()&&!$('discovery').hidden)$('scan').click()});$('closeDetail').onclick=()=>$('detailDialog').close();$('closeEdit').onclick=()=>$('editDialog').close();
$('editDialog').onclose=()=>{$('key').value='';$('editMessage').textContent=''};
$('refreshDetail').onclick=async()=>{const id=selected,b=$('refreshDetail');b.disabled=true;$('detailMessage').textContent='Запрашиваем локальное состояние…';try{$('detailMessage').textContent=await refreshWifiCard(id)}catch(e){$('detailMessage').textContent=e.message}finally{b.disabled=false}};
$('pilotCheck').onclick=async()=>{const id=selected,b=$('pilotCheck');b.disabled=true;$('pilotResult').textContent='Проверяем чтение реле…';try{const d=await api('devices/'+encodeURIComponent(id)+'/preflight',{});$('pilotResult').textContent='Чтение успешно. Реле: '+(d.relay?'включено':'выключено')+'. Команды не отправлялись.';await loadDevices()}catch(e){$('pilotResult').textContent=e.message}finally{b.disabled=false}};
$('editDetail').onclick=()=>{const d=deviceData.find(x=>x.id===selected);if(d)openEdit(d)};
$('deleteDetail').onclick=async()=>{const d=deviceData.find(x=>x.id===selected);if(!d||!confirm('Удалить '+d.name+' из реестра?'))return;try{await api('devices/'+encodeURIComponent(d.id)+'/delete',{});$('detailDialog').close();selected=null;await loadDevices()}catch(e){$('detailMessage').textContent=e.message}};
let zigbeeData={gateways:[],nodes:[]},zigbeeSelected=null;
function gatewayFresh(g){if(g?.result!=='ok'||!g.checked_at)return false;const age=Date.now()-Date.parse(g.checked_at.replace(' ','T')+'Z');return age>=0&&age<180000}
function renderZigbee(){const gs=$('zigbeeGateways');gs.replaceChildren();for(const g of zigbeeData.gateways){const d=combinedInventory().find(x=>x.type==='gateway'&&x.raw.id===g.id);if(d){gs.append(compactDevice(d));continue}const t=el('div',undefined,'tile');t.append(artworkHeading({kind:'gateway',name:g.display_name||g.name},g.display_name||g.name),el('small','Шлюз'),el('p','Нет записи в локальном реестре'));button(t,'Имя и расположение',async()=>openLabel(g,'gateway'));gs.append(t)}const q=$('zigbeeSearch').value.trim().toLowerCase();const nodes=zigbeeData.nodes.filter(n=>((n.display_name||n.name||'')+' '+(n.display_location||'')+' '+(n.name||'')+' '+n.cid+' '+(n.model||'')).toLowerCase().includes(q));$('zigbeeSummary').textContent='Показано '+nodes.length+' из '+zigbeeData.nodes.length+' · имена сопоставлены: '+zigbeeData.nodes.filter(n=>n.cloud_id).length;const area=$('zigbeeNodes');area.replaceChildren();for(const n of nodes){const g=zigbeeData.gateways.find(g=>g.id===n.gateway_id),fresh=gatewayFresh(g);area.append(compactDevice({type:'zigbee',raw:n,name:n.display_name||n.name||'Узел '+n.cid,location:n.display_location||'',model:n.model,gateway:g,online:!!(fresh&&n.online===1),status:n.online===null?'Статус неизвестен':(fresh?'':'Последний статус: ')+(n.online?'В сети по данным хаба':'Не в сети по данным хаба')}))}}
async function loadZigbee(){liveEpoch++;zigbeeData=await api('zigbee');updateZigbeeCounts(zigbeeData);updateDeviceCounts();renderZigbee();if(!$('devices').hidden)renderDevices();if(isAdmin()&&!$('zigbee').hidden)await loadZigbeeObservations()}
let zigbeeObsBusy=false;
function diagnosticTests(kind){
 if(kind==='smoke')return [{event:'idle',label:'Ожидание без теста'},{event:'self_test',label:'Штатная кнопка TEST'}];
 if(kind==='water')return [{event:'dry',label:'Сухие контакты'},{event:'wet',label:'Проверка протечки по инструкции'}];
 const out=[];for(let b=1;b<=(kind==='scene2'?2:kind==='scene3'?3:0);b++)for(const [event,label] of [['click','одиночное'],['double_click','двойное'],['long_press','длительное']])out.push({event,button:b,label:'Кнопка '+b+' — '+label});return out;
}
function candidateLabel(kind,code){const [first,second]=code.split(':');return diagnosticLabel(kind,second?{button:Number(first),event:second}:{event:first})}
function diagnosticLabel(kind,t){return diagnosticTests(kind).find(x=>x.event===t?.event&&(x.button??null)===(t?.button??null))?.label||'Без контрольной метки'}
async function captureScene(n,test){if(zigbeeObsBusy||relayBusy)return;zigbeeObsBusy=true;liveEpoch++;$('zigbeeObsMessage').textContent='Приём сообщений от '+n.name+': '+diagnosticLabel(n.diagnostic_kind,test)+' · 12 секунд…';try{const r=await api('zigbee/'+encodeURIComponent(n.gateway_id)+'/capture-scenes',{cid:n.cid,test:test?{event:test.event,button:test.button??null}:null});const own=r.reports.filter(x=>x.cid===n.cid).length;$('zigbeeObsMessage').textContent='Сообщений от устройства: '+own+(own?' · метка оператора записана, смысл DP не подтверждён':' · сообщений нет; это не подтверждает отсутствие события.');}catch(e){$('zigbeeObsMessage').textContent=e.message}finally{try{await loadZigbeeObservations()}finally{zigbeeObsBusy=false}}}

async function loadZigbeeObservations(){try{const data=await api('zigbee-observations');const nodes=$('zigbeeObsNodes'),rows=$('zigbeeObsRows');nodes.replaceChildren();rows.replaceChildren();const candidates=$('zigbeeObsCandidates');candidates.replaceChildren();if(data.auto_reports_enabled===true)candidates.append(el('p','Фоновый приём в активных сеансах опроса включён. Это не непрерывная подписка на тревоги.','subtle'));for(const item of data.candidates||[]){const card=el('div',undefined,'tile');card.append(el('strong','Кандидаты DP: '+item.name),el('small','Только диагностическая гипотеза, не тревога и не команда.'));for(const c of item.codes||[])card.append(el('p',candidateLabel(item.diagnostic_kind,c.label)+' · DP '+c.dp+' = '+JSON.stringify(c.value)+' · повторов '+c.repeats+', контрастных '+c.contrasts));candidates.append(card)}for(const n of data.nodes){const card=el('div',undefined,'tile');card.append(el('strong',n.name),el('small',n.model||'Устройство'),el('p','Последнее чтение: '+formatStamp(n.read_at)),el('small','DP: '+JSON.stringify(n.dps||{})));button(card,'Прочитать DP',async()=>{if(zigbeeObsBusy)return;zigbeeObsBusy=true;try{$('zigbeeObsMessage').textContent='Читаем устройство…';await api('zigbee/'+encodeURIComponent(n.gateway_id)+'/read',{cid:n.cid});$('zigbeeObsMessage').textContent='Ответ получен и записан; назначение DP не подтверждено'}catch(e){$('zigbeeObsMessage').textContent=e.message}finally{zigbeeObsBusy=false;await loadZigbee();await loadZigbeeObservations()}});const tests=diagnosticTests(n.diagnostic_kind);const select=el('select');select.setAttribute('aria-label','Контрольное событие');select.append(el('option','Без контрольной метки'));for(const [i,t] of tests.entries()){const opt=el('option',t.label);opt.value=String(i);select.append(opt)}card.append(select);if(data.capture_enabled===true)button(card,'Приём на 12 сек.',async()=>captureScene(n,select.selectedIndex>0?tests[select.selectedIndex-1]:null));else card.append(el('small','Приём отключён настройкой сервера; доступно ручное чтение.'));nodes.append(card)}if(!data.nodes.length)nodes.append(el('p','Нет известных диагностических устройств'));for(const e of data.observations){const r=rows.insertRow();cell(r,outdoorFormat(e.ts));cell(r,e.name);const kind=cell(r,({baseline:'Первое наблюдение',unchanged:'Без изменений',changed:'Изменились значения DP',push_report:'Сообщение шлюза · не расшифровано',capture_empty:'Нет сообщений за окно',auto_report:'Фоновое наблюдение · не расшифровано'})[e.kind]||e.kind);if(e.operator_expected)kind.append(el('small','Метка оператора: '+diagnosticLabel(e.diagnostic_kind,e.operator_expected)));const values=cell(r,'');for(const [dp,v] of Object.entries(e.values)){const change=e.changes[dp];values.append(el('p','DP '+dp+': '+(change?.previous_known?JSON.stringify(change.previous)+' → ':'')+JSON.stringify(v)))}}
 if(!data.observations.length){const r=rows.insertRow();cell(r,'Нет наблюдений. Прочитайте DP устройства.').colSpan=4}
 }catch(e){$('zigbeeObsMessage').textContent=e.message}}
$('zigbeeObsRefresh').onclick=()=>run(loadZigbeeObservations);
const zigbeeKinds={sj:'Датчик протечки',ywbj:'Датчик дыма',kg:'Выключатель / реле',wxkg:'Кнопка сценариев',wsdcg:'Датчик температуры и влажности'};
function zigbeeProfile(n){$('zigbeeRawTable').replaceChildren(rawDPTable(n));const box=$('zigbeeProfile'),p=n.profile||{};box.replaceChildren();box.append(el('strong',p.title||zigbeeKinds[n.category]||'Тип не определён'),el('p','Категория Tuya: '+(n.category||'—')+' · модель: '+(n.model||'—')+' · Product ID: '+(n.product||'—')),el('small','Получено DP: '+Object.keys(n.dps||{}).length+' · последнее чтение: '+formatStamp(n.read_at)));const grid=zigbeeMetricGrid(n);if(grid.children.length)box.append(grid);box.append(el('p',zigbeeNotice(n),['smoke','water'].includes(p.kind)?'sensor-notice':'subtle'));if(p.expected?.length)box.append(el('small','Ожидаемые функции категории: '+p.expected.join(', ')));if(p.unmapped?.length)box.append(el('small','Не расшифрованы: '+p.unmapped.map(x=>'DP '+x).join(', ')));if(p.driver)box.append(el('small',driverStatus(p.driver),'subtle'));if(p.note)box.append(el('small',p.note));if(p.kind==='relay')box.append(zigbeeRelayPanel(n));if(p.source){const a=el('a','Источник описания');a.href=p.source;a.target='_blank';a.rel='noopener noreferrer';box.append(a)}}
function openZigbee(n){detailSettings($('zigbeeSettings'),deviceDescriptor(n,'zigbee'));$('zigbeeActionStatus').textContent='';zigbeeProfile(n);zigbeeSelected={did:n.gateway_id,cid:n.cid};$('zigbeeTitle').textContent=n.display_name||n.name||'Узел '+n.cid;$('zigbeeMeta').textContent='CID: '+n.cid+' · '+(n.model||'Модель не определена')+' · '+(n.display_location||'Расположение не задано');$('zigbeeReadStatus').textContent=n.read_result==='ok'?'Последнее чтение: '+formatStamp(n.read_at):n.read_result==='no_reply'?'Последний запрос без ответа':'Чтение ещё не проверено';$('zigbeeDps').textContent=Object.keys(n.dps||{}).length?JSON.stringify(n.dps,null,2):'Нет сохранённых DP';$('zigbeeDialog').showModal()}
$('zigbeeRefresh').onclick=()=>run(loadZigbee);$('zigbeeSearch').oninput=renderZigbee;$('zigbeeClose').onclick=()=>$('zigbeeDialog').close();
$('zigbeeRead').onclick=async()=>{if(!zigbeeSelected)return;const b=$('zigbeeRead');b.disabled=true;$('zigbeeReadStatus').textContent='Читаем состояние…';try{const r=await api('zigbee/'+encodeURIComponent(zigbeeSelected.did)+'/read',{cid:zigbeeSelected.cid});$('zigbeeDps').textContent=JSON.stringify(r.dps,null,2);$('zigbeeReadStatus').textContent='Локальный ответ подтверждён'}catch(e){$('zigbeeReadStatus').textContent=e.message+'; сохранённые значения не обновлены'}finally{b.disabled=false;await loadZigbee().catch(()=>{});if($('zigbeeDialog').open&&zigbeeSelected){const n=zigbeeData.nodes.find(n=>n.gateway_id===zigbeeSelected.did&&n.cid===zigbeeSelected.cid);if(n){zigbeeProfile(n);$('zigbeeDps').textContent=Object.keys(n.dps||{}).length?JSON.stringify(n.dps,null,2):'Нет сохранённых DP'}}}};
async function loadYandex(){const d=await api('yandex');$('yandexName').textContent=d.configured?'Настроенный локальный адрес':'Локальная диагностика';$('yandexAddress').textContent=d.configured?'IP: '+d.host+' · TCP '+d.port:'Локальный адрес не настроен';$('yandexCheck').disabled=!d.configured;await loadYandexAccount()}
function isYandexStation(d){const t=String(d?.type||'');return d?.station===true||t==='devices.types.smart_speaker.yandex.station'||t.startsWith('devices.types.smart_speaker.yandex.station.')}
function stationStatus(d){return d.state==='online'?'В сети по данным Яндекса':d.state==='offline'?'Не в сети по данным Яндекса':'Статус не подтверждён'}
async function stationToPlan(id){
 if(!isAdmin()||visibilityBusy||yandexLoading)return;
 const who=activeUser,d=yandexData.devices.find(x=>x.id===id&&isYandexStation(x));if(!d)return;
 if(!d.visible&&!await saveYandexVisibility(id,true))return;
 if(who!==activeUser||!isAdmin())return;
 await page('siteEditor');
 if(who===activeUser&&mobilePage==='siteEditor'&&!site.focusDevice('yandex:'+id))msg('Станция добавлена. Выберите её в списке устройств редактора плана.');
}
function renderYandexStations(){
 const box=$('yandexStations');box.replaceChildren();const rows=yandexData.devices.filter(isYandexStation);$('yandexStationsAddAll').hidden=!isAdmin();$('yandexStationsAddAll').disabled=visibilityBusy||yandexLoading||!rows.some(d=>!d.visible);
 $('yandexStationCount').textContent=rows.length+' · в общем списке '+rows.filter(d=>d.visible).length;
 for(const d of rows){
  const card=el('article',undefined,'tile');card.append(artworkHeading(deviceDescriptor(d,'yandex'),d.display_name||d.name),el('small',yandexDeviceType(d)),el('small',stationStatus(d)),el('small',(d.display_location||d.room||'Помещение не указано')+' · '+(d.visible?'В общем списке':'Не добавлена в общий список')),el('p','Функций, объявленных API: '+(d.functions||[]).length));
  button(card,'Функции и управление',()=>openYandexDevice(d));
  if(isAdmin()){
   const visible=el('button',d.visible?'Убрать из общего списка':'Добавить в общий список');visible.type='button';visible.disabled=visibilityBusy||yandexLoading;visible.onclick=()=>run(()=>saveYandexVisibility(d.id,!d.visible));card.append(visible);
   const map=el('button','Разместить на плане');map.type='button';map.disabled=visibilityBusy||yandexLoading;map.onclick=()=>run(()=>stationToPlan(d.id));card.append(map);
  }
  box.append(card)
 }
 if(!rows.length)box.append(el('p','В синхронизированном аккаунте станции не найдены.'));
}
async function addAllYandexStations(){
 if(!isAdmin()||visibilityBusy||yandexLoading)return;
 const who=activeUser,ids=yandexData.devices.filter(d=>isYandexStation(d)&&!d.visible).map(d=>d.id);
 let added=0;
 for(const id of ids){if(who!==activeUser||!isAdmin())return;if(!await saveYandexVisibility(id,true))break;added++}
 if(who===activeUser&&isAdmin())$('yandexSelectionStatus').textContent='Добавлено станций: '+added+' из '+ids.length;
}
$('yandexStationsAddAll').onclick=()=>run(addAllYandexStations);
function renderYandexSelection(){renderYandexStations();
 const a=yandexData,q=$('yandexSearch').value.trim().toLowerCase(),f=$('yandexVisibilityFilter').value;
 $('yandexSelectedCount').textContent='В общем списке: '+a.devices.filter(d=>d.visible===true).length+' из '+a.devices.length;
 const ds=a.devices.filter(d=>(!q||[d.display_name,d.display_location,d.name,d.room,d.type,d.device_info?.model,yandexDeviceType(d),d.id].join(' ').toLowerCase().includes(q))&&(f==='all'||(f==='selected'?d.visible:!d.visible))).sort((a,b)=>a.name.localeCompare(b.name,'ru')||a.id.localeCompare(b.id));
 $('yandexRows').replaceChildren();
 for(const d of ds){
  const r=$('yandexRows').insertRow(),c=cell(r,''),check=el('input');check.type='checkbox';check.className='yandex-visible';check.checked=d.visible===true;check.disabled=visibilityBusy||yandexLoading;check.setAttribute('aria-label','В общем списке: '+d.name+' '+(d.room||'')+' '+d.id.slice(-6));c.append(check);
  check.onchange=()=>saveYandexVisibility(d.id,check.checked);
  cell(r,'').append(deviceTitleButton(deviceDescriptor(d,'yandex'),(d.display_name||d.name)+((d.display_location||d.room)?' · '+(d.display_location||d.room):'')));cell(r,yandexDeviceType(d));const actions=cell(r,'');button(actions,'Открыть',()=>openYandexDevice(d));
 }
 if(!ds.length){const r=$('yandexRows').insertRow(),c=cell(r,a.devices.length?'Нет устройств по фильтру':'Нет импортированных устройств');c.colSpan=4}
}
async function saveYandexVisibility(id,visible){
 if(visibilityBusy||yandexLoading||!isAdmin())return false;
 const who=activeUser;visibilityBusy=true;yandexRevision++;renderYandexSelection();
 $('yandexSync').disabled=true;$('yandexSelectionStatus').textContent='Сохраняем выбор…';
 try{
  const result=await api('yandex/visibility',{cloud_id:id,visible});
  if(who!==activeUser||!isAdmin()||result.visible!==visible)return false;
  const d=yandexData.devices.find(d=>d.id===id);if(d)d.visible=result.visible;
  $('yandexSelectionStatus').textContent=result.visible?'Добавлено в общий список':'Убрано из общего списка';
  updateDeviceCounts();renderDevices();return true;
 }catch(e){$('yandexSelectionStatus').textContent='Не удалось сохранить: '+e.message;return false}
 finally{visibilityBusy=false;$('yandexSync').disabled=!yandexData.authorized;renderYandexSelection()}
}
async function loadYandexAccount(){
 if(visibilityBusy||yandexLoading)return;
 yandexLoading=true;yandexRevision++;
 try{const a=await api('yandex/account');yandexData=a;
 $('yandexAuthorizeControls').hidden=activeUser?.owner!==true;
 $('yandexAuthBadge').textContent=a.authorized?(a.scope?.includes('iot:control')?'Чтение и управление':'Только чтение'):'Не подключено';$('yandexAuthBadge').classList.toggle('online',a.authorized);$('yandexApiState').textContent=a.authorized?'Доступ сохранён':'Требуется авторизация';$('yandexApiState').className=a.authorized?'ok':'pending-text';$('yandexImportCount').textContent=a.checked_at?a.devices.length+' · '+formatStamp(a.checked_at):'Не импортированы';$('yandexEmpty').hidden=a.devices.length>0;
 updateDeviceCounts();renderDevices();renderYandexAuto()
 }finally{yandexLoading=false;$('yandexSync').disabled=!yandexData.authorized;renderYandexSelection()}
}
$('yandexSearch').oninput=renderYandexSelection;$('yandexVisibilityFilter').onchange=renderYandexSelection;
$('yandexSync').onclick=async()=>{if(visibilityBusy||yandexLoading)return;const b=$('yandexSync');b.disabled=true;yandexLoading=true;renderYandexSelection();$('yandexSyncStatus').textContent='Запрашиваем список…';try{const d=await api('yandex/sync',{});$('yandexSyncStatus').textContent='Получено устройств: '+d.count;yandexLoading=false;await loadYandexAccount()}catch(e){$('yandexSyncStatus').textContent=e.message}finally{yandexLoading=false;b.disabled=!yandexData.authorized;renderYandexSelection()}};
$('yandexCheck').onclick=async()=>{const b=$('yandexCheck');b.disabled=true;$('yandexStatus').textContent='Проверяем локальную сеть…';try{const d=await api('yandex/check',{});$('yandexTCP').textContent=d.tcp_reachable?'Доступен':'Нет ответа';$('yandexMDNS').textContent=d.mdns_reply?'Обнаружена':'Нет ответа';$('yandexTCP').classList.toggle('ok',d.tcp_reachable);$('yandexMDNS').classList.toggle('ok',d.mdns_reply);$('yandexReach').textContent=d.tcp_reachable||d.mdns_reply?'● Локальный ответ получен':'Нет локального ответа';$('yandexReach').classList.toggle('online',d.tcp_reachable||d.mdns_reply);$('yandexStatus').textContent='Проверено: '+formatStamp(d.checked_at)+'. Авторизация и управление не выполнялись.'}catch(e){$('yandexStatus').textContent=e.message}finally{b.disabled=false}};
async function cloudStatus(){const d=await api('cloud');$('cloudTotal').textContent=d.total;$('cloudKeyed').textContent=d.keyed;$('cloudSynced').textContent=d.synced;$('cloudProfiles').textContent=d.profiles;$('cloudLast').textContent=d.last_sync?'Последний импорт: '+formatStamp(d.last_sync):'Импорт ещё не выполнялся';}
$('cloudRefresh').onclick=()=>run(cloudStatus);
let qrExpiry=0;
function clearQR(){$('qrArea').hidden=true;$('userCode').value='';const c=$('qrCanvas');c.width=1;c.height=1;qrExpiry=0;}
$('qrForm').onsubmit=e=>{e.preventDefault();run(async()=>{const b=e.target.querySelector('button');b.disabled=true;try{clearQRCanvas();const d=await api('smartlife/start',{user_code:$('userCode').value.trim()});$('userCode').value='';const c=$('qrCanvas'),n=d.matrix.length,scale=6;c.hidden=false;c.width=n*scale;c.height=n*scale;const ctx=c.getContext('2d');ctx.fillStyle='white';ctx.fillRect(0,0,c.width,c.height);ctx.fillStyle='black';d.matrix.forEach((row,y)=>row.forEach((v,x)=>{if(v)ctx.fillRect(x*scale,y*scale,scale,scale)}));qrExpiry=Date.now()+d.expires_in*1000;$('qrArea').hidden=false;$('qrStatus').textContent='Ожидает подтверждения';}finally{b.disabled=false}})};
function clearQRCanvas(){$('qrArea').hidden=true;$('qrStatus').textContent='';}
$('qrFinish').onclick=async()=>{const b=$('qrFinish');b.disabled=true;$('qrStatus').textContent='Проверяем подтверждение и получаем список устройств. При задержке облака сервер повторит запрос…';try{const d=await api('smartlife/finish',{});if(d.state==='pending'){$('qrStatus').textContent='Tuya пока не подтвердила вход'+(d.code?' (код '+d.code+')':'')+'. Проверьте подтверждение в приложении.';return}clearQR();$('qrStatus').textContent='Получено: '+d.received+'; совпало: '+d.matched+'; ключей: '+d.keyed+'; не совпало: '+d.unmatched+'; Zigbee сопоставлено: '+(d.zigbee_matched||0)+'; без совпадения: '+(d.zigbee_unmatched||0);await cloudStatus();await loadDevices()}catch(e){$('qrStatus').textContent=e.message+' — повторите импорт или создайте новый QR.';}finally{b.disabled=false}};
$('qrCancel').onclick=()=>run(async()=>{await api('smartlife/cancel',{});clearQR();$('qrStatus').textContent='Отменено'});
setInterval(()=>{if(qrExpiry&&Date.now()>qrExpiry){qrExpiry=0;$('qrCanvas').hidden=true;if(!$('qrFinish').disabled)$('qrStatus').textContent='Срок QR истёк. Если подтверждали вход, можно повторить импорт.'}},1000);
function updateZigbeeCounts(d){$('navZigbeeCount').textContent=d.nodes.length;$('overviewZigbeeCount').textContent=d.nodes.length}
