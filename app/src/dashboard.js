
let liveBusy=false,liveEpoch=0,liveFailures=0;
function liveView(){return !$('devices').hidden||!$('zigbee').hidden||!$('overview').hidden||obsEnergyVisible()}
function liveCanRun(){return !$('panel').hidden&&!document.hidden&&liveView()&&!loadingDevices&&!favoriteBusy&&!relayBusy&&!zigbeeObsBusy&&!document.querySelector('dialog[open]')&&!document.querySelector('.compact-card button:disabled:not(.favorite-star),.device-menu button:disabled')}
function patchLiveCards(){
 const all=new Map(combinedInventory().map(d=>[orderKey(d),d]));
 for(const area of [$('deviceCards'),$('zigbeeNodes'),$('favoriteCards')]){
  if(area.closest('.page')?.hidden||area.hidden)continue;
  for(const card of area.querySelectorAll('[data-live-key]')){
   const d=all.get(card.dataset.liveKey),old=card.querySelector('.card-live-body');if(!d){card.remove();continue}if(!old)continue;
   // Keep the card header/menu intact and preserve keyboard focus on the control.
   const focused=old.contains(document.activeElement)&&document.activeElement?.matches('button');
   const next=cardLiveBody(d);
   if(old.dataset.liveSignature!==next.dataset.liveSignature){
    old.replaceWith(next);
    if(focused)(next.querySelector('.relay-power')||next.querySelector('button')||card.querySelector('summary'))?.focus({preventScroll:true});
   }
  }
 }
}
async function liveTick(){
 if(liveBusy||!liveCanRun())return;
 liveBusy=true;const epoch=liveEpoch;
 try{
  const data=await api('cards/live');
  if(epoch!==liveEpoch||!liveCanRun())return;
  deviceData=data.wifi;zigbeeData=data.zigbee;updateDeviceCounts();updateZigbeeCounts(zigbeeData);patchLiveCards();obsLivePowerRender(true);obsUpdateDeviceStats();
  if(liveFailures>=3&&$('deviceInventoryWarning').textContent==='Нет свежего ответа сервера. Показаны последние данные.')$('deviceInventoryWarning').hidden=true;
  liveFailures=0;
 }catch(e){obsLivePowerRender(false);liveFailures++;if(liveFailures>=3&&!$('devices').hidden){$('deviceInventoryWarning').hidden=false;$('deviceInventoryWarning').textContent='Нет свежего ответа сервера. Показаны последние данные.'}}
 finally{liveBusy=false}
}
setInterval(liveTick,1000);
setInterval(()=>{if(!liveBusy&&liveCanRun()&&!obsEnergyVisible()&&!document.querySelector('.device-menu[open]')&&!document.activeElement?.closest('.compact-card')){if(!$('zigbee').hidden)loadZigbee().catch(()=>{});else loadDevices().catch(()=>{})}},30000);


