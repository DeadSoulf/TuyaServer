let systemRefreshBusy=false,systemDiagnosticsUser=null,systemDiagnosticsAt=-Infinity;
async function systemStatusRead(path){for(let attempt=0;attempt<3;attempt++){const r=await fetch('/api/'+path,{cache:'no-store',signal:AbortSignal.timeout(5000)});if(r.status===429&&attempt<2){await new Promise(resolve=>setTimeout(resolve,300*(attempt+1)));continue}if(!r.ok){const e=Error('HTTP '+r.status);e.httpStatus=r.status;throw e}return r.json()}}
async function refreshSystem(){if(systemRefreshBusy)return;systemRefreshBusy=true;const who=activeUser;try{
let h;try{h=await systemStatusRead('health')}catch(e){systemDiagnosticsAt=-Infinity;if(who!==activeUser)return;const busy=e.httpStatus===429;const answered=!!e.httpStatus;$('serverText').textContent=busy?'Сервер: занят':answered?'Сервер: ошибка API':'Сервер: нет ответа';$('serverText').className='pending-text';$('overviewServer').textContent=busy?'Занят':answered?'Ошибка API':'Нет ответа';$('overviewServer').className='pending-text';$('databaseText').textContent='База: —';$('overviewDatabase').textContent='—';$('databaseText').className='';$('overviewDatabase').className='';return}
if(who!==activeUser)return;controlEnabled=h.control_enabled;$('serverText').textContent='Сервер: онлайн';$('serverText').className='ok';$('overviewServer').textContent='В сети';$('overviewServer').className='ok';$('overviewControl').textContent=h.control_enabled?'Разрешено по списку':'Заблокировано';
if(systemDiagnosticsUser!==who){systemDiagnosticsUser=who;systemDiagnosticsAt=-Infinity;}
if(isAdmin()&&performance.now()-systemDiagnosticsAt>=60000){systemDiagnosticsAt=performance.now();try{const d=await systemStatusRead('diagnostics');if(who!==activeUser)return;const ok=d.database==='ok';$('databaseText').textContent=ok?'База: OK':'База: ошибка';$('databaseText').className=ok?'ok':'pending-text';$('overviewDatabase').textContent=ok?'Исправна':'Ошибка';$('overviewDatabase').className=ok?'ok':'pending-text'}catch(e){systemDiagnosticsAt=-Infinity;if(who!==activeUser)return;$('databaseText').textContent=e.httpStatus===429?'База: проверяется':'База: —';$('overviewDatabase').textContent=e.httpStatus===429?'Проверяется':'—';$('databaseText').className='';$('overviewDatabase').className=''}}
try{await syncTimezone()}catch(e){/* Clock settings must not mark the server offline. */}
}finally{systemRefreshBusy=false}}
async function refreshZigbeeCounts(){try{updateZigbeeCounts(await api('zigbee'))}catch(e){$('navZigbeeCount').textContent='—';$('overviewZigbeeCount').textContent='—'}}
function updateClock(){const v=formatStamp(new Date(),{day:'2-digit',month:'2-digit',year:'numeric',hour:'2-digit',minute:'2-digit'});$('headerClock').textContent=v;$('timezoneNow').textContent=v}
updateClock();setInterval(updateClock,30000);
setInterval(()=>{if(!$('panel').hidden&&!document.hidden)refreshSystem()},10000);
$('menuToggle').onclick=()=>setMobileMenu(!$('nav').classList.contains('mobile-open'));
window.addEventListener('resize',()=>{if(matchMedia('(max-width:760px)').matches)positionMobileMenu();else setMobileMenu(false)});
window.addEventListener('keydown',e=>{if(e.key==='Escape'&&$('nav').classList.contains('mobile-open')){setMobileMenu(false);$('menuToggle').focus()}});
$('overviewRefresh').onclick=()=>run(async()=>{await loadDevices();await refreshZigbeeCounts();await refreshSystem();await loadOverviewLive(true);if(isAdmin()&&!$('overview').hidden)await site.open(true)});
document.querySelectorAll('[data-go]').forEach(b=>b.onclick=()=>run(()=>page(b.dataset.go)));
let energyData={devices:[]},energyRequest=0;
const ruUnit=u=>({'kWh':'кВт·ч','W':'Вт','V':'В','A':'А','Hz':'Гц'}[u]||u);
function energyNum(v){return typeof v==='number'&&Number.isFinite(v)?v.toLocaleString('ru-RU',{maximumFractionDigits:3}):'—'}
function energyOption(select,value,label){const o=el('option',label);o.value=value;select.append(o)}
function energyDevice(){return energyData.devices.find(d=>d.id===$('energyDevice').value)}
function fillEnergyMetrics(prior){const d=energyDevice(),sel=$('energyMetric');sel.replaceChildren();for(const m of d?.metrics||[])energyOption(sel,m.id,m.label+' · '+ruUnit(m.unit)+(m.has_data?'':' (нет истории)'));if(d?.metrics.some(m=>m.id===prior))sel.value=prior;else if(d?.metrics.some(m=>m.id==='usage'))sel.value='usage'}
function energyStat(label,value){const t=el('div',undefined,'energy-stat');t.append(el('small',label),el('strong',value));return t}
function energySVG(name,attrs={},text){const n=document.createElementNS('http://www.w3.org/2000/svg',name);for(const [k,v] of Object.entries(attrs))n.setAttribute(k,String(v));if(text!==undefined)n.textContent=text;return n}
function drawEnergy(h,chartId='energyChart',plotId='energyPlot'){
 const svg=$(chartId);svg.replaceChildren();$(plotId).hidden=!h.points.length;if(!h.points.length)return;
 const W=800,H=300,L=72,R=20,T=18,B=43,iw=W-L-R,ih=H-T-B;
 const values=h.points.map(p=>p.value).filter(Number.isFinite);if(!values.length){$(plotId).hidden=true;return}
 let ymin=Math.min(...values),ymax=Math.max(...values);if(h.metric.id==='usage')ymin=0;if(ymin===ymax){const pad=Math.max(Math.abs(ymax)*.05,0.1);ymin-=pad;ymax+=pad;if(h.metric.id==='usage')ymin=0}
 const x=t=>L+Math.max(0,Math.min(1,(t-h.start)/(h.end-h.start)))*iw,y=v=>T+(ymax-v)/(ymax-ymin)*ih;
 for(let i=0;i<=4;i++){const v=ymin+(ymax-ymin)*i/4,yy=y(v);svg.append(energySVG('line',{x1:L,y1:yy,x2:W-R,y2:yy,stroke:'#334155','stroke-width':1}),energySVG('text',{x:L-8,y:yy+4,'text-anchor':'end',fill:'#94a3b8','font-size':12},energyNum(v)))}
 for(let i=0;i<=4;i++){const ts=h.start+(h.end-h.start)*i/4,xx=x(ts),date=new Date(ts*1000),label=h.period==='day'?formatStamp(date,{hour:'2-digit',minute:'2-digit'}):formatStamp(date,{day:'2-digit',month:'2-digit'});svg.append(energySVG('text',{x:xx,y:H-16,'text-anchor':i===0?'start':i===4?'end':'middle',fill:'#94a3b8','font-size':12},label))}
 let prior=null;
 for(const p of h.points){if(!Number.isFinite(p.value))continue;const xx=x(p.bucket+h.bucket/2),yy=y(p.value);
 if(h.metric.id==='usage'){const w=Math.max(1,iw*h.bucket/(h.end-h.start)*.7);svg.append(energySVG('rect',{x:Math.max(L,xx-w/2),y:yy,width:Math.min(w,W-R-Math.max(L,xx-w/2)),height:Math.max(1,y(0)-yy),fill:'#e4bd78',rx:2}))}
 else{if(prior&&p.bucket-prior.bucket===h.bucket)svg.append(energySVG('line',{x1:x(prior.bucket+h.bucket/2),y1:y(prior.value),x2:xx,y2:yy,stroke:chartId==='climateChart'?'#8ee3b5':'#e4bd78','stroke-width':2.5}));svg.append(energySVG('circle',{cx:xx,cy:yy,r:2.5,fill:chartId==='climateChart'?'#8ee3b5':'#e4bd78'}))}
 prior=p;
 }
}
async function loadEnergyHistory(){
 const d=energyDevice(),metric=$('energyMetric').value,period=$('energyPeriod').value,req=++energyRequest;
 $('energyStats').replaceChildren();$('energyPlot').hidden=true;$('energyCoverage').textContent='';$('energyMethod').textContent=d?(d.method==='power_estimate'?'Расход — приблизительная оценка по мощности.':'Расход — разница накопительного счётчика. Устройства не суммируются.'):'';
 if(!d||!metric){$('energyStatus').textContent='Нет доступных счётчиков';return}
 $('energyStatus').textContent='Загружаем историю…';
 try{const h=await api('energy/history?'+new URLSearchParams({did:d.id,metric,period}));if(req!==energyRequest)return;
 const s=h.summary,u=ruUnit(h.metric.unit),val=v=>energyNum(v)+(typeof v==='number'?' '+u:'');
 if(metric==='usage')$('energyStats').append(energyStat('Расход за измеренные интервалы',val(s.total)),energyStat('Интервалов',String(s.count)),energyStat('Учтено времени',energyNum(s.covered_seconds/3600)+' ч'));
 else $('energyStats').append(energyStat('Последнее',val(s.last)),energyStat('Минимум',val(s.min)),energyStat('Максимум',val(s.max)),energyStat('Среднее',val(s.average)));
 $('energyStatus').textContent=s.count?'Записей: '+s.count+' · '+(metric==='usage'?'сумма по интервалу':'среднее по интервалу'):'История пока отсутствует. Нужны новые измерения.';
 if(s.first_ts)$('energyCoverage').textContent='Записи: '+formatStamp(s.first_ts)+' — '+formatStamp(s.last_ts)+(metric==='usage'?' · неучтённые периоды не считаются нулевым расходом.':'');
 drawEnergy(h);
 }catch(e){if(req===energyRequest)$('energyStatus').textContent=e.message}
}
let topology=null,topologyDraft=null,topologyDirty=false,topologyBusy=false,topologyReq=0,consumptionData=null,balanceReq=0;
function topologyName(id){return topology?.devices.find(d=>d.id===id)?.name||'Недоступный счётчик'}
function topologyCopy(t){return {root_id:t.root_id,parents:{...t.parents},revision:t.revision}}
function topologyValidate(){
 const t=topologyDraft,ids=new Set(topology.devices.map(d=>d.id));if(!t.root_id)return Object.keys(t.parents).length?'Выберите основной ввод':'';
 if(!ids.has(t.root_id))return 'Основной ввод отсутствует в реестре';
 for(const child of Object.keys(t.parents)){let cur=child,seen=new Set();while(cur!==t.root_id){if(seen.has(cur))return 'Циклическая связь: '+topologyName(child);seen.add(cur);if(!ids.has(cur))return 'Счётчик отсутствует в реестре';cur=t.parents[cur];if(!cur)return 'Ветвь «'+topologyName(child)+'» не подключена к вводу';}}
 return ''
}
function renderTopologyTree(){
 const area=$('topologyTree');area.replaceChildren();$('topologyTreeTitle').textContent=topologyDirty?'Дерево потребления · черновик':'Дерево потребления';
 const t=topologyDraft;if(!t?.root_id){area.append(el('p','Выберите основной ввод'));$('topologyUnassigned').textContent='';return}
 const visited=new Set(),children={};for(const [child,parent] of Object.entries(t.parents))(children[parent]??=[]).push(child);
 function branch(id,depth){if(visited.has(id))return;visited.add(id);const box=el('div',undefined,'topology-branch'),row=el('div',undefined,'topology-node');row.append(artworkImage(energyData.devices.find(d=>d.id===id)||{kind:'smart_meter'}),el('strong',id===t.root_id?'Основной ввод · '+topologyName(id):topologyName(id)));const today=consumptionData?.devices.find(d=>d.id===id)?.periods.today;if(today?.count)row.append(el('span',energyNum(today.kwh)+' кВт·ч сегодня','subtle'));box.append(row);for(const child of (children[id]||[]).sort((a,b)=>topologyName(a).localeCompare(topologyName(b),'ru')))box.append(branch(child,depth+1));return box}
 area.append(branch(t.root_id,0));const other=topology.devices.filter(d=>!visited.has(d.id));$('topologyUnassigned').textContent=other.length?'Вне схемы: '+other.map(d=>d.name).join(', '):'Все счётчики входят в схему.'
}
function renderTopology(){
 if(!topology||!topologyDraft)return;const t=topologyDraft,root=$('topologyRoot'),rows=$('topologyRows');
 root.replaceChildren();energyOption(root,'','Не выбран');for(const d of topology.devices)energyOption(root,d.id,d.name+' · '+d.model);root.value=t.root_id||'';root.disabled=topologyBusy;
 rows.replaceChildren();for(const d of topology.devices){const r=rows.insertRow();cell(r,d.name);const c=cell(r,'');if(d.id===t.root_id){c.append(el('strong','Основной ввод'));continue}const sel=el('select');sel.setAttribute('aria-label','Подключено после: '+d.name);energyOption(sel,'','Не в схеме');for(const parent of topology.devices)if(parent.id!==d.id)energyOption(sel,parent.id,parent.name);sel.value=t.parents[d.id]||'';sel.disabled=topologyBusy||!t.root_id;sel.onchange=()=>{if(sel.value)t.parents[d.id]=sel.value;else delete t.parents[d.id];topologyDirty=true;renderTopology()};c.append(sel)}
 const error=topologyValidate();$('topologyStatus').textContent=topologyDirty?'Есть несохранённые изменения':topology.root_id?'Схема сохранена':'Схема не настроена';$('topologyMessage').textContent=error||'';$('topologySave').disabled=!topologyDirty||!!error||topologyBusy;$('topologyReset').disabled=!topologyDirty||topologyBusy;renderTopologyTree()
}
$('topologyRoot').onchange=()=>{if(!topologyDraft)return;const root=$('topologyRoot').value||null;topologyDraft.root_id=root;if(root)delete topologyDraft.parents[root];else topologyDraft.parents={};topologyDirty=true;renderTopology()};
$('topologyReset').onclick=()=>{if(!topology)return;topologyDraft=topologyCopy(topology);topologyDirty=false;renderTopology()};
$('topologySave').onclick=async()=>{if(topologyBusy||!topologyDirty||topologyValidate())return;topologyBusy=true;topologyReq++;renderTopology();try{topology=await api('energy/topology',topologyDraft);topologyDraft=topologyCopy(topology);topologyDirty=false;await loadBalance();await loadOutdoor()}catch(e){$('topologyMessage').textContent=e.message;return}finally{topologyBusy=false;const msg=$('topologyMessage').textContent;renderTopology();if(msg)$('topologyMessage').textContent=msg}};
async function loadTopology(){if(topologyDirty||topologyBusy)return;const req=++topologyReq;try{const t=await api('energy/topology');if(req!==topologyReq||topologyDirty||topologyBusy)return;topology=t;topologyDraft=topologyCopy(t);renderTopology();await loadBalance()}catch(e){$('topologyMessage').textContent=e.message}}
function renderTopologyTotal(){const area=$('topologyTotal');area.replaceChildren();if(!topology?.root_id)return;const d=consumptionData?.devices.find(d=>d.id===topology.root_id),key=$('balancePeriod').value,p=d?.periods[key];area.append(energyStat('Общий расход · '+topologyName(topology.root_id),p?.count?energyNum(p.kwh)+' кВт·ч':'—'),energyStat('Учтено по вводу',p?.count?energyNum(p.covered_seconds/3600)+' ч':'—'))}
async function loadBalance(){
 const req=++balanceReq,body=$('balanceRows'),info=$('balanceInfo');renderTopologyTotal();body.replaceChildren();
 if(!topology?.root_id){info.textContent='Сначала сохраните схему потребления.';return}
 try{const b=await api('energy/balance?'+new URLSearchParams({period:$('balancePeriod').value}));if(req!==balanceReq)return;
 if(b.revision!==topology.revision||!b.valid){info.textContent='Схема изменилась или содержит недоступные счётчики. Обновите страницу.';return}
 info.textContent='Баланс текущей схемы с '+formatStamp(b.start)+'. '+(!b.rows.length?'Нет дочерних линий.':'Только общие интервалы, приблизительное распределение внутри интервалов.');
 for(const r of b.rows){const row=body.insertRow(),v=r.balance;cell(row,topologyName(r.id));cell(row,v?energyNum(v.parent_kwh)+' кВт·ч':'—');const c=cell(row,v?energyNum(v.children_kwh)+' кВт·ч':'—');c.append(el('small',r.children.map(topologyName).join(', ')));const rem=cell(row,v?energyNum(v.remaining_kwh)+' кВт·ч':'—');if(v&&v.remaining_kwh<0)rem.append(el('small','Расхождение','sensor-notice'));cell(row,v?energyNum(v.covered_seconds/3600)+' ч':'Нет общих данных')}
 }catch(e){if(req===balanceReq)info.textContent='Не удалось получить баланс: '+e.message}
}
$('balancePeriod').onchange=loadBalance;
async function loadConsumption(){
 const body=$('consumptionRows'),status=$('consumptionStatus');
 try{const a=await api('energy/cost');consumptionData=a;obsCostRender();obsRankRender();body.replaceChildren();for(const d of a.devices){const row=body.insertRow();cell(row,'').append(artworkImage(d),el('span',d.name+(d.method==='power_estimate'?' (оценка)':'')));for(const k of ['today','month','year']){const p=d.periods[k],c=cell(row,'');c.append(el('strong',p.count?energyNum(p.kwh)+' кВт·ч':'—'),el('small',p.count?'Учтено '+energyNum(p.covered_seconds/3600)+' ч':'Нет завершённых интервалов'));}}status.textContent='Учтены только интервалы целиком внутри календарного периода. Неполное покрытие — не нулевой расход.';if(topologyDraft)renderTopologyTree();renderTopologyTotal()}catch(e){consumptionData=null;obsCostRender();obsRankRender();status.textContent='Не удалось обновить статистику: '+e.message}
}
let outdoorData=null,outdoorEditing=null,outdoorBusy=false,outdoorReq=0,outdoorLoaded=false;
function outdoorFormat(ts){return formatStamp(ts)}
function outdoorKwh(v){return typeof v==='number'?energyNum(v)+' кВт·ч':'—'}
function outdoorHours(s){return energyNum(s/3600)+' ч'}
function outdoorDiff(c){return c?.status==='complete'?((c.difference_kwh>0?'+':'')+outdoorKwh(c.difference_kwh)+(c.difference_percent===null?'':' · '+(c.difference_percent>0?'+':'')+energyNum(c.difference_percent)+' %')):'—'}
function outdoorInfo(c){if(!c)return 'Нужно второе показание для сверки.';if(c.status==='root_changed')return 'Основной ввод изменился между записями — сравнение невозможно.';if(c.status==='missing_phase')return 'У предыдущей записи нет фазного показания.';if(c.status==='complete')return 'Покрыт весь контрольный период'+(c.estimated?' · расход на границах или по мощности оценочный.':'.');if(c.status==='partial')return 'Покрытие неполное: внутренний расход указан только за измеренную часть. Сверка недоступна.';return 'Нет данных внутреннего счётчика за этот период.'}
const outdoorFields=['outdoorA','outdoorB','outdoorC'],outdoorKeys=['phase_a','phase_b','phase_c'];
function outdoorSum(){const values=outdoorFields.map(id=>$(id).value);$('outdoorSum').textContent=values.every(v=>v.trim()!==''&&Number.isFinite(Number(v))&&Number(v)>=0)?energyNum(values.reduce((a,v)=>a+Number(v),0)):'—'}
for(const id of outdoorFields)$(id).oninput=outdoorSum;
function renderOutdoorPhases(latest){const rows=$('outdoorPhases');rows.replaceChildren();for(const [i,phase] of ['A','B','C'].entries()){const tr=rows.insertRow(),c=latest?.phase_comparison?.[phase];cell(tr,phase);cell(tr,outdoorKwh(latest?.[outdoorKeys[i]]));cell(tr,outdoorKwh(c?.outdoor_kwh));const internal=cell(tr,outdoorKwh(c?.internal_kwh));if(c?.status==='partial')internal.append(el('small','Только измеренная часть'));if(c?.estimated&&c.internal_kwh!==null)internal.append(el('small','Оценка'));cell(tr,outdoorDiff(c));const cov=cell(tr,c?outdoorHours(c.covered_seconds)+' / '+outdoorHours(c.duration_seconds):'—');if(c&&c.status!=='complete')cov.append(el('small',outdoorInfo(c)))}}
function renderOutdoor(){
 if(!outdoorData)return;
 const d=outdoorData,rows=$('outdoorRows'),stats=$('outdoorStats');rows.replaceChildren();stats.replaceChildren();
 $('outdoorRoot').textContent=d.root_name?'Сверка с вводом: '+d.root_name:'Сначала выберите основной ввод в схеме';
 $('outdoorTime').max=d.local_now;
 if(!outdoorLoaded){$('outdoorTime').value=d.local_now;outdoorLoaded=true}
 $('outdoorSave').disabled=outdoorBusy||(!d.root_id&&!outdoorEditing);
 $('outdoorSave').textContent=outdoorEditing?'Сохранить исправление':'Записать показание';
 $('outdoorCancel').hidden=!outdoorEditing;$('outdoorCancel').disabled=outdoorBusy;
 const latest=d.readings[0],c=latest?.comparison;renderOutdoorPhases(latest);outdoorSum();
 if(latest){stats.append(energyStat('Последнее уличное показание',outdoorKwh(latest.kwh)),energyStat('Расход на улице',outdoorKwh(c?.outdoor_kwh)),energyStat(c?.status==='partial'?'Внутренний расход (часть)':'Внутренний расход',outdoorKwh(c?.internal_kwh)),energyStat('Расхождение',outdoorDiff(c)))}
 $('outdoorComparisonInfo').textContent=latest?(c?outdoorFormat(c.start)+' — '+outdoorFormat(c.end)+'. ':'')+outdoorInfo(c):'Контрольных показаний ещё нет. Введите первое.';
 for(const r of d.readings){const tr=rows.insertRow(),c=r.comparison;cell(tr,outdoorFormat(r.ts));const reading=cell(tr,outdoorKwh(r.kwh));for(const [i,phase] of ['A','B','C'].entries())reading.append(el('small',phase+': '+outdoorKwh(r[outdoorKeys[i]])));cell(tr,outdoorKwh(c?.outdoor_kwh));const internal=cell(tr,outdoorKwh(c?.internal_kwh));if(c?.status==='partial')internal.append(el('small','Только измеренная часть'));if(c?.estimated&&c?.internal_kwh!==null)internal.append(el('small','Оценка'));cell(tr,outdoorDiff(c));const cov=cell(tr,c?outdoorHours(c.covered_seconds)+' / '+outdoorHours(c.duration_seconds):'—');if(c&&c.status!=='complete')cov.append(el('small',outdoorInfo(c)));cell(tr,r.note||'—');button(cell(tr,''),'Изменить',async()=>{if(outdoorBusy)return;outdoorEditing=r.id;$('outdoorTime').value=r.local_time;for(const [i,id] of outdoorFields.entries())$(id).value=r[outdoorKeys[i]]??'';$('outdoorNote').value=r.note;$('outdoorMessage').textContent='Исправление записи от '+outdoorFormat(r.ts);renderOutdoor();setSubtab('energy','Outdoor');$('outdoorTime').focus()})}
 if(!d.readings.length){const tr=rows.insertRow(),td=cell(tr,'Нет записей');td.colSpan=8}
 if(d.has_more){const tr=rows.insertRow(),td=cell(tr,'Показаны последние 100 записей. Более ранние записи сохранены.');td.colSpan=8}
}
async function loadOutdoor(){if(outdoorBusy)return;const req=++outdoorReq;try{const d=await api('energy/outdoor');if(req!==outdoorReq||outdoorBusy)return;if(outdoorData&&outdoorData.timezone!==d.timezone){outdoorLoaded=false;outdoorEditing=null;$('outdoorMessage').textContent='Настройка времени изменена. Проверьте дату перед сохранением.'}houseTimezone=d.timezone;updateClock();outdoorData=d;renderOutdoor()}catch(e){if(req===outdoorReq)$('outdoorMessage').textContent=e.message}}
function resetOutdoor(){outdoorEditing=null;$('outdoorTime').value=outdoorData?.local_now||'';for(const id of outdoorFields)$(id).value='';$('outdoorNote').value='';renderOutdoor()}
$('outdoorCancel').onclick=()=>{resetOutdoor();$('outdoorMessage').textContent='Изменение отменено'};
$('outdoorNow').onclick=async()=>{if(outdoorBusy)return;await loadOutdoor();if(outdoorData)$('outdoorTime').value=outdoorData.local_now};
$('outdoorSave').onclick=async()=>{if(outdoorBusy||!outdoorData)return;const time=$('outdoorTime'),note=$('outdoorNote'),inputs=outdoorFields.map(id=>$(id));if(!time.reportValidity()||inputs.some(x=>!x.reportValidity()))return;const values=inputs.map(x=>Number(x.value));if(inputs.some(x=>!x.value.trim())||values.some(v=>!Number.isFinite(v)||v<0))return;if(outdoorEditing&&!confirm('Сохранить исправление контрольного показания?'))return;outdoorBusy=true;outdoorReq++;renderOutdoor();try{await api('energy/outdoor',{local_time:time.value,timezone:outdoorData.timezone,phase_a:values[0],phase_b:values[1],phase_c:values[2],note:note.value,reading_id:outdoorEditing});outdoorEditing=null;for(const x of inputs)x.value='';note.value='';outdoorLoaded=false;$('outdoorMessage').textContent='Показания трёх фаз сохранены';}catch(e){$('outdoorMessage').textContent=e.message}finally{outdoorBusy=false;renderOutdoor();await loadOutdoor()}};
async function loadEnergy(){const prior=$('energyDevice').value,m=$('energyMetric').value;energyData=await api('energy');const sel=$('energyDevice');sel.replaceChildren();for(const d of energyData.devices)energyOption(sel,d.id,d.name+' · '+d.model);if(energyData.devices.some(d=>d.id===prior))sel.value=prior;fillEnergyMetrics(m);obsPowerMeterOptions();await Promise.all([loadEnergyHistory(),loadConsumption(),obsLoadPowerHistory()]);if(isAdmin()){await loadTopology();await loadOutdoor()}}
$('energyDevice').onchange=()=>{fillEnergyMetrics('usage');loadEnergyHistory()};$('energyMetric').onchange=loadEnergyHistory;$('energyPeriod').onchange=loadEnergyHistory;$('energyRefresh').onclick=()=>run(loadEnergy);
setInterval(()=>{if(!$('panel').hidden&&!document.hidden&&!$('energy').hidden)loadEnergy().catch(()=>{})},60000);
let climateData={devices:[]},climateRequest=0,climateLoading=false;
function climateDevice(){return climateData.devices.find(d=>d.id===$('climateDevice').value)}
function climateMetricOptions(prior){const d=climateDevice(),sel=$('climateMetric');sel.replaceChildren();for(const m of d?.metrics||[])energyOption(sel,m.id,m.label+(m.has_data?'':' (нет истории)'));if(d?.metrics.some(m=>m.id===prior))sel.value=prior}
function climateAge(m){if(m.source_ts===null||m.source_ts===undefined)return 'Время измерения неизвестно';if(m.age_seconds<0)return 'Некорректное время источника';const mins=Math.floor(m.age_seconds/60);return (mins>30?'Устарело · ':'')+(mins>=1440?Math.floor(mins/1440)+' дн. назад':mins>=60?Math.floor(mins/60)+' ч назад':mins+' мин. назад')}
function obsClimateSummary(data){const box=$('obsClimateSummary');box.replaceChildren();const all=(data.devices||[]).flatMap(d=>d.metrics||[]);for(const [id,label,unit] of [['temperature','Средняя температура','°C'],['humidity','Средняя влажность','%'],['co2','Средний CO₂','ppm']]){const ms=all.filter(m=>m.id===id&&m.source_ts!==null&&m.source_ts!==undefined&&Number.isFinite(m.age_seconds)&&m.age_seconds>=0&&m.age_seconds<=1800&&Number.isFinite(m.current));uiTile(box,label,ms.length?energyNum(ms.reduce((sum,m)=>sum+m.current,0)/ms.length)+' '+unit:'—')}uiTile(box,'Датчики',String((data.devices||[]).length))}
function renderClimateCards(){obsClimateSummary(climateData);const area=$('climateCards');area.replaceChildren();for(const d of climateData.devices){const t=el('article',undefined,'device-card'),g=el('div',undefined,'metrics');t.append(artworkHeading({...d,kind:'climate'},d.name),el('small',d.source));for(const m of d.metrics){const a=el('div',undefined,'metric');a.append(el('small',m.label),el('strong',energyNum(m.current)+(m.current===null?'':' '+m.unit)),el('small',climateAge(m)));g.append(a)}t.append(g);button(t,'История',async()=>{$('climateDevice').value=d.id;climateMetricOptions('temperature');await loadClimateHistory()});area.append(t)}}
async function loadClimateHistory(){
 const d=climateDevice(),metric=$('climateMetric').value,period=$('climatePeriod').value,req=++climateRequest;
 $('climateStats').replaceChildren();$('climatePlot').hidden=true;$('climateCoverage').textContent='';
 if(!d||!metric){$('climateStatus').textContent='Нет датчиков с доступными показаниями';return}
 $('climateStatus').textContent='Загружаем историю…';
 try{const h=await api('climate/history?'+new URLSearchParams({did:d.id,metric,period}));if(req!==climateRequest)return;const s=h.summary,u=h.metric.unit,val=v=>energyNum(v)+(typeof v==='number'?' '+u:'');$('climateStats').append(energyStat('Последнее записанное',val(s.last)),energyStat('Минимум',val(s.min)),energyStat('Максимум',val(s.max)),energyStat('Среднее',val(s.average)));$('climateStatus').textContent=s.count?'Измерений: '+s.count:'Нет измерений в выбранном периоде';if(s.first_ts)$('climateCoverage').textContent='Записи: '+formatStamp(s.first_ts)+' — '+formatStamp(s.last_ts)+' · Среднее по измерениям, а не по времени.';drawEnergy(h,'climateChart','climatePlot')}catch(e){if(req===climateRequest)$('climateStatus').textContent=e.message}
}
async function loadClimate(){if(climateLoading)return;climateLoading=true;try{const prior=$('climateDevice').value,m=$('climateMetric').value;climateData=await api('climate');const sel=$('climateDevice');sel.replaceChildren();for(const d of climateData.devices)energyOption(sel,d.id,d.name+' · '+d.source);if(climateData.devices.some(d=>d.id===prior))sel.value=prior;climateMetricOptions(m||'temperature');renderClimateCards();await loadClimateHistory()}finally{climateLoading=false}}
$('climateDevice').onchange=()=>{climateMetricOptions('temperature');loadClimateHistory()};$('climateMetric').onchange=loadClimateHistory;$('climatePeriod').onchange=loadClimateHistory;$('climateRefresh').onclick=()=>run(loadClimate);
setInterval(()=>{if(!$('panel').hidden&&!document.hidden&&!$('climate').hidden)loadClimate().catch(()=>{})},60000);
