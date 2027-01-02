let alertData={rules:[],events:[],unread:0},alertCatalog=[],alertEditing=null,alertBusy=false,alertRequest=0;
const alertStates={waiting:'Ожидание',unknown:'Нет свежих данных',normal:'Норма',pending:'Ожидание задержки',active:'Сработало',scheduled:'По расписанию'};
function alertOptionLabel(x){return x.label+(x.unit?' · '+x.unit:'')}
function alertSelected(){return alertCatalog.find(m=>m.source===$('alertSource').value&&m.metric===$('alertMetric').value)}
function alertCurrent(){const m=alertSelected();$('alertCurrent').textContent=m?'Текущее: '+(m.value===null?'нет свежих данных':energyNum(m.value)+(m.unit?' '+m.unit:''))+(m.metric.endsWith('unavailable')?' · 1 = нет свежих данных, 0 = есть':''):''}
function alertMetrics(prior){const sel=$('alertMetric');sel.replaceChildren();for(const m of alertCatalog.filter(x=>x.source===$('alertSource').value))energyOption(sel,m.metric,alertOptionLabel(m));if([...sel.options].some(o=>o.value===prior))sel.value=prior;alertCurrent()}
function alertSources(source,metric){const sel=$('alertSource');sel.replaceChildren();const seen=new Set();for(const m of alertCatalog)if(!seen.has(m.source)){seen.add(m.source);energyOption(sel,m.source,m.name)}if(seen.has(source))sel.value=source;alertMetrics(metric)}
function alertKindUI(){const daily=$('alertKind').value==='daily';$('alertCondition').hidden=daily;$('alertSchedule').hidden=!daily}
function resetAlert(){const kind=$('alertKind').value;alertEditing=null;$('alertName').value='';$('alertKind').value=kind==='daily'?'daily':'threshold';$('alertThreshold').value='';$('alertHold').value='0';$('alertOp').value='gt';$('alertDaily').value='08:00';$('alertSave').textContent='Создать правило';$('alertCancel').hidden=true;alertKindUI()}
function alertConditionText(r){if(r.kind==='daily')return 'Ежедневно в '+r.daily_time+'';const m=alertCatalog.find(x=>x.source===r.source&&x.metric===r.metric);return (m?m.name+' · '+m.label:r.metric+' (источник недоступен)')+' '+(r.op==='gt'?'>':'<')+' '+energyNum(r.threshold)+(m?.unit?' '+m.unit:'')+(r.hold_seconds?' · '+r.hold_seconds/60+' мин.':'')}
function editAlert(r){alertEditing=r;$('alertName').value=r.name;$('alertKind').value=r.kind;alertSources(r.source,r.metric);$('alertOp').value=r.op||'gt';$('alertThreshold').value=r.threshold??'';$('alertHold').value=r.hold_seconds/60;$('alertDaily').value=r.daily_time||'08:00';$('alertSave').textContent='Сохранить изменения';$('alertCancel').hidden=false;alertKindUI();$('alertName').focus();if(r.kind==='threshold'&&!alertCatalog.some(m=>m.source===r.source&&m.metric===r.metric))$('alertMessage').textContent='Исходный показатель недоступен. Выберите доступный показатель.'}
function renderAlerts(){
 const rules=$('alertRules'),events=$('alertEvents');rules.replaceChildren();events.replaceChildren();
 const visibleRules=alertData.rules.filter(r=>r.kind===$('alertKind').value);
 for(const r of visibleRules){const row=rules.insertRow();cell(row,r.name);cell(row,alertConditionText(r));const st=cell(row,r.enabled?(alertStates[r.state]||r.state):'Отключено');if(r.enabled&&r.state==='active')st.className='sensor-notice';cell(row,r.last_value===null?'—':energyNum(r.last_value));const actions=cell(row,'');button(actions,'Изменить',async()=>editAlert(r));button(actions,r.enabled?'Отключить':'Включить',async()=>{await alertAction('toggle',{rule_id:r.id,enabled:!r.enabled})});button(actions,'Удалить',async()=>{if(confirm('Удалить правило «'+r.name+'»? История уведомлений сохранится.'))await alertAction('remove',{rule_id:r.id})})}
 if(!visibleRules.length){const r=rules.insertRow();const td=cell(r,'Нет правил. Создайте первое.');td.colSpan=5}
 for(const e of alertData.events){const row=events.insertRow();cell(row,outdoorFormat(e.ts));cell(row,({alert:'Срабатывание',recovery:'Восстановление',daily:'Напоминание'}[e.kind]||e.kind));cell(row,e.message);const c=cell(row,e.acknowledged?'Прочитано':'Новое');if(!e.acknowledged)button(c,'Прочитать',async()=>alertAction('ack',{event_id:e.id}))}
 if(!alertData.events.length){const r=events.insertRow(),td=cell(r,'Нет уведомлений');td.colSpan=4}
 $('alertUnread').textContent='Непрочитанных: '+alertData.unread;$('navAlertCount').textContent=String(alertData.unread);$('alertAckAll').disabled=!alertData.unread||alertBusy;
}
let eventReplayCursor={alert:0,compound:0,zigbee:0},eventReplayBusy=false,eventReplayGeneration=0;
function resetEventReplay(){eventReplayGeneration++;eventReplayCursor={alert:0,compound:0,zigbee:0};$('eventReplayRows').replaceChildren();$('eventReplayStatus').textContent='';}
async function readEventReplay(){if(eventReplayBusy||!isAdmin())return;eventReplayBusy=true;const g=eventReplayGeneration,who=activeUser;try{
 const q=new URLSearchParams(eventReplayCursor),data=await api('event-feed?'+q.toString());
 if(g!==eventReplayGeneration||who!==activeUser||!isAdmin())return;
 const rows=$('eventReplayRows');rows.replaceChildren();let gaps=false,more=false,reset=false;
 for(const [key,label] of [['alert','Уведомления'],['compound','Составные правила'],['zigbee','Диагностика Zigbee']]){
  const stream=data[key];if(!stream)continue;
  eventReplayCursor[key]=stream.next;gaps||=stream.gap;more||=stream.more;reset||=stream.reset;
  for(const item of stream.items||[])rows.append(el('p',label+' · '+outdoorFormat(item.ts)+' · '+item.kind+' · '+item.message));
 }
 $('eventReplayStatus').textContent=(reset?'История восстановлена или сброшена; повторите чтение. ':gaps?'Часть истории недоступна из-за ротации. ':'')+(more?'Есть следующие записи.':'Достигнут конец сохранённой истории.');
}catch(e){if(g===eventReplayGeneration)$('eventReplayStatus').textContent=e.message}finally{eventReplayBusy=false}}
$('eventReplayRead').onclick=readEventReplay;$('eventReplayReset').onclick=resetEventReplay;
async function loadAlerts(withCatalog=false){if(alertBusy)return;const req=++alertRequest;try{const [data,catalog]=await Promise.all([api('alerts'),withCatalog?api('alerts/catalog'):Promise.resolve(null)]);if(req!==alertRequest||alertBusy)return;alertData=data;if(catalog){const source=$('alertSource').value,metric=$('alertMetric').value;alertCatalog=catalog.metrics;alertSources(source,metric)}renderAlerts()}catch(e){$('alertMessage').textContent=e.message}}
async function alertAction(action,body){if(alertBusy)return;alertBusy=true;alertRequest++;$('alertSave').disabled=true;try{await api('alerts/'+action,body);$('alertMessage').textContent='Сохранено';if(action==='save'||(action==='remove'&&alertEditing?.id===body.rule_id)){delete ruleDrafts[$('alertKind').value];resetAlert()}}catch(e){$('alertMessage').textContent=e.message}finally{alertBusy=false;$('alertSave').disabled=false;await loadAlerts(false)}}
$('alertSource').onchange=()=>alertMetrics('');$('alertMetric').onchange=alertCurrent;$('alertKind').onchange=alertKindUI;$('alertCancel').onclick=resetAlert;$('alertsRefresh').onclick=()=>run(()=>Promise.all([loadAlerts(true),loadPreviews(),obsCompoundLoad(true),obsScheduleLoad()]));$('alertAckAll').onclick=()=>alertAction('ack',{});
$('alertSave').onclick=()=>{if(alertBusy)return;const name=$('alertName').value.trim(),kind=$('alertKind').value,m=alertSelected(),threshold=$('alertThreshold').value,hold=Number($('alertHold').value),daily=$('alertDaily').value;if(!name){$('alertMessage').textContent='Введите название';return}if(kind==='threshold'&&(!m||!threshold.trim()||!Number.isFinite(Number(threshold))||!Number.isInteger(hold)||hold<0||hold>1440)){$('alertMessage').textContent='Проверьте показатель, порог и задержку';return}if(kind==='daily'&&!daily){$('alertMessage').textContent='Введите время';return}alertAction('save',{rule_id:alertEditing?.id||null,name,kind,source:kind==='threshold'?m.source:'',metric:kind==='threshold'?m.metric:'',op:$('alertOp').value,threshold:kind==='threshold'?Number(threshold):null,hold_seconds:kind==='threshold'?hold*60:0,daily_time:kind==='daily'?daily:null,enabled:alertEditing?!!alertEditing.enabled:true})};
setInterval(()=>{if(!$('panel').hidden&&!document.hidden)loadAlerts(false).catch(()=>{})},30000);