// UI 3 overview: existing ACL-protected endpoints; no additional one-second polling.
let overviewSeq=0,overviewHistorySeq=0,overviewBusy=false,overviewLast=0,overviewConsumption=null,overviewMeterList=[];
function overviewVisible(){return !!activeUser&&!$('panel').hidden&&!$('overview').hidden&&!document.hidden}
function renderOverviewRooms(all){
 const box=$('overviewRooms'),groups=new Map();for(const d of all){const key=d.location||'';const count=groups.get(key)||{all:0,online:0};count.all++;if(d.online)count.online++;groups.set(key,count)}
 box.replaceChildren();for(const [name,count] of [...groups.entries()].sort((a,b)=>a[0].localeCompare(b[0],'ru'))){
  const b=el('button',undefined,'overview-room');b.type='button';b.append(el('b',name||'Без комнаты'),el('small',count.all+' устр. · '+count.online+' локально на связи'));
  b.onclick=()=>run(async()=>{favoriteOnly=false;$('deviceSearch').value='';$('deviceFilter').value='all';$('deviceTransport').value='all';await page('devices');if($('devices').hidden)return;$('deviceLocation').value=name?'loc:'+name:'__unassigned__';renderDevices()});box.append(b)
 }if(!groups.size)box.append(el('p','Нет доступных устройств.','subtle'));
}
function overviewClimateRender(data){
 const box=$('overviewClimateCards');box.replaceChildren();for(const d of data.devices||[]){const card=el('div',undefined,'overview-reading');card.append(artworkImage({...d,kind:'climate'}),el('b',d.name),el('small',d.source));for(const m of d.metrics||[]){const val=typeof m.current==='number'&&Number.isFinite(m.current)?energyNum(m.current)+' '+m.unit:'—';card.append(el('strong',val),el('small',m.label+' · '+climateAge(m)))}box.append(card)}$('overviewClimateStatus').textContent=box.childElementCount?'Последние доступные измерения':'Нет доступных датчиков климата';
}
function overviewTodayRender(){
 obsLivePowerRender(false);
 const d=overviewConsumption?.devices?.find(x=>x.id===$('overviewMeter').value),p=d?.periods?.today;
 $('overviewToday').textContent=p?.count?energyNum(p.kwh)+' кВт·ч':'—';
 $('overviewTodayCoverage').textContent=p?.count?'Учтено '+energyNum(p.covered_seconds/3600)+' ч':'Нет учтённых интервалов';
}
async function overviewHistory(){
 const id=$('overviewMeter').value,period=$('overviewPeriod').value,n=++overviewHistorySeq,account=activeUser;overviewTodayRender();
 $('overviewPeriodUsage').textContent='—';$('overviewPeriodCoverage').textContent='';$('overviewEnergyPlot').hidden=true;$('overviewEnergyChart').replaceChildren();
 if(!id){$('overviewEnergyStatus').textContent='Нет доступных счётчиков';return}
 $('overviewEnergyStatus').textContent='Загрузка истории…';
 try{const h=await api('energy/history?'+new URLSearchParams({did:id,metric:'usage',period}));if(n!==overviewHistorySeq||account!==activeUser||!overviewVisible())return;
  const s=h.summary;$('overviewPeriodUsage').textContent=s.count?energyNum(s.total)+' кВт·ч':'—';
  $('overviewPeriodCoverage').textContent=s.count?'Учтено '+energyNum(s.covered_seconds/3600)+' ч':'Нет учтённых интервалов';
  $('overviewEnergyStatus').textContent=s.count?(h.device.method==='power_estimate'?'Оценка по мощности · ':'Разница счётчика · ')+'только учтённые интервалы':'История пока отсутствует';
  drawEnergy(h,'overviewEnergyChart','overviewEnergyPlot');
 }catch(e){if(n===overviewHistorySeq&&account===activeUser&&overviewVisible())$('overviewEnergyStatus').textContent='Не удалось получить историю: '+e.message}
}
async function loadOverviewLive(force=false){
 if(!overviewVisible()||overviewBusy||(!force&&Date.now()-overviewLast<60000))return;overviewBusy=true;const n=++overviewSeq,account=activeUser;
 try{const [energy,consumption,climate]=await Promise.allSettled([api('energy'),api('energy/consumption'),api('climate')]);if(n!==overviewSeq||account!==activeUser||!overviewVisible())return;
  if(energy.status==='fulfilled'){const prior=$('overviewMeter').value;overviewMeterList=energy.value.devices.filter(d=>d.metrics.some(m=>m.id==='usage'));const sel=$('overviewMeter');sel.replaceChildren();for(const d of overviewMeterList)energyOption(sel,d.id,d.name);if(overviewMeterList.some(d=>d.id===prior))sel.value=prior;}
  else {$('overviewEnergyStatus').textContent='Не удалось загрузить список счётчиков';$('overviewMeter').replaceChildren();}
  overviewConsumption=consumption.status==='fulfilled'?consumption.value:null;
  if(climate.status==='fulfilled')overviewClimateRender(climate.value);else {$('overviewClimateCards').replaceChildren();$('overviewClimateStatus').textContent='Нет ответа сервера';}
  if(energy.status==='fulfilled')await overviewHistory();else{overviewTodayRender();$('overviewPeriodUsage').textContent='—';$('overviewPeriodCoverage').textContent='';$('overviewEnergyPlot').hidden=true;}
  overviewLast=Date.now();
 }finally{overviewBusy=false}
}
$('overviewMeter').onchange=overviewHistory;$('overviewPeriod').onchange=overviewHistory;
setInterval(()=>{if(overviewVisible())loadOverviewLive().catch(()=>{})},60000);



