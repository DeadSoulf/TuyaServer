let uiEvents=[];
function uiTile(container,label,value){const t=el('div',undefined,'tile');t.append(el('small',label),el('b',String(value??'—')));container.append(t)}
let obsDiagnosticSnapshot=null;
function obsTimingRender(poll){
 const body=$('obsPollTiming');body.replaceChildren();
 const labels={meter:'Счётчики Wi-Fi',sys_meter:'Счётчики SYS',local:'Прочие Wi-Fi',gateway:'Шлюзы',relay:'Zigbee-реле',climate:'Климат'};
 const fmt=v=>Number.isFinite(v)?energyNum(v/1000)+' с':'—';
 const entries=Object.entries(poll?.by_kind_timing||{});
 for(const [key,t] of entries){const row=body.insertRow();cell(row,labels[key]||key);cell(row,t.attempts);cell(row,fmt(t.attempts?t.total_ms/t.attempts:null));cell(row,fmt(t.max_ms));cell(row,fmt(t.gaps?t.total_gap_ms/t.gaps:null));cell(row,fmt(t.gaps?t.max_gap_ms:null))}
 $('obsPollTimingStatus').textContent=entries.length?'Время чтения включает обновление кэша; интервал — между успешными чтениями одного устройства. Снимок: '+formatStamp(poll.reported_at):'Нет измерений: необходим новый запущенный опросчик.';
}
let hostTrend=[],hostTrendUser=null;
function hostTrendRender(parent,host,history){
 const saved=Array.isArray(history?.points)?history.points.filter(p=>Number.isFinite(p.ts)).slice(-288):[];
 if(saved.length){
  hostTrend=saved;hostTrendUser=activeUser;
  drawHostTrend(parent,saved.at(-1).ts,'Ресурсы · сохранённая история за 24 часа');
  return;
 }

 if(hostTrendUser!==activeUser){hostTrend=[];hostTrendUser=activeUser}
 const last=hostTrend.at(-1),now=host.sample_ts;
 if(!Number.isFinite(now))return;
 if(last&&now<last.ts)hostTrend=[];if(last&&now===last.ts)hostTrend.pop();
 const prev=hostTrend.at(-1);
 const ratio=(x,y)=>Number.isFinite(x)&&Number.isFinite(y)&&y>0&&x>=0&&x<=y?100*x/y:null;
 const delta=(x,y)=>Number.isFinite(x)&&Number.isFinite(y)&&x>=y?x-y:null;
 const total=prev?delta(host.cpu_total_ticks,prev.total):null,idle=prev?delta(host.cpu_idle_including_iowait_ticks,prev.idle):null;
 const cpu=total!==null&&idle!==null?ratio(total-idle,total):null;
 const ram=ratio(host.memory_total_bytes-host.memory_available_bytes,host.memory_total_bytes);
 const seconds=prev?now-prev.ts:0;
 const rate=(a,b)=>{const d=delta(a,b);return seconds>0&&d!==null?d/seconds/1024:null};
 const rx=prev?rate(host.network_rx_bytes,prev.rxTotal):null,tx=prev?rate(host.network_tx_bytes,prev.txTotal):null;

 const disk=ratio(host.filesystem_total_bytes-host.filesystem_available_bytes,host.filesystem_total_bytes);
 hostTrend.push({ts:now,total:host.cpu_total_ticks,idle:host.cpu_idle_including_iowait_ticks,cpu,ram:host.memory_available_bytes==null?null:ram,disk:host.filesystem_available_bytes==null?null:disk,rx,tx,rxTotal:host.network_rx_bytes,txTotal:host.network_tx_bytes});
 hostTrend=hostTrend.slice(-120);
 drawHostTrend(parent,now,'Ресурсы · история открытой панели');
}
function drawHostTrend(parent,now,title){
 const outer=el('div',undefined,'preview-card');outer.append(el('strong',title));
 for(const [key,title,color] of [['cpu','CPU (%)','#38bdf8'],['ram','RAM (%)','#22c55e'],['disk','Диск (%)','#eab308'],['rx','Сеть RX (KiB/s)','#38bdf8'],['tx','Сеть TX (KiB/s)','#22c55e']]){
  outer.append(el('p',title));
  const svg=document.createElementNS('http://www.w3.org/2000/svg','svg');svg.setAttribute('viewBox','0 0 300 64');svg.setAttribute('role','img');svg.setAttribute('aria-label',title);svg.style.width='100%';svg.style.maxHeight='80px';
  const network=key==='rx'||key==='tx',max=network?Math.max(1,...hostTrend.map(p=>Number.isFinite(p[key])?p[key]:0)):100;const first=hostTrend[0].ts,span=Math.max(1,now-first);let path='',connected=false,previous=0;
  for(const point of hostTrend){const v=point[key];if(!Number.isFinite(v)){connected=false;continue}const x=2+296*(point.ts-first)/span,y=62-60*v/max;path+=(connected&&point.ts>previous&&point.ts-previous<=900?' L':' M')+x.toFixed(1)+' '+y.toFixed(1);connected=true;previous=point.ts;}
  const line=document.createElementNS(svg.namespaceURI,'path');line.setAttribute('d',path);line.setAttribute('stroke',color);line.setAttribute('fill','none');line.setAttribute('stroke-width','2');svg.append(line);outer.append(svg);
  const current=hostTrend.at(-1)[key];outer.append(el('small',Number.isFinite(current)?current.toFixed(1)+(network?' KiB/s':' %'):'Недостаточно данных'));
 }
 parent.append(outer);
}
async function uiDiagnostics(){obsTimingRender(null);const box=$('uiDiagSummary'),services=$('obsDiagServices');box.replaceChildren();services.replaceChildren();$('diag').textContent='';$('obsDiagExport').disabled=true;obsDiagnosticSnapshot=null;$('obsDiagStamp').textContent='Проверка…';const start=performance.now();const d=await api('diagnostics');const elapsed=performance.now()-start;obsDiagnosticSnapshot=d;obsTimingRender(d.polling);const host=d.host||{};hostTrendRender(box,host,d.host_history);const mib=v=>typeof v==='number'?(v/1048576).toFixed(1)+' MiB':'Нет данных';for(const [k,v] of [['Нагрузка системы (1 мин)',host.load_average_1m??'Нет данных'],['RAM ядра (RSS)',mib(host.core_rss_bytes)],['Доступная RAM',mib(host.memory_available_bytes)],['Свободное место',mib(host.filesystem_available_bytes)],['Сеть RX (накопительно)',mib(host.network_rx_bytes)],['Сеть TX (накопительно)',mib(host.network_tx_bytes)]])uiTile(box,k,v);const sub=d.subsystems||{};for(const [name,key,field] of [['Wi-Fi (подтверждённая связь)','wifi','confirmed_connection'],['Zigbee (статус шлюза)','zigbee','confirmed_gateway_status'],['ESPHome','esphome','confirmed_connection']]){if(sub[key])uiTile(box,name,sub[key][field]+' / '+sub[key].registered)}for(const [k,v] of [['Версия',d.version],['SQLite',d.database==='ok'?'Исправна':d.database],['Устройства Wi-Fi',d.devices],['Время ответа API',Math.round(elapsed)+' мс'],['Режим',d.mode]])uiTile(box,k,v);for(const [k,v] of [['Web API','Отвечает'],['База SQLite',d.database==='ok'?'Исправна':'Ошибка'],['Опрос оборудования',d.polling?'Метрики доступны':'Нет данных'],['Ручное чтение',d.manual_read_enabled?'Разрешено':'Отключено'],['Запись настроек',d.settings_write_enabled?'Разрешена':'Отключена']]){const row=el('div',undefined,'status-row');row.append(el('span',k),el('strong',v));services.append(row)}$('diag').textContent=JSON.stringify(d,null,2);$('obsDiagStamp').textContent='Последняя проверка: '+formatStamp(new Date());$('obsDiagExport').disabled=false}
function obsEventDay(e){return formatStamp(e.ts,{year:'numeric',month:'2-digit',day:'2-digit'}).split('.').reverse().join('-')}
function obsFilteredEvents(){const q=$('uiEventSearch').value.trim().toLowerCase(),date=$('obsEventDate').value;return uiEvents.filter(e=>(!date||obsEventDay(e)===date)&&(!q||String(e.message).toLowerCase().includes(q)||formatStamp(e.ts).toLowerCase().includes(q)||String(e.ts).includes(q)))}
function uiRenderEvents(){const filtered=obsFilteredEvents(),box=$('eventRows'),stats=$('obsEventStats');box.replaceChildren();stats.replaceChildren();uiTile(stats,'Загружено',uiEvents.length);uiTile(stats,'Показано',filtered.length);uiTile(stats,'Сегодня',uiEvents.filter(e=>formatStamp(e.ts,{dateStyle:'short'})===formatStamp(new Date(),{dateStyle:'short'})).length);$('uiEventCount').textContent='Показано '+filtered.length+' из '+uiEvents.length;if(filtered.length){const table=el('table',undefined,'obs-event-table'),head=el('thead'),hr=el('tr'),body=el('tbody');for(const title of ['Время','Событие'])hr.append(el('th',title));head.append(hr);for(const e of filtered){const row=el('tr');row.append(el('td',formatStamp(e.ts)),el('td',String(e.message??'')));body.append(row)}table.append(head,body);box.append(table)}else box.append(el('p','Нет записей'));const bins=Array(24).fill(0);for(const e of filtered){const hh=formatStamp(e.ts,{hour:'2-digit',hourCycle:'h23'});const hour=Number(hh);if(hh!=='—'&&Number.isInteger(hour)&&hour>=0&&hour<24)bins[hour]++}const chart=$('obsEventActivity'),max=Math.max(1,...bins);chart.replaceChildren();for(const [hour,count] of bins.entries()){const bar=el('span');bar.style.height=(count/max*100)+'%';bar.title=String(hour).padStart(2,'0')+':00 — '+count;chart.append(bar)}chart.setAttribute('aria-label',bins.map((count,hour)=>hour+':00 — '+count).join(', '))}
function obsExportEvents(format){const rows=obsFilteredEvents();if(!rows.length){msg('Нет событий для экспорта');return}const cell=v=>{let t=String(v??'');if(/^\s*[=+@-]/.test(t)||/^[\t\r]/.test(t))t="'"+t;return '"'+t.replace(/"/g,'""')+'"'};const value=format==='json'?JSON.stringify(rows.map(e=>({ts:e.ts,message:e.message})),null,2):'\uFEFFВремя,Событие\r\n'+rows.map(e=>[cell(formatStamp(e.ts)),cell(e.message)].join(',')).join('\r\n');const url=URL.createObjectURL(new Blob([value],{type:format==='json'?'application/json':'text/csv;charset=utf-8'}));const link=el('a');link.href=url;link.download='tuyaserver-events.'+format;link.click();setTimeout(()=>URL.revokeObjectURL(url),1000)}
async function loadModuleCatalog(){
 const box=$('moduleCards'),who=activeUser;box.replaceChildren();$('moduleStatus').textContent='Загрузка…';
 try{const d=await api('modules');if(who!==activeUser)return;const modes={builtin:'Встроен',read_only:'Чтение / ограниченные команды',limited:'Ограниченный режим',external_read_only:'Внешний модуль · чтение'};
 const caps={frigate_status:'Проверка связи',camera_inventory:'Камеры',camera_fps:'Частота кадров',camera_frame:'Просмотр кадра',auth:'Авторизация',storage:'Хранилище',updates:'Обновления',discovery:'Поиск',read:'Чтение',profile_guarded_control:'Управление по профилю',encrypted_native:'Шифрование',history:'История',alerts:'Уведомления',map:'Карта',import:'Импорт',cached_read:'Кэш',compound_rules:'Составные правила',guarded_schedules:'Расписания',scenario_simulation:'Симуляция',topology:'Топология',cost_estimate:'Оценка стоимости',plans:'Планы',device_links:'Привязки',camera_fov:'Обзор камер',pwa:'PWA',api_v1:'Мобильный API',explicit_switch_allowlist:'Ручное управление по списку'};
 for(const m of d.modules){const card=el('div',undefined,'tile');card.append(el('b',m.name),el('small',modes[m.mode]||m.mode),el('p',m.capabilities.map(c=>caps[c]||c).join(' · ')));if(m.id==='frigate'){const link=el('button','Открыть камеры');link.type='button';link.onclick=()=>run(()=>page('cameras'));card.append(link)}box.append(card)}
 $('moduleStatus').textContent='Контракт модулей v'+d.contract_version+' · встроенные модули';
 }catch(e){if(who===activeUser)$('moduleStatus').textContent=e.message}
}