let obsCompoundCatalog=[],obsCompoundDraft=[],obsCompoundEdit=null,obsCompoundEnabled=true,obsCompoundReady=false,obsCompoundBusy=false,obsCompoundSeq=0;
function obsCompoundNew(){const m=obsCompoundCatalog[0];return {source:m?.source||'',metric:m?.metric||'',op:'gt',threshold:'',hysteresis:'0'}}
function obsCompoundDraftRender(){
 const box=$('obsCompoundClauses');box.replaceChildren();
 for(const [i,q] of obsCompoundDraft.entries()){
  const row=el('div',undefined,'energy-toolbar'),sel=el('select'),op=el('select'),threshold=el('input'),h=el('input');
  energyOption(sel,'','Выберите показатель');obsCompoundCatalog.forEach((m,j)=>energyOption(sel,String(j),m.name+' · '+m.label+' '+m.unit));
  const j=obsCompoundCatalog.findIndex(m=>m.source===q.source&&m.metric===q.metric);sel.value=j<0?'':String(j);
  sel.onchange=()=>{const m=sel.value===''?null:obsCompoundCatalog[Number(sel.value)];q.source=m?.source||'';q.metric=m?.metric||''};
  energyOption(op,'gt','Больше');energyOption(op,'lt','Меньше');op.value=q.op;op.onchange=()=>q.op=op.value;
  threshold.type=h.type='number';threshold.step=h.step='any';h.min='0';threshold.value=q.threshold;h.value=q.hysteresis;threshold.oninput=()=>q.threshold=threshold.value;h.oninput=()=>q.hysteresis=h.value;
  for(const [name,input] of [['Показатель',sel],['Оператор',op],['Порог',threshold],['Гистерезис',h]]){const l=el('label',name);l.append(input);row.append(l)}
  const b=el('button','Удалить');b.type='button';b.disabled=obsCompoundBusy||obsCompoundDraft.length<=1;b.onclick=()=>{obsCompoundDraft.splice(i,1);obsCompoundDraftRender()};row.append(b);box.append(row)
 }
 $('obsCompoundAdd').disabled=!obsCompoundReady||obsCompoundBusy||obsCompoundDraft.length>=8;$('obsCompoundSave').disabled=!obsCompoundReady||obsCompoundBusy;$('obsCompoundSave').textContent=obsCompoundEdit===null?'Создать правило':'Сохранить изменения';
}
function obsCompoundReset(){obsCompoundEdit=null;obsCompoundEnabled=true;$('obsCompoundName').value='';$('obsCompoundLogic').value='and';$('obsCompoundHold').value='0';obsCompoundDraft=[obsCompoundNew()];obsCompoundDraftRender()}
function obsCompoundRender(d){
 const box=$('obsCompoundList'),log=$('obsCompoundEvents');box.replaceChildren();log.replaceChildren();
 for(const r of d.rules||[]){
  const card=el('article',undefined,'preview-card'),states={waiting:'Ожидание',active:'Активно',pending:'Выдержка',normal:'Норма',unknown:'Нет данных'};
  card.append(el('strong',r.name),el('small',(r.enabled?states[r.state]||r.state:'Отключено')+' · '+(r.logic==='and'?'И':'ИЛИ')+' · '+r.hold_seconds+' с','subtle'));
  for(const q of r.conditions){const m=obsCompoundCatalog.find(m=>m.source===q.source&&m.metric===q.metric);card.append(el('p',(m?m.name+' · '+m.label:'Недоступный показатель')+' '+(q.op==='gt'?'>':'<')+' '+q.threshold+' '+(m?.unit||'')+' · гистерезис '+q.hysteresis,'subtle'))}
  const controls=el('div',undefined,'view-buttons');
  button(controls,'Изменить',async()=>{obsCompoundEdit=r.id;obsCompoundEnabled=!!r.enabled;$('obsCompoundName').value=r.name;$('obsCompoundLogic').value=r.logic;$('obsCompoundHold').value=r.hold_seconds;obsCompoundDraft=r.conditions.map(q=>({...q,threshold:String(q.threshold),hysteresis:String(q.hysteresis)}));obsCompoundDraftRender()});
  button(controls,r.enabled?'Отключить':'Включить',()=>obsCompoundAction('toggle',{rule_id:r.id,enabled:!r.enabled}));
  button(controls,'Проверить',()=>obsCompoundAction('test',{rule_id:r.id}));
  button(controls,'Удалить',async()=>{if(confirm('Удалить правило уведомления?'))await obsCompoundAction('remove',{rule_id:r.id})});card.append(controls);box.append(card)
 }
 if(!box.children.length)box.append(el('p','Составных правил нет','subtle'));
 for(const e of d.events||[]){const row=log.insertRow();cell(row,formatStamp(e.ts));cell(row,e.name);cell(row,({test:'Проверка',alert:'Срабатывание',recovery:'Возврат'})[e.kind]||e.kind);cell(row,({matched:'Совпало',not_matched:'Не совпало',unknown:'Нет данных'})[e.message]||e.message)}
}
async function obsCompoundLoad(catalog=false){
 if(!isAdmin()||obsCompoundBusy)return;const seq=++obsCompoundSeq,account=activeUser;
 try{const [d,c]=await Promise.all([api('compound-alerts'),catalog?api('alerts/catalog'):Promise.resolve(null)]);if(seq!==obsCompoundSeq||account!==activeUser||obsCompoundBusy)return;
 if(c)obsCompoundCatalog=c.metrics||[];obsCompoundReady=true;if(!obsCompoundDraft.length)obsCompoundReset();else if(catalog)obsCompoundDraftRender();obsCompoundRender(d)
 }catch(e){if(seq===obsCompoundSeq&&account===activeUser){obsCompoundReady=false;obsCompoundDraftRender();$('obsCompoundStatus').textContent=e.message}}
}
async function obsCompoundAction(action,body){
 if(obsCompoundBusy||!isAdmin())return;obsCompoundBusy=true;obsCompoundSeq++;obsCompoundDraftRender();const account=activeUser;
 try{const d=await api('compound-alerts/'+action,body);if(account!==activeUser)return;$('obsCompoundStatus').textContent=action==='test'?'Проверка: '+(({matched:'совпало',not_matched:'не совпало',unknown:'нет свежих данных'})[d.state]||d.state)+' · команд: 0':'Сохранено';if(action==='save'||action==='remove'&&body.rule_id===obsCompoundEdit)obsCompoundReset()}
 catch(e){if(account===activeUser)$('obsCompoundStatus').textContent=e.message}
 finally{obsCompoundBusy=false;if(account===activeUser){obsCompoundDraftRender();await obsCompoundLoad(false)}}
}
$('obsCompoundAdd').onclick=()=>{if(!obsCompoundBusy&&obsCompoundDraft.length<8){obsCompoundDraft.push(obsCompoundNew());obsCompoundDraftRender()}};
$('obsCompoundCancel').onclick=()=>{if(!obsCompoundBusy)obsCompoundReset()};
$('obsCompoundSave').onclick=()=>{
 const name=$('obsCompoundName').value.trim(),hold=Number($('obsCompoundHold').value);
 if(!name||!Number.isInteger(hold)||hold<0||hold>86400||obsCompoundDraft.some(q=>!q.source||!q.metric||!String(q.threshold).trim()||!String(q.hysteresis).trim()||!Number.isFinite(Number(q.threshold))||Math.abs(Number(q.threshold))>1e9||!Number.isFinite(Number(q.hysteresis))||Number(q.hysteresis)<0||Number(q.hysteresis)>1e9)){$('obsCompoundStatus').textContent='Проверьте название, пороги и выдержку';return}
 obsCompoundAction('save',{rule_id:obsCompoundEdit,name,logic:$('obsCompoundLogic').value,conditions:obsCompoundDraft.map(q=>({...q,threshold:Number(q.threshold),hysteresis:Number(q.hysteresis)})),hold_seconds:hold,enabled:obsCompoundEnabled});
};
setInterval(()=>{if(isAdmin()&&!$('panel').hidden&&!$('alerts').hidden&&!document.hidden)obsCompoundLoad(false)},30000);