/* Obsidian energy analytics: use existing authorized read APIs, never send relay commands. */
let obsPowerSeq=0,obsPowerMeterSelected='',obsMonthlyLimits={},obsPowerLastResponse=null;
function obsPowerMetric(kind){return {metering_breaker:'19',smart_meter:'6.power',three_phase_meter:'135'}[kind]||null}
function obsEnergyVisible(){return !!activeUser&&!$('panel').hidden&&!$('energy').hidden&&!$('energyPaneOverview').hidden&&!document.hidden}
function obsPhaseAge(d,now=Date.now()){
 const ts=d?.profile?.phase_ts;
 if(d?.profile?.fresh!==true||d.connection!=='online'||!Number.isSafeInteger(ts))return NaN;
 const age=now/1000-ts;return age>=0&&age<=15?age:NaN;
}
function obsFreshPower(d,now=Date.now()){
 const key=obsPowerMetric(d?.profile?.kind);
 if(!key||d?.profile?.fresh!==true||d.connection!=='online')return null;
 const stamp=d.checked_at;
 if(typeof stamp!=='string')return null;
 const ms=Date.parse(/^\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2}(?:\.\d+)?$/.test(stamp)?stamp.replace(' ','T')+'Z':stamp),age=(now-ms)/1000;
 const m=d.profile.metrics?.find(x=>x.dp===key&&x.unit==='W');
 const phaseAge=key==='6.power'?obsPhaseAge(d,now):age;
 if(!Number.isFinite(phaseAge)||phaseAge<0||phaseAge>15||!Number.isFinite(m?.value)||m.value<0||key==='6.power'&&m.source_ts!==d.profile.phase_ts)return null;
 return {watts:m.value,age:phaseAge};
}
function obsLivePowerRender(ok){
 if(ok===true)obsPowerLastResponse=performance.now();else if(ok===false)obsPowerLastResponse=null;
 const recent=obsPowerLastResponse!==null&&performance.now()-obsPowerLastResponse<=3500&&!document.hidden;
 for(const [meter,value,age] of [['overviewMeter','obsOverviewWatts','obsOverviewWattsAge'],['obsPowerMeter','obsLiveWatts','obsLiveWattsAge']]){
  const d=deviceData.find(x=>x.id===$(meter).value),v=recent?obsFreshPower(d):null;
  $(value).textContent=v===null?'—':energyNum(v.watts)+' Вт';
  $(age).textContent=v?'Локальный опрос · '+Math.floor(v.age)+' с назад':d?.profile?.kind==='smart_meter'?'Нет свежего пакета SYS DP6':recent?'Нет подтверждённых свежих данных':'Ожидание свежего ответа';
 }
}
setInterval(()=>{if(overviewVisible()||obsEnergyVisible())obsLivePowerRender()},1000);
function obsPowerMeterOptions(){
 const sel=$('obsPowerMeter'),prior=obsPowerMeterSelected||sel.value;sel.replaceChildren();
 for(const d of energyData.devices||[])if(obsPowerMetric(d.kind))energyOption(sel,d.id,d.name);
 if([...sel.options].some(o=>o.value===prior))sel.value=prior;
 obsPowerMeterSelected=sel.value;obsLivePowerRender(false)
}
async function obsLoadPowerHistory(){
 const seq=++obsPowerSeq,account=activeUser,id=$('obsPowerMeter').value,period=$('obsPowerPeriod').value,d=energyData.devices.find(x=>x.id===id),metric=obsPowerMetric(d?.kind);
 $('obsPowerPeak').textContent='—';$('obsPowerAvg').textContent='—';$('obsPowerPlot').hidden=true;$('obsPowerChart').replaceChildren();
 if(!id||!metric){$('obsPowerStatus').textContent='Нет доступных счётчиков мощности';return}
 $('obsPowerStatus').textContent='Загрузка истории…';
 try{const h=await api('energy/history?'+new URLSearchParams({did:id,metric,period}));
 if(seq!==obsPowerSeq||account!==activeUser||id!==$('obsPowerMeter').value||period!==$('obsPowerPeriod').value)return;
 const summary=h.summary,fmt=v=>Number.isFinite(v)?energyNum(v)+' Вт':'—';
 $('obsPowerPeak').textContent=fmt(summary.max);$('obsPowerAvg').textContent=fmt(summary.average);
 $('obsPowerStatus').textContent=summary.count?'Измерений: '+summary.count+' · '+formatStamp(summary.first_ts)+' — '+formatStamp(summary.last_ts)+' · не непрерывный пик':'Нет сохранённых измерений';
 drawEnergy(h,'obsPowerChart','obsPowerPlot');
 }catch(e){if(seq===obsPowerSeq&&account===activeUser)$('obsPowerStatus').textContent='Не удалось загрузить историю: '+e.message}
}
$('obsPowerMeter').onchange=()=>{obsPowerMeterSelected=$('obsPowerMeter').value;obsLivePowerRender(false);obsLoadPowerHistory()};
$('obsPowerPeriod').onchange=obsLoadPowerHistory;$('obsPowerRefresh').onclick=()=>run(obsLoadPowerHistory);
function obsRankRows(data,period){return (data?.devices||[]).flatMap(d=>{const p=d.periods?.[period];return p?.count&&Number.isFinite(p.kwh)&&p.kwh>=0?[{name:d.name,kwh:p.kwh,hours:Number.isFinite(p.covered_seconds)?p.covered_seconds/3600:null}]:[]}).sort((a,b)=>b.kwh-a.kwh).slice(0,10)}
function obsRankRender(){const box=$('obsEnergyRank'),rows=obsRankRows(consumptionData,$('obsRankPeriod').value),max=Math.max(0,...rows.map(r=>r.kwh));box.replaceChildren();for(const r of rows){const row=el('div',undefined,'obs-rank-row'),label=el('div',undefined,'obs-rank-label'),track=el('div',undefined,'obs-limit-track'),bar=el('span');label.append(el('strong',r.name),el('small',energyNum(r.kwh)+' кВт·ч · '+(r.hours===null?'—':energyNum(r.hours)+' ч')));bar.style.width=(max>0?r.kwh/max*100:0)+'%';track.append(bar);row.append(label,track);box.append(row)}if(!rows.length)box.append(el('p','Нет учтённых измерений','subtle'))}
$('obsRankPeriod').onchange=obsRankRender;
function obsLimitRender(){const id=$('obsCostMeter').value,limit=Object.hasOwn(obsMonthlyLimits,id)?obsMonthlyLimits[id]:null,d=consumptionData?.devices?.find(x=>x.id===id),p=d?.periods?.month,valid=Number.isFinite(limit)&&limit>0&&limit<=10000000;
 $('obsMonthlyLimit').disabled=!id;$('obsMonthlyLimit').value=valid?limit:'';
 $('obsLimitProgress').hidden=!valid;if(!valid)return;
 const kwh=p?.count&&Number.isFinite(p.kwh)&&p.kwh>=0?p.kwh:null,ratio=kwh===null?null:kwh/limit;
 $('obsLimitFill').style.width=(ratio===null?0:Math.min(100,ratio*100))+'%';$('obsLimitFill').classList.toggle('obs-limit-exceeded',ratio!==null&&ratio>=1);
 $('obsLimitStatus').textContent=kwh===null?'Нет учтённых данных за месяц':energyNum(kwh)+' из '+energyNum(limit)+' кВт·ч · '+energyNum(ratio*100)+'% · '+(ratio>=1?'Информационный лимит достигнут':'Учтённый расход ниже лимита');
}
$('obsMonthlyLimit').onchange=()=>{const id=$('obsCostMeter').value,v=$('obsMonthlyLimit').value.trim(),n=Number(v);if(!id)return;if(v&&(!Number.isFinite(n)||n<0||n>10000000)){msg('Некорректный лимит');obsLimitRender();return}obsMonthlyLimits=Object.assign(Object.create(null),obsMonthlyLimits);if(!v||n===0)delete obsMonthlyLimits[id];else obsMonthlyLimits[id]=n;obsWrite('monthly-limits',obsMonthlyLimits);obsLimitRender()};
function obsUpdateDeviceStats(){if($('devices').hidden)return;const all=combinedInventory(),local=all.filter(d=>d.type!=='yandex'),counts={all:all.length,online:local.filter(d=>d.online).length,other:local.filter(d=>d.type!=='edge'&&!d.online).length,cloud:all.length-local.length};for(const b of $('obsDeviceStats').querySelectorAll('[data-obs-filter]')){const value=b.querySelector('b');if(value)value.textContent=String(counts[b.dataset.obsFilter]??0)}}