let obsScheduleData={rules:[],targets:[],runs:[]},obsScheduleEdit=null,obsScheduleRevision=null,obsScheduleBusy=false,obsScheduleSeq=0;
function obsScheduleAllowed(){return isAdmin()&&activeUser?.owner===true}
function obsScheduleMode(){
 const t=obsScheduleData.targets.find(t=>t.source===$('obsScheduleTarget').value);
 const option=$('obsSchedulePhysical').querySelector('option[value="yes"]');
 option.disabled=!t?.physical_allowed;
 if(option.disabled&&$('obsSchedulePhysical').value==='yes')$('obsSchedulePhysical').value='no';
 $('obsScheduleMode').textContent=t?.physical_allowed?'Физическое действие доступно для выбранного реле. Включайте только для некритической нагрузки.':'Физические действия не разрешены для выбранного реле. Проверочный режим записывает событие в журнал, не отправляет команды.';
}
function obsScheduleReset(){
 obsScheduleEdit=null;obsScheduleRevision=null;$('obsScheduleName').value='';$('obsScheduleTime').value='08:00';$('obsScheduleValue').value='on';$('obsSchedulePhysical').value='no';$('obsScheduleEnabled').checked=true;
 $('obsScheduleSave').textContent='Создать расписание';obsScheduleMode();
}
function obsScheduleRender(d){
 const sel=$('obsScheduleTarget'),prev=sel.value;sel.replaceChildren();energyOption(sel,'','Выберите реле');
 for(const t of d.targets)energyOption(sel,t.source,t.name);
 sel.value=d.targets.some(t=>t.source===prev)?prev:'';obsScheduleMode();
 $('obsScheduleZone').textContent=d.timezone||'';
 $('obsScheduleSave').disabled=obsScheduleBusy||!d.targets.length;
 const box=$('obsScheduleList'),log=$('obsScheduleRuns');box.replaceChildren();log.replaceChildren();
 for(const r of d.rules){
  const card=el('article',undefined,'preview-card'),target=d.targets.find(t=>t.source===r.target);
  card.append(el('strong',r.name),el('p',r.time+' · '+(target?.name||'Устройство недоступно')+' · '+(r.value?'Включить':'Выключить')),el('small',(r.enabled?'Активно':'Отключено')+' · '+(r.physical?'Физическое действие':'Проверочный запуск'),'subtle'));
  const actions=el('div',undefined,'view-buttons');
  button(actions,'Изменить',async()=>{if(obsScheduleBusy)return;obsScheduleEdit=r.id;obsScheduleRevision=r.revision;$('obsScheduleName').value=r.name;$('obsScheduleTime').value=r.time;sel.value=r.target;$('obsScheduleValue').value=r.value?'on':'off';$('obsSchedulePhysical').value=r.physical?'yes':'no';$('obsScheduleEnabled').checked=r.enabled;obsScheduleMode();$('obsScheduleSave').textContent='Сохранить изменения'});
  button(actions,'Удалить',async()=>{if(confirm('Удалить расписание?'))await obsScheduleAction('remove',{rule_id:r.id})});card.append(actions);box.append(card)
 }
 if(!box.children.length)box.append(el('p','Расписаний действий пока нет','subtle'));
 const statuses={simulated:'Проверочный запуск, команд нет',reserved:'Результат неизвестен; не повторяется',interrupted:'Прервано; расписание отключено',confirmed:'Подтверждено',stale_or_already_set:'Нет свежего состояния или уже установлено',busy:'Контроллер занят',changed:'Состояние изменилось',denied:'Запрещено',blocked:'Заблокировано',unconfirmed:'Не подтверждено'};
 for(const x of d.runs){const row=log.insertRow();cell(row,formatStamp(x.ts));cell(row,x.name);cell(row,x.physical?'Физический':'Проверочный');cell(row,statuses[x.status]||x.status)}
}
async function obsScheduleLoad(){
 $('obsSchedulePanel').hidden=$('obsScheduleLog').hidden=!obsScheduleAllowed();
 if(!obsScheduleAllowed()||obsScheduleBusy)return;const seq=++obsScheduleSeq,account=activeUser;
 try{const d=await api('action-schedules');if(seq!==obsScheduleSeq||account!==activeUser||obsScheduleBusy)return;obsScheduleData=d;obsScheduleRender(d)}
 catch(e){if(seq===obsScheduleSeq&&account===activeUser){$('obsScheduleSave').disabled=true;$('obsScheduleStatus').textContent=e.message}}
}
async function obsScheduleAction(action,body){
 if(!obsScheduleAllowed()||obsScheduleBusy)return;const account=activeUser;obsScheduleBusy=true;obsScheduleSeq++;$('obsScheduleSave').disabled=true;
 try{await api('action-schedules/'+action,body);if(account!==activeUser)return;$('obsScheduleStatus').textContent='Сохранено';obsScheduleReset()}
 catch(e){if(account===activeUser)$('obsScheduleStatus').textContent=e.message}
 finally{obsScheduleBusy=false;if(account===activeUser)await obsScheduleLoad()}
}
$('obsScheduleTarget').onchange=obsScheduleMode;$('obsScheduleReset').onclick=()=>{if(!obsScheduleBusy)obsScheduleReset()};
$('obsScheduleSave').onclick=()=>{
 const name=$('obsScheduleName').value.trim(),time=$('obsScheduleTime').value,target=$('obsScheduleTarget').value,physical=$('obsSchedulePhysical').value==='yes',value=$('obsScheduleValue').value==='on',enabled=$('obsScheduleEnabled').checked;
 if(!name||!time||!target){$('obsScheduleStatus').textContent='Укажите название, время и устройство';return}
 if(physical&&enabled&&!confirm('Разрешить ежедневное физическое '+(value?'включение':'выключение')+' выбранного реле в '+time+'?'))return;
 obsScheduleAction('save',{id:obsScheduleEdit,revision:obsScheduleRevision,name,time,target,value,enabled,physical})
};
setInterval(()=>{if(obsScheduleAllowed()&&!$('panel').hidden&&!$('alerts').hidden&&!document.hidden)obsScheduleLoad()},30000);