/* Personal preferences: explicit versioned sync; never upload on login or retry writes. */
let obsPrefsRev=null,obsPrefsWritable=false,obsPrefsBusy=false,obsPrefsDirty=false,obsPrefsConflict=false,obsPrefsChanges=0,obsPrefsSeq=0,obsPrefsError='';
function obsPrefsSnapshot(){
 const groups=obsGroups.map(g=>({id:g.id,name:g.name,keys:[...g.keys]}));
 const limits=Object.fromEntries(Object.entries(obsMonthlyLimits).filter(([_,v])=>Number.isFinite(v)&&v>0&&v<=10000000));
 const widgets=obsRead('widgets',[]);
 return {groups,tariff:obsTariffConfig(),limits,widgets:Array.isArray(widgets)?widgets.filter(k=>obsWidgetIds.includes(k)):[]};
}
function obsPrefsStatus(){
 const message=obsPrefsError||(obsPrefsBusy?'Синхронизация…':obsPrefsConflict?'Версия на сервере изменилась. Загрузите актуальные настройки; локальные правки не отправлены.':obsPrefsRev===null?'Серверная синхронизация недоступна. Настройки остаются в браузере.':!obsPrefsWritable?'Режим просмотра: сохранение на сервере недоступно.':obsPrefsDirty?'Есть несохранённые на сервере изменения.':obsPrefsRev===0?'Серверная копия ещё не создана.':'Синхронизировано · ревизия '+obsPrefsRev);
 $('obsPrefsStatus').textContent=message;
 for(const node of document.querySelectorAll('.obs-prefs-hint'))node.textContent=message;
 $('obsPrefsSave').disabled=obsPrefsBusy||obsPrefsRev===null||!obsPrefsWritable||obsPrefsConflict||(!obsPrefsDirty&&obsPrefsRev>0);
 $('obsPrefsSave').disabled||=obsTariffMode==='dual'&&!obsDual; $('obsTariffSave').disabled=$('obsPrefsSave').disabled;
 $('obsPrefsLoad').disabled=obsPrefsBusy;
}
function obsPrefsApply(p,rev){
 obsLocalWrite('groups',p.groups);obsLocalWrite('tariff',p.tariff);obsLocalWrite('monthly-limits',p.limits);obsLocalWrite('widgets',p.widgets);
 obsLocalWrite('sync-revision',rev);obsLocalWrite('sync-dirty',false);
 obsPrefsDirty=false;obsPrefsConflict=false;obsPrefsRev=rev;obsRestorePrefs();
 if(!$('devices').hidden||!$('overview').hidden)renderDevices();
 if(!$('energy').hidden)obsCostRender();
}
async function obsPrefsPull(explicit=false){
 if(!activeUser||obsPrefsBusy)return;
 if(explicit&&obsPrefsDirty&&!confirm('Загрузить настройки сервера вместо несохранённых локальных изменений?'))return;
 const seq=++obsPrefsSeq,account=activeUser,changes=obsPrefsChanges;obsPrefsBusy=true;obsPrefsError='';obsPrefsStatus();
 try{
  const d=await api('personal-preferences');
  if(seq!==obsPrefsSeq||account!==activeUser)return;
  if(!Number.isSafeInteger(d.revision)||d.revision<0||!d.prefs)throw Error('Некорректный ответ сервера');
  obsPrefsWritable=d.writable===true;
  if(changes!==obsPrefsChanges){obsPrefsConflict=true;obsPrefsRev=d.revision;obsPrefsError='Настройки изменены во время загрузки. Повторите загрузку.';return}
  const base=obsRead('sync-revision',null);
  if(explicit||d.revision>0&&!obsPrefsDirty){obsPrefsApply(d.prefs,d.revision)}
  else if(d.revision===0){obsPrefsRev=0;obsPrefsConflict=false;obsLocalWrite('sync-revision',0)}
  else{obsPrefsRev=d.revision;obsPrefsConflict=base!==d.revision}
 }catch(e){if(seq===obsPrefsSeq&&account===activeUser){obsPrefsRev=null;obsPrefsWritable=false;obsPrefsError='Синхронизация недоступна: '+e.message}}
 finally{if(seq===obsPrefsSeq&&account===activeUser){obsPrefsBusy=false;obsPrefsStatus()}}
}
function obsPrefsInit(){
 obsPrefsSeq++;obsPrefsRev=null;obsPrefsWritable=false;obsPrefsBusy=false;obsPrefsConflict=false;obsPrefsError='';obsPrefsDirty=obsRead('sync-dirty',false)===true;obsPrefsChanges=0;obsPrefsPull();
}
$('obsPrefsLoad').onclick=()=>obsPrefsPull(true);
$('obsPrefsSave').onclick=async()=>{
 if(!activeUser||obsPrefsBusy||obsPrefsConflict||!obsPrefsWritable||obsPrefsRev===null)return;
 const account=activeUser,seq=++obsPrefsSeq,changes=obsPrefsChanges,revision=obsPrefsRev,prefs=obsPrefsSnapshot();
 obsPrefsBusy=true;obsPrefsError='';obsPrefsStatus();
 try{
  const d=await api('personal-preferences',{revision,prefs});
  if(seq!==obsPrefsSeq||account!==activeUser)return;
  if(!Number.isSafeInteger(d.revision)||d.revision<1)throw Error('Некорректный ответ сервера');
  obsPrefsRev=d.revision;obsLocalWrite('sync-revision',d.revision);
  obsPrefsDirty=changes!==obsPrefsChanges;obsLocalWrite('sync-dirty',obsPrefsDirty);
  if(!obsPrefsDirty&&!$('energy').hidden){$('obsTariffStatus').textContent='Тариф сохранён.';await loadConsumption();}
 }catch(e){if(seq===obsPrefsSeq&&account===activeUser){obsPrefsError='Не сохранено: '+e.message;obsPrefsConflict=true}}
 finally{if(seq===obsPrefsSeq&&account===activeUser){obsPrefsBusy=false;obsPrefsStatus()}}
};