let previewCatalog={sources:[],targets:[],events:{},actions:{}},previewData={scenarios:[],tests:[]},previewEdit=null,previewActions=[],previewBusy=false;
function renderPreviewFlow(){
 const area=$('previewFlow');area.replaceChildren();const node=(label,detail)=>{const b=el('div');b.append(el('small',label),el('strong',detail));area.append(b)};
 node('01 · Источник',previewName($('previewSource').value,'sources'));
 area.append(el('span','→'));node('02 · Событие','Кнопка '+($('previewButton').value||'—')+' · '+(previewCatalog.events[$('previewEvent').value]||'Не выбрано'));
 area.append(el('span','→'));const block=el('div');block.append(el('small','03 · Только симуляция'));
 if(!previewActions.length)block.append(el('strong','Нет действий'));
 for(const [i,a] of previewActions.entries())block.append(el('strong',(i+1)+'. '+previewName(a.target,'targets')+' — '+(previewCatalog.actions[a.action]||'Не выбрано')));
 area.append(block);
}
function previewButtons(prior){const s=previewCatalog.sources.find(x=>x.id===$('previewSource').value),sel=$('previewButton');sel.replaceChildren();for(let i=1;i<=(s?.buttons||0);i++)energyOption(sel,String(i),'Кнопка '+i);if(prior&&Number(prior)<=s?.buttons)sel.value=String(prior);renderPreviewFlow()}
// The editor uses the current simulation-only server schema. Never executes actions.
function previewValidateDraft(name,trigger,actions,catalog){
 if(typeof name!=='string'||!name.trim()||Array.from(name.trim()).length>100||/[\x00-\x1f\x7f-\x9f]/u.test(name))return 'Укажите корректное название сценария (до 100 символов).';
 const source=catalog.sources.find(x=>x.id===trigger.source);
 if(!source||!Number.isInteger(trigger.button)||trigger.button<1||trigger.button>source.buttons||!Object.hasOwn(catalog.events,trigger.event))return 'Выберите доступный источник, кнопку и событие.';
 if(!Array.isArray(actions)||actions.length<1||actions.length>20)return 'Добавьте от 1 до 20 действий.';
 const seen=new Set();
 for(const a of actions){
  if(!catalog.targets.some(t=>t.id===a.target)||!Object.hasOwn(catalog.actions,a.action))return 'Выберите доступное реле и действие в каждом блоке.';
  if(seen.has(a.target))return 'Одно реле нельзя использовать дважды в одном сценарии.';
  seen.add(a.target);
 }
 return '';
}
function previewCopyDraft(){
 if(previewBusy||previewEdit==null||!isAdmin())return;
 const field=$('previewName');
 field.value=Array.from('Копия · '+field.value.trim()).slice(0,100).join('');
 previewEdit=null;copyDraftButton.hidden=true;
 $('previewSave').textContent='Сохранить сценарий';
 $('previewCancel').hidden=false;
 $('previewMessage').textContent='Новый черновик. Измените название или действия и сохраните копию.';
 field.focus();field.select();
}
function previewMoveAction(actions,index,delta){
 const next=index+delta;if(!Number.isInteger(index)||![-1,1].includes(delta)||index<0||index>=actions.length||next<0||next>=actions.length)return false;
 [actions[index],actions[next]]=[actions[next],actions[index]];return true;
}
function renderPreviewActions(){const area=$('previewActions');area.replaceChildren();for(const [i,a] of previewActions.entries()){const row=el('div',undefined,'preview-action'),target=el('select'),act=el('select');target.setAttribute('aria-label','Реле');act.setAttribute('aria-label','Действие');energyOption(target,'','Выберите реле');for(const t of previewCatalog.targets)energyOption(target,t.id,t.name);target.value=a.target;for(const [k,v] of Object.entries(previewCatalog.actions))energyOption(act,k,v);act.value=a.action;target.onchange=()=>{a.target=target.value;renderPreviewFlow()};act.onchange=()=>{a.action=act.value;renderPreviewFlow()};row.append(el('strong',String(i+1)),target,act);for(const [delta,label] of [[-1,'↑'],[1,'↓']]){const move=el('button',label);move.type='button';move.setAttribute('aria-label',delta<0?'Переместить действие '+(i+1)+' выше':'Переместить действие '+(i+1)+' ниже');move.disabled=i+delta<0||i+delta>=previewActions.length;move.onclick=()=>{if(!previewBusy&&previewMoveAction(previewActions,i,delta))renderPreviewActions()};row.append(move)}button(row,'Убрать',async()=>{if(!previewBusy){previewActions.splice(i,1);renderPreviewActions()}});area.append(row)}renderPreviewFlow()}
const copyDraftButton=el('button','Создать копию');
copyDraftButton.type='button';
copyDraftButton.onclick=previewCopyDraft;
$('previewCancel').after(copyDraftButton);
const syncCopyDraft=()=>{copyDraftButton.hidden=previewEdit==null};
syncCopyDraft();
new MutationObserver(syncCopyDraft).observe($('previewCancel'),{attributes:true,attributeFilter:['hidden']});
function resetPreview(){previewEdit=null;$('previewName').value='';$('previewEvent').value='click';previewActions=[];$('previewSave').textContent='Сохранить сценарий';$('previewCancel').hidden=true;renderPreviewActions()}
function previewName(id,kind){return previewCatalog[kind].find(x=>x.id===id)?.name||'Недоступное устройство'}
function renderPreview(){const area=$('previewList'),log=$('previewLog');area.replaceChildren();log.replaceChildren();for(const s of previewData.scenarios){const box=el('div',undefined,'preview-card');box.append(el('strong',s.name),el('p',previewName(s.trigger.source,'sources')+' · кнопка '+s.trigger.button+' · '+(previewCatalog.events[s.trigger.event]||s.trigger.event)));for(const a of s.actions)box.append(el('p',previewName(a.target,'targets')+' — '+(previewCatalog.actions[a.action]||a.action)));const row=el('div',undefined,'preview-action');const b=el('select'),e=el('select');const src=previewCatalog.sources.find(x=>x.id===s.trigger.source);for(let i=1;i<=(src?.buttons||0);i++)energyOption(b,String(i),'Кнопка '+i);b.value=String(s.trigger.button);for(const [k,v] of Object.entries(previewCatalog.events))energyOption(e,k,v);e.value=s.trigger.event;row.append(b,e);button(row,'Имитировать событие',async()=>previewCall('test',{scenario_id:s.id,button:Number(b.value),event:e.value}));if(previewCatalog.queue_supported&&typeof crypto?.randomUUID==='function')button(row,'В очередь симуляций',async()=>queuePreview({scenario_id:s.id,button:Number(b.value),event:e.value}));button(row,'Изменить',async()=>{previewEdit=s.id;$('previewName').value=s.name;$('previewSource').value=s.trigger.source;previewButtons(s.trigger.button);$('previewEvent').value=s.trigger.event;previewActions=s.actions.map(x=>({...x}));$('previewSave').textContent='Сохранить изменения';$('previewCancel').hidden=false;renderPreviewActions();$('previewName').focus()});button(row,'Удалить',async()=>{if(confirm('Удалить черновик сценария?'))await previewCall('remove',{scenario_id:s.id})});box.append(row);area.append(box)}if(!previewData.scenarios.length)area.append(el('p','Нет сохранённых сценариев.'));for(const t of previewData.tests){const r=t.result,box=el('div',undefined,'preview-card');box.append(el('strong',t.name+' · '+outdoorFormat(t.ts)),el('p',r.source+' · кнопка '+r.button+' · '+r.event),el('p',r.matched?'Условие совпало — имитация':'Условие не совпало'));for(const a of r.planned)box.append(el('small',a.name+' — предполагается: '+a.label));box.append(el('p','Команд отправлено: 0','subtle'));log.append(box)}if(!previewData.tests.length)log.append(el('p','Нет тестов.'))}
let queueListEpoch=0,queueRetryUser=null;
const queueRetryIds=new Map();
function queueItemLabel(item){
 const states={pending:'В очереди',done:'Выполнено',rejected:'Отклонено'};
 const reasons={expired_or_clock_changed:'Истёк срок задания или изменилось время сервера',scenario_changed:'Сценарий был изменён или удалён',invalid_simulation:'Не удалось выполнить симуляцию'};
 return '#'+item.id+' · '+(Object.hasOwn(states,item.state)?states[item.state]:'Неизвестный статус')+' · '+
  (Object.hasOwn(reasons,item.result?.reason)?reasons[item.result.reason]:'Сценарий '+item.scenario_id);
}
async function queueRead(){
 if(!isAdmin()||!previewCatalog.queue_supported)return;
 const user=activeUser,epoch=++queueListEpoch,current=()=>epoch===queueListEpoch&&user===activeUser&&isAdmin();
 try{const data=await api('event-queue');if(!current())return;
 const area=$('previewQueueList');area.replaceChildren();
 $('previewQueueStatus').textContent='Ожидают: '+data.pending+' · Только симуляция, физических команд нет';
 for(const item of data.items||[])area.append(el('p',queueItemLabel(item)));
 }catch(e){if(current())$('previewQueueStatus').textContent=e.message;}
}
async function queuePreview(body){
 if(previewBusy||!isAdmin()||!previewCatalog.queue_supported||typeof crypto?.randomUUID!=='function')return;
 const user=activeUser,current=()=>user===activeUser&&isAdmin();
 if(queueRetryUser!==user){queueRetryUser=user;queueRetryIds.clear()}
 const key=JSON.stringify([body.scenario_id,body.button,body.event]);
 let id=queueRetryIds.get(key);
 if(!id){
  if(queueRetryIds.size>=64){$('previewMessage').textContent='Слишком много запросов без ответа. Проверь очередь перед повтором.';return}
  id=crypto.randomUUID();queueRetryIds.set(key,id);
 }
 previewBusy=true;
 try{
  const result=await api('event-queue',{...body,request_id:id});if(!current())return;
  if(!Number.isSafeInteger(result.id)||result.id<1||!['pending','done','rejected'].includes(result.state))throw Error('Сервер не подтвердил запись в очереди.');
  queueRetryIds.delete(key);
  $('previewMessage').textContent=queueItemLabel({id:result.id,state:result.state,scenario_id:body.scenario_id})+' · Только симуляция';
  await queueRead();
 }catch(e){
  if(current())$('previewMessage').textContent=e.message+' При повторном нажатии с теми же параметрами запрос не будет дублироваться до перезагрузки страницы.';
 }finally{previewBusy=false}
}
$('previewQueueRead').onclick=queueRead;
async function loadPreviews(){const [c,d]=await Promise.all([api('scenario-preview/catalog'),api('scenario-preview')]);previewCatalog=c;previewData=d;const sel=$('previewSource'),prior=sel.value,b=$('previewButton').value;sel.replaceChildren();for(const x of c.sources)energyOption(sel,x.id,x.name);if(c.sources.some(x=>x.id===prior))sel.value=prior;previewButtons(b);renderPreviewActions();renderPreview();if(c.queue_supported)await queueRead()}
async function previewCall(action,body){if(previewBusy)return;if(action==='test'&&previewCatalog.request_id_supported&&typeof crypto?.randomUUID==='function')body={...body,request_id:crypto.randomUUID()};previewBusy=true;try{const r=await api('scenario-preview/'+action,body);$('previewMessage').textContent=action==='test'?(r.matched?'Тест: условие совпало. Команд отправлено: 0':'Тест: условие не совпало'):'Сохранено';if(action==='save'||(action==='remove'&&previewEdit===body.scenario_id))resetPreview();await loadPreviews()}catch(e){$('previewMessage').textContent=e.message}finally{previewBusy=false}}
$('previewSource').onchange=()=>previewButtons(1);$('previewButton').onchange=renderPreviewFlow;$('previewEvent').onchange=renderPreviewFlow;$('previewAdd').onclick=()=>{if(previewActions.length>=20)return;previewActions.push({target:'',action:'toggle'});renderPreviewActions()};$('previewCancel').onclick=resetPreview;
$('previewSave').onclick=()=>{if(previewBusy||!isAdmin())return;const name=$('previewName').value.trim(),trigger={source:$('previewSource').value,button:Number($('previewButton').value),event:$('previewEvent').value},actions=previewActions.map(a=>({...a}));const error=previewValidateDraft(name,trigger,actions,previewCatalog);if(error){$('previewMessage').textContent=error;return}previewCall('save',{scenario_id:previewEdit,name,trigger,actions})};
let labelEditing=null,labelBusy=false;
function labelKey(r,type){return type==='zigbee'?'zigbee:'+r.gateway_id+'/'+r.cid:type==='yandex'?'yandex:'+r.id:'wifi:'+r.id}
async function cloudRoomOptions(edit){
 const box=el('label','План и помещение '),select=el('select');
 box.id='cloudRoomBox';box.append(select);$('labelForm').insertBefore(box,$('labelForm').firstChild);
 const add=(text,value)=>{const o=el('option',text);o.value=String(edit.targets.length);edit.targets.push(value);select.append(o)};
 edit.targets=[];edit.select=select;
 add('Оставить расположение',null);
 add('Снять с плана и вернуть комнату Яндекса',{plan:0,revision:0,room:''});
 const who=activeUser;
 const current=()=>labelEditing===edit&&who===activeUser&&$('labelDialog').open;
 select.onchange=()=>{if(current())$('labelLocation').disabled=select.selectedIndex>0};
 try{
  const list=await api('site-plans');if(!current())return;
  for(const item of list.plans){
   const plan=await api('site-plans/'+item.id);if(!current())return;
   for(const room of plan.objects)if(room.kind==='room'){
    add(plan.name+' · '+room.name,{plan:plan.id,revision:plan.revision,room:room.id});
   }
  }
 }catch(e){if(current())$('labelMessage').textContent='Не удалось загрузить все помещения. '+e.message}
}
function openLabel(r,type){if(!isAdmin()||labelBusy)return;$('cloudRoomBox')?.remove();$('labelLocation').disabled=false;labelEditing={source:labelKey(r,type),type};$('labelOriginal').textContent='Исходное имя: '+(r.name||r.cid||r.id)+(r.room?' · '+r.room:'');$('labelAlias').value=r.local_alias||'';$('labelLocation').value=r.local_location||'';$('labelMessage').textContent='';const dl=$('labelLocations');dl.replaceChildren();for(const loc of [...new Set([...combinedInventory().map(x=>x.location),...yandexData.devices.map(x=>x.display_location||x.room)].filter(Boolean))].sort((a,b)=>a.localeCompare(b,'ru'))){const o=el('option');o.value=loc;dl.append(o)}$('labelDialog').showModal();if(type==='yandex')cloudRoomOptions(labelEditing)}
function applyLabel(result){for(const [items,type] of [[deviceData,'wifi'],[zigbeeData.gateways,'gateway'],[zigbeeData.nodes,'zigbee'],[yandexData.devices,'yandex']])for(const r of items)if(labelKey(r,type)===result.source){r.local_alias=result.alias;r.local_location=result.location;r.display_name=result.alias||r.name||(r.cid?'Узел '+r.cid:'');r.display_location=result.location||(type==='yandex'?r.room||'':'')}}
$('closeLabel').onclick=()=>{if(!labelBusy)$('labelDialog').close()};$('labelReset').onclick=()=>{if(labelEditing?.select){labelEditing.select.selectedIndex=1;labelEditing.select.onchange()}$('labelAlias').value='';$('labelLocation').value=''};$('labelDialog').addEventListener('cancel',e=>{if(labelBusy)e.preventDefault()});
$('labelForm').onsubmit=async e=>{e.preventDefault();if(labelBusy||!labelEditing)return;labelBusy=true;$('labelSave').disabled=true;$('labelMessage').textContent='Сохраняем… ожидаем освобождения контроллера.';try{const r=await api('device-labels',{source:labelEditing.source,alias:$('labelAlias').value,location:$('labelLocation').value,placement:labelEditing.select?labelEditing.targets[labelEditing.select.selectedIndex]:undefined});applyLabel(r);$('labelDialog').close();if($('detailDialog').open)renderDetail();if($('zigbeeDialog').open){const n=zigbeeData.nodes.find(x=>x.gateway_id===zigbeeSelected?.did&&x.cid===zigbeeSelected?.cid);if(n)$('zigbeeTitle').textContent=n.display_name||n.name||'Узел '+n.cid}if($('yandexDeviceDialog').open&&r.source.startsWith('yandex:')){const n=yandexData.devices.find(x=>labelKey(x,'yandex')===r.source);if(n)$('yandexDeviceTitle').textContent=n.display_name||n.name}renderDevices();if(!$('zigbee').hidden)renderZigbee();if(!$('yandex').hidden)renderYandexSelection();}catch(e){$('labelMessage').textContent=e.message;if(e.httpStatus===409&&e.message.startsWith('План изменён')&&labelEditing?.type==='yandex'){const edit=labelEditing;$('cloudRoomBox')?.remove();$('labelLocation').disabled=false;await cloudRoomOptions(edit);if(labelEditing===edit)$('labelMessage').textContent='План изменён. Выберите помещение ещё раз; введённые имя и расположение сохранены в форме.'}}finally{labelBusy=false;$('labelSave').disabled=false}};
if(typeof matchMedia==='function'){const mobileFilters=matchMedia('(max-width:760px)');$('deviceFilterPanel').open=!mobileFilters.matches;mobileFilters.addEventListener?.('change',e=>{$('deviceFilterPanel').open=!e.matches})}
const subtabState={energy:'Overview',alerts:'Conditions'};
const ruleDrafts={};const ruleFields=['alertName','alertSource','alertMetric','alertOp','alertThreshold','alertHold','alertDaily'];
function captureRuleDraft(){const kind=$('alertKind').value;ruleDrafts[kind]={fields:Object.fromEntries(ruleFields.map(id=>[id,$(id).value])),editing:alertEditing,message:$('alertMessage').textContent}}
function restoreRuleDraft(kind){$('alertKind').value=kind;resetAlert();$('alertMessage').textContent='';const draft=ruleDrafts[kind];if(!draft)return;alertEditing=draft.editing;alertSources(draft.fields.alertSource,draft.fields.alertMetric);for(const id of ruleFields)if(id!=='alertSource'&&id!=='alertMetric')$(id).value=draft.fields[id];$('alertSave').textContent=alertEditing?'Сохранить изменения':'Создать правило';$('alertCancel').hidden=!alertEditing;$('alertMessage').textContent=draft.message;alertKindUI()}