/* Bounded explicit relay batches. No implicit all-on/all-off and no retry. */
let obsBulkBusy=false,obsBulkSeq=0,obsBulkRows=[],obsBulkEnabled=false,obsBulkReady=false,obsBulkGroup=null;
function obsBulkSelected(){
 return [...$('obsBulkMembers').querySelectorAll('input:checked')].map(n=>obsBulkRows.find(x=>x.source===n.value)).filter(Boolean)
}
function obsBulkButtons(){
 const n=obsBulkSelected().length;
 $('obsBulkSend').disabled=obsBulkBusy||!obsBulkReady||!obsBulkEnabled||n<1||n>4;
 $('obsBulkRefresh').disabled=obsBulkBusy;$('obsBulkValue').disabled=obsBulkBusy;$('obsBulkClose').disabled=obsBulkBusy;
 for(const cb of $('obsBulkMembers').querySelectorAll('input'))cb.disabled=obsBulkBusy;
}
function obsBulkRender(){
 const value=$('obsBulkValue').value==='on',box=$('obsBulkMembers');box.replaceChildren();
 const available=obsBulkRows.filter(x=>x.state!==value);
 for(const d of available){const l=el('label'),cb=el('input');cb.type='checkbox';cb.value=d.source;cb.onchange=()=>{if(obsBulkSelected().length>4){cb.checked=false;$('obsBulkStatus').textContent='Можно выбрать максимум 4 реле.'}obsBulkButtons()};l.append(cb,el('span',d.name+' · '+(d.location||'Без комнаты')+' · '+(d.state?'Включено':'Выключено')));box.append(l)}
 if(!available.length)box.append(el('p',obsBulkEnabled?'Нет разрешённых реле, требующих выбранного изменения.':'Групповое управление не настроено на сервере.','subtle'));
 obsBulkButtons()
}
async function obsBulkLoad(){
 if(obsBulkBusy||!canOperate())return;
 const seq=++obsBulkSeq,account=activeUser;obsBulkBusy=true;obsBulkReady=false;obsBulkRows=[];obsBulkEnabled=false;$('obsBulkStatus').textContent='Проверка разрешений и состояния…';obsBulkRender();
 try{const d=await api('bulk-relays');if(seq!==obsBulkSeq||account!==activeUser||!$('obsBulkDialog').open)return;
 const group=obsBulkGroup?obsGroups.find(g=>g.id===obsBulkGroup):null;
 const keys=group?new Set(group.keys):null;
 obsBulkEnabled=d.enabled===true;
 obsBulkRows=(Array.isArray(d.candidates)?d.candidates:[]).filter(x=>typeof x.source==='string'&&typeof x.state==='boolean'&&(!obsBulkGroup||keys?.has(x.source)));
 obsBulkReady=true;$('obsBulkStatus').textContent=obsBulkEnabled?'Выберите конкретные реле и подтвердите действие.':'Не включено администратором: требуется отдельный серверный список разрешений.';
 }catch(e){if(seq===obsBulkSeq&&account===activeUser)$('obsBulkStatus').textContent='Не удалось проверить доступность: '+e.message}
 finally{if(seq===obsBulkSeq&&account===activeUser){obsBulkBusy=false;obsBulkRender()}}
}
$('obsBulkOpen').onclick=()=>{
 if(!canOperate()||obsBulkBusy)return;
 obsBulkGroup=obsGroupActive||null;obsBulkRows=[];obsBulkReady=false;obsBulkEnabled=false;$('obsBulkResult').replaceChildren();$('obsBulkValue').value='on';$('obsBulkDialog').showModal();obsBulkLoad()
};
$('obsBulkClose').onclick=()=>{if(!obsBulkBusy)$('obsBulkDialog').close()};
$('obsBulkDialog').addEventListener('cancel',e=>{if(obsBulkBusy)e.preventDefault()});
$('obsBulkValue').onchange=obsBulkRender;
$('obsBulkRefresh').onclick=obsBulkLoad;
$('obsBulkSend').onclick=async()=>{
 if(obsBulkBusy||!obsBulkReady||!obsBulkEnabled||!canOperate())return;
 const rows=obsBulkSelected(),value=$('obsBulkValue').value==='on';
 if(rows.length<1||rows.length>4||rows.some(x=>x.state===value))return;
 if(!confirm((value?'Включить':'Выключить')+' выбранные реле?\n'+rows.map(x=>x.name).join('\n')+'\nПри ошибке операция остановится.'))return;
 const account=activeUser,seq=++obsBulkSeq;
 obsBulkBusy=true;obsBulkReady=false;relayBusy=true;liveEpoch++;obsBulkButtons();$('obsBulkStatus').textContent='Выполняется последовательная проверка и управление…';$('obsBulkResult').replaceChildren();
 const statuses={confirmed:'Подтверждено',not_sent:'Не отправлено',unconfirmed:'Не подтверждено',changed:'Состояние изменилось',blocked:'Заблокировано защитой',denied:'Нет разрешения',busy:'Контроллер занят',stale:'Нет свежего состояния'};
 try{
  const d=await api('bulk-relays',{value,items:rows.map(x=>({source:x.source,expected:x.state}))});
  if(seq!==obsBulkSeq||account!==activeUser)return;
  for(const x of rows){const result=d.results?.find(r=>r.source===x.source),line=el('p',x.name+' — '+(statuses[result?.status]||'Неизвестный результат'));$('obsBulkResult').append(line)}
  $('obsBulkStatus').textContent=d.complete?'Все выбранные команды подтверждены.':'Операция остановлена. Проверьте фактическое состояние.';
 }catch(e){if(seq===obsBulkSeq&&account===activeUser)$('obsBulkStatus').textContent='Операция не подтверждена: '+e.message+'. Не повторяйте без проверки состояния.'}
 finally{relayBusy=false;if(seq===obsBulkSeq&&account===activeUser){obsBulkBusy=false;obsBulkRows=[];obsBulkButtons();$('obsBulkMembers').replaceChildren();try{await loadDevices()}catch{}}}
};

let obsEditingGroup=null;
$('obsGroupEdit').onclick=()=>{
 const g=obsGroups.find(g=>g.id===obsGroupActive);if(!g)return;obsEditingGroup=g.id;
 const box=$('obsGroupMembers'),keys=new Set(g.keys);box.replaceChildren();
 $('obsGroupEditTitle').textContent=g.name;
 for(const d of combinedInventory()){const key=orderKey(d),label=el('label'),input=el('input');input.type='checkbox';input.value=key;input.checked=keys.has(key);label.append(input,el('span',d.name+' · '+(d.location||'Без комнаты')));box.append(label)}
 if(!box.children.length)box.append(el('p','Нет доступных устройств','subtle'));
 $('obsGroupDialog').showModal()
};
$('obsGroupClose').onclick=()=>$('obsGroupDialog').close();
$('obsGroupApply').onclick=()=>{
 const g=obsGroups.find(g=>g.id===obsEditingGroup);if(!g||!activeUser)return;
 const available=new Set(combinedInventory().map(orderKey));
 const keys=[...new Set([...$('obsGroupMembers').querySelectorAll('input:checked')].map(n=>n.value).filter(k=>available.has(k)))];
 if(keys.length>1000){msg('Не более 1000 устройств в группе');return}
 g.keys=keys;obsWrite('groups',obsGroups);$('obsGroupDialog').close();renderDevices()
};