function setSubtab(group,key,focus=false){
 const buttons=[...document.querySelectorAll('[data-subgroup="'+group+'"]')];if(!buttons.some(b=>b.dataset.subtab===key&&!b.hidden))return;if(group==='alerts'&&alertBusy)return;
 subtabState[group]=key;
 for(const b of buttons){const active=b.dataset.subtab===key;b.setAttribute('aria-selected',String(active));b.tabIndex=active?0:-1;$(b.getAttribute('aria-controls')).hidden=!active;if(active&&focus)b.focus()}
 if(group==='alerts'&&(key==='Conditions'||key==='Schedule')){
  const daily=key==='Schedule',editor=$('sharedRuleEditor'),target=$('alertsPane'+key);target.append(editor);
  if($('alertKind').value!==(daily?'daily':'threshold')){captureRuleDraft();restoreRuleDraft(daily?'daily':'threshold')}
  $('ruleEditorTitle').textContent=daily?'Ежедневное напоминание':'Условие по показанию';$('ruleListTitle').textContent=daily?'Расписания':'Условные правила';renderAlerts()
 }
}
for(const b of document.querySelectorAll('[data-subgroup]')){
 b.onclick=()=>setSubtab(b.dataset.subgroup,b.dataset.subtab);
 b.onkeydown=e=>{const bs=[...document.querySelectorAll('[data-subgroup="'+b.dataset.subgroup+'"]')],i=bs.indexOf(b);let n;if(e.key==='ArrowRight')n=(i+1)%bs.length;else if(e.key==='ArrowLeft')n=(i+bs.length-1)%bs.length;else if(e.key==='Home')n=0;else if(e.key==='End')n=bs.length-1;else return;e.preventDefault();setSubtab(b.dataset.subgroup,bs[n].dataset.subtab,true)}
}
document.addEventListener('click',e=>{for(const m of document.querySelectorAll('.device-menu[open]'))if(!m.contains(e.target))m.open=false});