const obsWidgetIds=['obsOverviewMain','favoriteHome','overviewRoomsSection','obsOverviewExtra'];
let obsGroups=[],obsGroupActive='',obsVisibleKeys=[],obsTariff=null;let obsTariffMode='single',obsDual=null;const obsCurrency='RUB';
function obsPrefKey(k){return 'tuyaserver.obsidian.'+encodeURIComponent(activeUser?.username||'')+'.'+k}
function obsRead(k,fallback){if(!activeUser)return fallback;try{return JSON.parse(localStorage.getItem(obsPrefKey(k)))??fallback}catch{return fallback}}
function obsLocalWrite(k,value){if(!activeUser)return;try{localStorage.setItem(obsPrefKey(k),JSON.stringify(value))}catch{msg('Локальные настройки не удалось сохранить')}}
function obsWrite(k,value){obsLocalWrite(k,value);if(['groups','tariff','monthly-limits','widgets'].includes(k)){obsPrefsDirty=true;obsPrefsChanges++;obsLocalWrite('sync-dirty',true);obsPrefsStatus()}}
function obsTariffConfig(){return obsTariffMode==='dual'?{value:null,currency:obsCurrency,mode:'dual',dual:obsDual}:{value:obsTariff,currency:obsCurrency,mode:'single'}}
function obsTariffEqual(a,b){return a?.currency===b.currency&&(a?.mode||'single')===b.mode&&(a?.value??null)===b.value&&(b.mode!=='dual'||['day_rate','night_rate','day_start','night_start'].every(k=>a?.dual?.[k]===b.dual?.[k]))}
function obsTariffFields(){ $('obsTariffMode').value=obsTariffMode;$('obsSingleRate').hidden=obsTariffMode==='dual';$('obsDualRates').hidden=obsTariffMode!=='dual'; }
function obsTariffReadInputs(){
 const mode=$('obsTariffMode').value,day=$('obsDayRate').value.trim(),night=$('obsNightRate').value.trim(),a=$('obsDayStart').value,b=$('obsNightStart').value;
 obsTariffMode=mode;obsTariffFields();
 if(mode==='dual'){
  if(!day||!night||!Number.isFinite(Number(day))||!Number.isFinite(Number(night))||Number(day)<0||Number(night)<0||Number(day)>100000||Number(night)>100000||!/^([01][0-9]|2[0-3]):[0-5][0-9]$/.test(a)||!/^([01][0-9]|2[0-3]):[0-5][0-9]$/.test(b)||a===b){obsDual=null;$('obsTariffStatus').textContent='Укажите обе ставки и разные времена начала.';obsCostRender();obsPrefsStatus();return false}
  obsDual={day_rate:Number(day),night_rate:Number(night),day_start:a,night_start:b};
 }else{const v=$('obsTariff').value.trim();if(v&&(!Number.isFinite(Number(v))||Number(v)<0||Number(v)>100000)){$('obsTariff').value=obsTariff??'';$('obsTariffStatus').textContent='Некорректный тариф';return false;}obsTariff=v?Number(v):null}
 obsWrite('tariff',obsTariffConfig());$('obsTariffStatus').textContent='Сохраните настройки для пересчёта.';obsCostRender();return true;
}
function obsRestorePrefs(){const raw=obsRead('groups',[]);obsGroups=Array.isArray(raw)?raw.filter(g=>g&&typeof g.id==='string'&&typeof g.name==='string'&&Array.isArray(g.keys)&&g.keys.every(k=>typeof k==='string')).slice(0,40):[];obsGroupActive='';obsVisibleKeys=[];obsGroupOptions();const t=obsRead('tariff',{});obsTariff=t.currency==='RUB'&&typeof t.value==='number'&&Number.isFinite(t.value)&&t.value>=0&&t.value<=100000?t.value:null;$('obsTariff').value=obsTariff??'';obsTariffMode=t.mode==='dual'&&t.dual?'dual':'single';obsDual=obsTariffMode==='dual'?t.dual:null;$('obsDayRate').value=obsDual?.day_rate??'';$('obsNightRate').value=obsDual?.night_rate??'';$('obsDayStart').value=obsDual?.day_start??'07:00';$('obsNightStart').value=obsDual?.night_start??'23:00';obsTariffFields();obsWidgetRender();obsMonthlyLimits=obsRead('monthly-limits',{});if(!obsMonthlyLimits||typeof obsMonthlyLimits!=='object'||Array.isArray(obsMonthlyLimits))obsMonthlyLimits={};obsPowerSeq++;obsPowerMeterSelected='';obsLivePowerRender(false)}
function obsGroupOptions(){const sel=$('obsGroupSelect');sel.replaceChildren();energyOption(sel,'','Все группы');if(!obsGroups.some(g=>g.id===obsGroupActive))obsGroupActive='';for(const g of obsGroups)energyOption(sel,g.id,g.name);sel.value=obsGroupActive;$('obsGroupDelete').disabled=!obsGroupActive;$('obsGroupRename').disabled=!obsGroupActive;$('obsGroupEdit').disabled=!obsGroupActive}
$('obsGroupSelect').onchange=()=>{obsGroupActive=$('obsGroupSelect').value;obsGroupOptions();renderDevices()};
$('obsGroupRename').onclick=()=>{const g=obsGroups.find(g=>g.id===obsGroupActive);if(!g||!activeUser)return;const name=prompt('Новое название группы',g.name)?.trim().slice(0,80);if(!name||name===g.name)return;if(obsGroups.some(x=>x.id!==g.id&&x.name===name)){msg('Группа с таким именем уже существует');return}g.name=name;obsWrite('groups',obsGroups);obsGroupOptions()};
$('obsGroupCreate').onclick=()=>{if(!activeUser||!obsVisibleKeys.length||obsGroups.length>=40)return;const name=prompt('Название группы видимых устройств')?.trim().slice(0,80);if(!name)return;if(obsGroups.some(g=>g.name===name)){msg('Группа с таким именем уже существует');return}const id=Date.now().toString(36)+'-'+Math.random().toString(36).slice(2);obsGroups.push({id,name,keys:[...new Set(obsVisibleKeys)].slice(0,1000)});obsWrite('groups',obsGroups);obsGroupActive=id;obsGroupOptions();renderDevices()};
$('obsGroupDelete').onclick=()=>{if(!obsGroupActive||!confirm('Удалить только группу? Устройства не удаляются.'))return;obsGroups=obsGroups.filter(g=>g.id!==obsGroupActive);obsGroupActive='';obsWrite('groups',obsGroups);obsGroupOptions();renderDevices()};
function obsWidgetRender(){const raw=obsRead('widgets',[]),hidden=new Set(Array.isArray(raw)?raw:[]),box=$('obsOverviewChecks');box.replaceChildren();const labels=['Энергия и состояние системы','Избранные устройства','Комнаты','Климат и интеграции'];for(const [i,id] of obsWidgetIds.entries()){const node=$(id);node.classList.toggle('obs-widget-hidden',hidden.has(id));const label=el('label'),cb=el('input');cb.type='checkbox';cb.checked=!hidden.has(id);cb.onchange=()=>{if(cb.checked)hidden.delete(id);else hidden.add(id);obsWrite('widgets',[...hidden]);obsWidgetRender()};label.append(cb,el('span',labels[i]));box.append(label)}}
$('obsOverviewCustomize').onclick=()=>{const p=$('obsOverviewOptions');p.hidden=!p.hidden;$('obsOverviewCustomize').setAttribute('aria-expanded',String(!p.hidden))};
$('obsOverviewReset').onclick=()=>{obsWrite('widgets',[]);obsWidgetRender()};
function obsCostRows(){const meter=consumptionData?.devices?.find(d=>d.id===$('obsCostMeter').value);if(!meter)return [];return ['today','month','year'].map((key,i)=>{const p=meter.periods?.[key],kwh=p?.count&&Number.isFinite(p.kwh)?p.kwh:null;return {period:['Сегодня','Этот месяц','Этот год'][i],kwh,hours:p?.count&&Number.isFinite(p.covered_seconds)?p.covered_seconds/3600:null,cost:kwh!==null&&obsTariffEqual(consumptionData.tariff_config||{value:consumptionData.tariff,currency:consumptionData.currency},obsTariffConfig())&&Number.isFinite(p.estimated_cost)?p.estimated_cost:null,day:p?.day_kwh??null,night:p?.night_kwh??null,dayCost:p?.day_cost??null,nightCost:p?.night_cost??null,coverage:p?.coverage_percent??null,meter:meter.name}})}
function obsMoney(v){return v===null?'—':v.toLocaleString('ru-RU',{style:'currency',currency:obsCurrency,maximumFractionDigits:2})}
function obsCostRender(){$('obsTariffZone').textContent=consumptionData?.timezone?'Часовой пояс расчёта: '+consumptionData.timezone:'Часовой пояс расчёта: пока нет данных';const sel=$('obsCostMeter'),prior=sel.value;sel.replaceChildren();for(const d of consumptionData?.devices||[])energyOption(sel,d.id,d.name);if([...sel.options].some(o=>o.value===prior))sel.value=prior;else if([...sel.options].some(o=>o.value===consumptionData?.root_id))sel.value=consumptionData.root_id;const box=$('obsCostCards');box.replaceChildren();for(const r of obsCostRows()){const tile=el('div',undefined,'tile');tile.append(el('small',r.period),el('b',obsMoney(r.cost)),el('small',r.kwh===null?'Нет учтённых интервалов':energyNum(r.kwh)+' кВт·ч · '+energyNum(r.hours)+' ч учтено'+(Number.isFinite(r.coverage)?' · '+energyNum(r.coverage)+'% покрытия':'')));if(obsTariffMode==='dual'&&obsTariffEqual(consumptionData?.tariff_config,obsTariffConfig())&&Number.isFinite(r.day)&&Number.isFinite(r.night))tile.append(el('small','День: '+energyNum(r.day)+' кВт·ч · '+obsMoney(r.dayCost)),el('small','Ночь: '+energyNum(r.night)+' кВт·ч · '+obsMoney(r.nightCost)));box.append(tile)}$('obsCostExport').disabled=!obsCostRows().some(r=>r.kwh!==null);if(!box.children.length)box.append(el('p','Нет доступных счётчиков','subtle'));obsLimitRender()}
$('obsCostMeter').onchange=obsCostRender;
for(const id of ['obsTariff','obsTariffMode','obsDayRate','obsNightRate','obsDayStart','obsNightStart'])$(id).onchange=obsTariffReadInputs; $('obsTariffSave').onclick=()=>{if(obsTariffReadInputs())$('obsPrefsSave').click()};

function obsDownload(name,value,type){const url=URL.createObjectURL(new Blob([value],{type})),a=el('a');a.href=url;a.download=name;a.click();setTimeout(()=>URL.revokeObjectURL(url),1000)}
function obsCsvCell(v){let t=String(v??'');if(/^\s*[=+@-]/.test(t)||/^[\t\r]/.test(t))t="'"+t;return '"'+t.replace(/"/g,'""')+'"'}
$('obsCostExport').onclick=()=>{const rows=obsCostRows();if(!rows.some(r=>r.kwh!==null))return;const records=[['Счётчик','Период','кВт·ч','Учтено часов','День кВт·ч','Ночь кВт·ч','Начало дня','Начало ночи','Дневной тариф','Ночной тариф','Валюта','Оценка стоимости'],...rows.map(r=>[r.meter,r.period,r.kwh,r.hours,r.cost===null?null:r.day,r.cost===null?null:r.night,obsTariffMode==='dual'?obsDual?.day_start:null,obsTariffMode==='dual'?obsDual?.night_start:null,obsTariffMode==='dual'?obsDual?.day_rate:obsTariff,obsTariffMode==='dual'?obsDual?.night_rate:null,obsCurrency,r.cost])];obsDownload('tuyaserver-energy-cost.csv','\uFEFF'+records.map(r=>r.map(obsCsvCell).join(',')).join('\r\n'),'text/csv;charset=utf-8')};
$('obsDiagExport').onclick=()=>{if(isAdmin()&&obsDiagnosticSnapshot)obsDownload('tuyaserver-diagnostics.json',JSON.stringify(obsDiagnosticSnapshot,null,2),'application/json')};
$('obsRevokeMobile').onclick=()=>run(async()=>{if(!isAdmin()||!confirm('Отозвать все мобильные сеансы?'))return;const b=$('obsRevokeMobile');b.disabled=true;try{const r=await api('mobile-sessions/revoke',{});$('obsSessionStatus').textContent='Отозвано мобильных сеансов: '+r.revoked}finally{b.disabled=false}});

run(async()=>{const h=await api('health');$('rememberBox').hidden=h.remember_lan!==true;controlEnabled=h.control_enabled;$('setup').textContent=h.setup_required?'Администратор пока не настроен. Задайте пароль на сервере через SSH.':'Введите логин и пароль.';$('loginForm').hidden=h.setup_required;const sess=await api('session');if(sess.authenticated){activeUser=sess.user;setTransport(sess);showPanel();await page('overview')}else showLogin()});
