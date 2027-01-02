async function refreshSettingsPage(){void refreshEdgeNodes();const jobs=[uiSettings(),timezoneSettings()];const results=await Promise.allSettled(jobs);const failed=results.find(x=>x.status==='rejected');if(failed)msg('Часть настроек недоступна: '+failed.reason.message)}
async function uiSettings(){const box=$('uiSettingsSummary');box.replaceChildren();const d=await api('health');uiTile(box,'Версия',d.version);uiTile(box,'Сервер',d.status==='ok'?'Отвечает':d.status);uiTile(box,'Wi-Fi реле',d.control_enabled?'Разрешено по списку':'Заблокировано');uiTile(box,'Zigbee реле',d.zigbee_control_enabled?'Разрешено по списку':'Заблокировано')}
let githubNoticeBusy=false,uiReleaseInfo=null,uiOfferedVersion='',uiOfferCandidate=null,uiReloadAfterUpdate=false;
function updateOffer(m){
 const d=$('updateDialog');if(uiUpdateTarget||(d.open&&uiOfferCandidate?.sha256===m.sha256))return;uiOfferCandidate=m;uiReloadAfterUpdate=false;
 $('updateDialogTitle').textContent='Доступно обновление';$('updateDialogVersion').textContent='HomeAiServer v'+m.version;
 const info=uiReleaseInfo?.latest_version===m.version?uiReleaseInfo:null;
 $('updateNotes').textContent=info?.notes?.trim()||'Новая стабильная версия HomeAiServer.';
 $('updateSize').textContent=Number.isFinite(m.bytes)?'Размер: '+(m.bytes/1048576).toLocaleString('ru-RU',{maximumFractionDigits:1})+' МБ':'';
 $('updateNotesBox').hidden=false;$('uiUpdateProgress').hidden=true;$('updateDialogInstall').hidden=false;$('updateDialogInstall').disabled=false;
 $('updateDialogLater').hidden=false;$('updateDialogLater').textContent='Позже';if(!d.open)d.showModal();
}
async function refreshGithubNotice(){
 const notice=$('githubUpdateNotice'),who=activeUser;if(!who?.owner||$('panel').hidden){notice.hidden=true;return}
 if(githubNoticeBusy||uiUpdateTarget)return;githubNoticeBusy=true;
 try{
  const st=await api('updates/staged');if(who!==activeUser)return;
  if(st.pending){uiStartUpdatePoll();return}
  if(st.candidate){uiStaged=st.candidate;notice.hidden=false;$('githubUpdateNoticeText').textContent='Доступно обновление v'+st.candidate.version;
   if((uiOfferedVersion!==st.candidate.version||($('updateDialog').open&&uiOfferCandidate?.sha256!==st.candidate.sha256))&&!document.hidden){try{uiReleaseInfo=await api('updates/check')}catch{}if(who!==activeUser)return;uiOfferedVersion=st.candidate.version;updateOffer(st.candidate)}return}
  if(st.on_demand){uiStaged=null;notice.hidden=true;return}const d=await api('updates/check');if(who!==activeUser)return;uiReleaseInfo=d;notice.hidden=!d.newer;
  $('githubUpdateNoticeText').textContent=d.newer?'Доступна новая версия v'+d.latest_version+' · '+(d.package_available?'Подготовка обновления':'Пакет пока недоступен'):'';
 }catch(e){if(who===activeUser)notice.hidden=true}finally{githubNoticeBusy=false}
}
$('githubUpdateNoticeOpen').onclick=()=>run(()=>page('systemUpdates'));
$('updateDialogLater').onclick=()=>{if(!uiUpdateTarget){$('updateDialog').close();if(uiReloadAfterUpdate)window.location.reload()}};
$('updateDialog').addEventListener('cancel',e=>{if(uiUpdateTarget)e.preventDefault()});
setInterval(()=>{if(!document.hidden)refreshGithubNotice().catch(()=>{})},60000);
let uiUpdateBusy=false,uiStaged=null;
let uiUpdatePoll=null,uiUpdateReading=false,uiUpdateTarget=null,uiUpdateStarted=0;
const uiUpdateSteps={downloading:[null,'Скачивание выбранного подписанного релиза'],failed_download_retry:[null,'Скачивание или проверка не удалась. Рабочая версия не изменена.'],queued:[0,'Запрос принят. Ожидание службы обновления.'],checking:[1,'Проверка подписи и контрольной суммы'],verified:[2,'Пакет проверен. Проверка совместимости'],backup:[3,'Создание резервной копии'],switching:[4,'Замена файлов и переключение версии'],restarting:[5,'Перезапуск сервера'],healthcheck:[5,'Проверка работоспособности новой версии'],rollback:[null,'Возврат к предыдущей версии'],installed:[6,'Обновление установлено'],failed_previous_restored:[null,'Ошибка установки. Предыдущая версия восстановлена'],failed_service_unhealthy:[null,'Ошибка: служба не прошла проверку'],failed_service_not_stopped:[null,'Не удалось остановить службу'],failed_verification_manual_restart_required:[null,'Пакет не прошёл проверку. Требуется ручной перезапуск'],unknown:[null,'Статус службы обновления пока неизвестен']};
function uiRenderUpdate(stage,detail=''){const box=$('uiUpdateProgress'),bar=$('uiUpdateBar'),step=$('uiUpdateStep');box.hidden=false;const item=uiUpdateSteps[stage]||uiUpdateSteps.unknown;const done=stage==='installed',failed=stage.startsWith('failed_');step.textContent=done?'Обновление установлено':failed?(stage==='failed_previous_restored'?'Предыдущая версия восстановлена':'Не удалось обновить сервер'):stage==='rollback'?'Восстановление предыдущей версии…':stage==='downloading'?'Скачивание обновления…':stage==='unknown'?'Восстановление соединения…':'Установка обновления…';if(item[0]===null)bar.removeAttribute('value');else bar.value=item[0];$('uiUpdateHint').textContent=done?'Сервер работает на новой версии.':stage==='failed_download_retry'?'Рабочая версия сохранена. Можно повторить скачивание вручную.':failed?'Подробности доступны в настройках.':'Настройки и данные сохраняются.';$('uiTechnicalInfo').textContent=item[1]+(detail?' · '+detail:'');$('updateDialogTitle').textContent=done?'Обновление завершено':failed?'Ошибка обновления':'Установка обновления';$('updateNotesBox').hidden=true;$('updateDialogInstall').hidden=true;$('updateDialogLater').hidden=!done&&!failed;$('updateDialogLater').textContent='Закрыть';if(!$('updateDialog').open&&(uiUpdateTarget||(!done&&!failed&&stage!=='unknown'))) $('updateDialog').showModal()}
function uiStopUpdatePoll(){if(uiUpdatePoll!==null)clearInterval(uiUpdatePoll);uiUpdatePoll=null}
function uiStartUpdatePoll(){if(uiUpdatePoll===null)uiUpdatePoll=setInterval(()=>uiCheckStaged(true),2000)}
async function uiCheckStaged(poll=false){
 if(uiUpdateReading||!activeUser?.owner)return;
 uiUpdateReading=true;const box=$('uiLocalUpdate'),button=$('uiInstallStaged');button.disabled=true;
 try{
  const r=await fetch('/api/updates/staged',{cache:'no-store',signal:AbortSignal.timeout(5000)});
  if(r.status===401){
   if(uiUpdateTarget){const health=await fetch('/api/health',{cache:'no-store',signal:AbortSignal.timeout(5000)});if(health.ok){const info=await health.json();if(info.status==='ok'&&info.version===uiUpdateTarget){uiStopUpdatePoll();$('uiUpdateHint').textContent='Сервер запустился на новой версии. Переподключение…';window.location.reload();return}}$('uiUpdateHint').textContent='Восстановление соединения…';if(Date.now()-uiUpdateStarted>300000){uiStopUpdatePoll();$('uiUpdateHint').textContent='Сеанс завершён. Войдите снова для проверки результата.';$('updateDialogLater').hidden=false;uiUpdateTarget=null}return}
   uiStopUpdatePoll();
   showLogin();return
  }
  if(!r.ok)throw Error('HTTP '+r.status);
  const s=await r.json();
  box.hidden=!s.enabled;if(!s.enabled){uiStopUpdatePoll();return}
  uiStaged=s.candidate;
  const p=s.progress||{},stage=p.stage||'unknown';
  let currentStage=stage;
  if(!s.pending&&!uiUpdateTarget&&s.on_demand&&s.candidate&&stage==='installed')currentStage='ready';
  if(s.pending&&(stage==='ready'||stage==='unknown'||stage==='installed'||stage.startsWith('failed_')))currentStage='queued';
  if(!s.pending&&stage==='installed'&&p.version!==s.installed_version)currentStage='unknown';
  if(uiUpdateTarget&&stage==='installed'&&p.version!==uiUpdateTarget)currentStage='unknown';
  $('uiLocalUpdateInfo').textContent=uiStaged?'Доступна версия '+uiStaged.version+(s.on_demand?' · скачивание после нажатия':''):s.check_error||'Нет готового обновления.';$('uiServerVersion').textContent='v'+s.installed_version;
  if(currentStage!=='ready'&&(currentStage!=='unknown'||s.pending||uiUpdateTarget))uiRenderUpdate(currentStage,currentStage==='installed'?'v'+p.version+(typeof p.commit==='string'&&/^[0-9a-f]{40}$/i.test(p.commit)?' · '+p.commit.slice(0,12):''):'');
  else $('uiUpdateProgress').hidden=true;
  const finished=!s.pending&&(currentStage==='installed'||currentStage.startsWith('failed_'));
  if(finished){const wasTarget=uiUpdateTarget;if(wasTarget&&currentStage==='installed')uiReloadAfterUpdate=true;uiUpdateTarget=null;uiStopUpdatePoll();try{sessionStorage.removeItem('tuya-update-target')}catch{}if(!wasTarget&&!s.pending&&!$('updateDialog').open)$('uiUpdateProgress').hidden=true;if(currentStage==='installed'){$('uiUpdateHint').textContent='Текущая версия подтверждена сервером.';$('uiServerVersion').textContent='v'+s.installed_version;}}
  else if(s.pending||uiUpdateTarget){uiStartUpdatePoll();if(uiUpdateStarted&&Date.now()-uiUpdateStarted>300000){uiStopUpdatePoll();$('uiUpdateHint').textContent='Результат пока не подтверждён. Проверьте состояние сервера.';$('updateDialogLater').hidden=false;uiUpdateTarget=null;}}
  else uiStopUpdatePoll();
  button.disabled=!uiStaged||s.pending||!!uiUpdateTarget||(currentStage.startsWith('failed_')&&currentStage!=='failed_download_retry')||['downloading','checking','verified','backup','switching','restarting','healthcheck','rollback'].includes(currentStage);
 }catch(e){box.hidden=false;if(poll||uiUpdateTarget){uiRenderUpdate('unknown');$('uiUpdateHint').textContent='Сервер временно недоступен или занят. Ожидаем ответа, установка не повторяется.';if(uiUpdateStarted&&Date.now()-uiUpdateStarted>300000){uiStopUpdatePoll();$('uiUpdateHint').textContent='Результат не подтверждён. Проверьте службу обновления.'}}else $('uiLocalUpdateInfo').textContent=e.message}
 finally{uiUpdateReading=false}
}

$('uiInstallStaged').onclick=()=>{if(uiStaged&&activeUser?.owner&&!uiUpdateTarget)updateOffer(uiStaged)};
$('updateDialogInstall').onclick=async()=>{if(!uiOfferCandidate||!activeUser?.owner||uiUpdateTarget)return;const m=uiOfferCandidate;if(!uiStaged||m.version!==uiStaged.version||m.commit!==uiStaged.commit||m.sha256!==uiStaged.sha256){$('updateDialog').close();await uiCheckStaged();$('uiLocalUpdateInfo').textContent='Обновление изменилось. Откройте его повторно.';return}const b=$('uiInstallStaged');b.disabled=true;uiUpdateTarget=m.version;uiUpdateStarted=Date.now();try{sessionStorage.setItem('tuya-update-target',m.version)}catch{}uiRenderUpdate('queued');try{await api('updates/install-staged',{version:m.version,commit:m.commit,sha256:m.sha256});uiStartUpdatePoll();await uiCheckStaged(true)}catch(e){$('uiLocalUpdateInfo').textContent='Ответ на запрос: '+e.message+'. Проверяем состояние, не отправляя повторную команду.';uiStartUpdatePoll()}};
async function uiUpdates(){if(uiUpdateBusy)return;uiUpdateBusy=true;const status=$('uiUpdateStatus'),button=$('uiUpdateRefresh');button.disabled=true;status.textContent='Проверка обновлений…';try{const health=await api('health');$('uiServerVersion').textContent='v'+health.version;const d=await api('updates/check');uiReleaseInfo=d;status.textContent=d.newer?(d.package_available?'Доступна версия '+d.latest_version:'Новый выпуск пока недоступен для установки'):'Установлена последняя доступная версия';$('uiTechnicalInfo').textContent='Архитектура: '+d.architecture+' · Установленная версия: '+health.version;}catch(e){status.textContent='Не удалось проверить обновления. '+e.message}finally{uiUpdateBusy=false;button.disabled=false;await uiCheckStaged()}}

$('uiDiagRefresh').onclick=()=>run(uiDiagnostics);$('uiEventRefresh').onclick=()=>run(uiLoadEvents);$('uiEventSearch').oninput=uiRenderEvents;$('obsEventDate').onchange=uiRenderEvents;$('obsEventReset').onclick=()=>{$('uiEventSearch').value='';$('obsEventDate').value='';uiRenderEvents()};$('obsEventCsv').onclick=()=>obsExportEvents('csv');$('obsEventJson').onclick=()=>obsExportEvents('json');$('obsIntegrationRefresh').onclick=()=>run(obsIntegrations);$('uiSettingsRefresh').onclick=()=>run(refreshSettingsPage);$('uiUpdateRefresh').onclick=()=>run(uiUpdates);

async function page(id,edgeAction,edgeTarget){if(!allowedPage(id)||!site.allowNavigation(id))return;const planPage=id==='sitemap'||id==='siteEditor';if(id!=='cameras'){requestedMapCamera=null;stopLive();stopArchive();}if(id!=='systemSettings'&&id!=='userAccounts')void syncTimezone().catch(()=>{});const changed=mobilePage!==id;updateMobileNav(id);const showPlan=site.mount(id);document.querySelectorAll('.page').forEach(p=>p.hidden=p.id!==(planPage?'sitePage':id));$('nav').classList.remove('mobile-open');$('menuToggle').setAttribute('aria-expanded','false');if(changed)window.scrollTo(0,0);if(id==='userAccounts'){await loadUsers();return;}if(id==='cloud')await cloudStatus();if(id==='integrations')await obsIntegrations();if(['overview','devices'].includes(id))await loadDevices();if(id==='overview')loadOverviewLive(true).catch(()=>{});if(id==='zigbee')await loadZigbee();if(id==='yandex')await loadYandex();if(id==='energy')await loadEnergy();if(id==='climate')await loadClimate();if(id==='cameras'){if(videoTab==='live')await refreshLive();else if(videoTab==='archive')await prepareArchive();else await frigateCheck();}if(id==='alerts')await Promise.all([loadAlerts(true),loadPreviews(),obsCompoundLoad(true),obsScheduleLoad()]);if(id==='diagnostics')await uiDiagnostics();if(id==='events')await uiLoadEvents();if(showPlan)await site.open();if(id==='systemSettings'){await refreshSettingsPage();}if(id==='systemUpdates')await uiUpdates();if(id==='discovery')void edgeSearch(edgeAction,edgeTarget);else edgeEpoch++;if(['devices','discovery','energy'].includes(id))await espRefresh();}
$('nav').onclick=e=>{const b=e.target.closest('button[data-page]');if(b&&!b.hidden)run(()=>page(b.dataset.page))};
$('loginForm').onsubmit=e=>{e.preventDefault();run(async()=>{const r=await api('login',{username:$('username').value,password:$('password').value,...($('rememberLan').checked&&!$('rememberBox').hidden?{remember_lan:true}:{})});$('rememberLan').checked=false;activeUser=r.user;setTransport(r);$('password').value='';showPanel();await page('overview')})};
$('logout').onclick=()=>run(async()=>{await api('logout',{});$('key').value='';selected=null;$('dpPanel').hidden=true;$('dpRows').replaceChildren();$('dps').textContent='';$('dps').hidden=true;showLogin()});
$('deviceForm').onsubmit=async e=>{e.preventDefault();const b=e.target.querySelector('button');b.disabled=true;$('editMessage').textContent='';try{
 if(!/^[A-Za-z0-9_-]{1,128}$/.test($('did').value.trim()))throw Error('В Device ID допустимы латинские буквы, цифры, дефис и подчёркивание.');
 if(!$('dname').value.trim())throw Error('Введите название устройства.');
 const parts=$('ip').value.trim().split('.');
 if(parts.length!==4||parts.some(v=>!/^(0|[1-9][0-9]{0,2})$/.test(v)||Number(v)>255))throw Error('Проверьте IPv4 устройства.');
 if($('key').value&&new TextEncoder().encode($('key').value).length!==16)throw Error('Local Key должен занимать 16 байт.');
 await api('devices',{id:$('did').value.trim(),name:$('dname').value.trim(),address:$('ip').value.trim(),version:$('ver').value,local_key:$('key').value,new_only:!$('did').readOnly});$('key').value='';$('editDialog').close();$('scanRows').replaceChildren();await loadDevices(true);msg(inventorySources.has('wifi')?'Устройство сохранено':'Устройство сохранено. Список пока не обновлён')}catch(err){$('editMessage').textContent=err.httpStatus===409?'Device ID или IP уже зарегистрирован. Проверьте существующую карточку.':err.httpStatus===400?'Проверьте параметры и убедитесь, что IPv4 входит в разрешённые сети сервера.':err.message}finally{b.disabled=false}};
let espCommandBusy=false,espNodes=[],espAccount=null,espBusy=false,espHistoryTarget=null,espHistorySeq=0;
function espMapEntries(){return isAdmin()&&espAccount===activeUser?espNodes.map(n=>[n.source_key,{type:'esphome',raw:n,name:n.name,location:'',online:n.online,status:n.online?'В сети':'Нет свежих данных'}]):[]}
function espText(e){if(e.value!==null&&e.value!==undefined&&['cover','lock','alarm_control_panel','media_player'].includes(e.kind))return 'Код состояния: '+e.value;return e.value===null||e.value===undefined?'Нет данных':typeof e.value==='boolean'?(e.value?'Вкл.':'Выкл.'):String(e.value)+(e.unit?' '+e.unit:'')}
function espCard(n,mode){
 const box=el('div',undefined,'device-card');box.append(artworkHeading({type:'esphome',raw:n,name:n.name},n.name||'ESPHome'),el('small',(n.online?'В сети':'Нет свежих данных')+' · '+n.address+' · '+n.firmware));
 const list=mode==='energy'?n.entities.filter(e=>e.kind==='sensor'&&['power','energy','voltage','current','frequency','power_factor','apparent_power','reactive_power'].includes(e.class)):n.entities;
 if(!list.length)box.append(el('p','Нет компонентов для отображения','subtle'));
 const items=el('div',undefined,'grid');
 for(const e of list){const t=el('div',undefined,'tile');t.append(el('small',e.name+' · '+e.kind),el('b',espText(e)));
  if(['sensor','number'].includes(e.kind)){const b=el('button','История');b.type='button';b.onclick=()=>run(()=>espOpenHistory(n,e));t.append(b)}
  if(mode!=='energy'&&e.switch_allowed===true&&typeof e.value==='boolean'&&activeUser?.owner){
   const b=el('button',e.value?'Выключить…':'Включить…');b.type='button';b.disabled=espCommandBusy;
   b.onclick=()=>run(async()=>{if(espCommandBusy||!activeUser?.owner||!confirm((e.value?'Выключить ':'Включить ')+n.name+' · '+e.name+'?'))return;
    espCommandBusy=true;b.disabled=true;try{const r=await api('esphome/switch',{id:n.id,key:e.key,expected:e.value,value:!e.value});
    msg(r.status==='confirmed'?'Состояние подтверждено ESPHome':r.status==='rejected'?'Команда отклонена до отправки':'Состояние не подтверждено. Не повторяйте без проверки.');
    }catch(err){msg('Результат не подтверждён: '+err.message)}finally{espNodes=[];espCommandBusy=false;espRender();await espRefresh()}
   });t.append(b)
  }
  items.append(t)
 }
 box.append(items);
 if(mode==='registry'){const b=el('button','Удалить узел','danger');b.onclick=()=>run(async()=>{if(!confirm('Удалить узел и его историю? Сначала удалите привязки к карте и правилам.'))return;b.disabled=true;try{await api('esphome/remove',{id:n.id});await espRefresh()}finally{b.disabled=false}});box.append(b)}
 return box
}
function espRender(){
 for(const id of ['espDeviceCards','espRegistryCards','espEnergyCards'])$(id).replaceChildren();
 const show=isAdmin()&&espAccount===activeUser;$('espDevicePanel').hidden=!show;$('espEnergyPanel').hidden=!show;
 if(!show)return;
 for(const n of espNodes){$('espDeviceCards').append(espCard(n,'devices'));$('espRegistryCards').append(espCard(n,'registry'));if(n.entities.some(e=>e.kind==='sensor'&&['power','energy','voltage','current','frequency','power_factor','apparent_power','reactive_power'].includes(e.class)))$('espEnergyCards').append(espCard(n,'energy'))}
 $('espDeviceStatus').textContent=espNodes.length?'Узлов: '+espNodes.length+' · опрос на сервере':'Нет зарегистрированных узлов';
 if(!$('espEnergyCards').children.length)$('espEnergyCards').append(el('p','Нет зарегистрированных электрических датчиков ESPHome','subtle'));
}
async function espRefresh(){
 if(!isAdmin()){espNodes=[];espAccount=null;espRender();return}
 if(espBusy||espCommandBusy)return;const who=activeUser;if(espAccount!==who){espNodes=[];espAccount=who;espRender()}
 espBusy=true;try{const d=await api('esphome/nodes');if(who!==activeUser||espCommandBusy)return;espNodes=d.nodes;espAccount=who;espRender();if(!$('sitemap').hidden)site.updateEsp()}
 catch(e){if(who===activeUser){espNodes=[];espRender();$('espDeviceStatus').textContent='Нет связи с реестром ESPHome';$('espNativeStatus').textContent=e.message}}
 finally{espBusy=false}
}
$('espNativeAdd').onclick=()=>run(async()=>{const b=$('espNativeAdd'),key=$('espNativeKey');if(!isAdmin()||location.protocol!=='https:')throw Error('Требуется защищённый вход администратора');b.disabled=true;$('espNativeStatus').textContent='Проверка зашифрованного соединения…';try{const d=await api('esphome/nodes',{address:$('espNativeIP').value.trim(),port:Number($('espNativePort').value),key:key.value.trim()});$('esphomeRows').replaceChildren();$('espNativeStatus').textContent='Добавлен '+d.name+' · компонентов '+d.components;await espRefresh()}catch(e){$('espNativeStatus').textContent=e.message;throw e}finally{key.value='';b.disabled=false}});
async function espOpenHistory(n,e){espHistoryTarget={id:n.id,key:e.key};$('espHistoryTitle').textContent=n.name+' · '+e.name;$('espHistoryDialog').showModal();await espHistoryLoad()}
async function espHistoryLoad(){
 const target=espHistoryTarget;if(!target||!isAdmin())return;
 const seq=++espHistorySeq,who=activeUser,hours=Number($('espHistoryHours').value);$('espHistoryStatus').textContent='Загрузка…';$('espHistoryGraph').replaceChildren();$('espHistoryRows').replaceChildren();
 try{const d=await api('esphome/history?'+new URLSearchParams({...target,hours:String(hours)}));if(seq!==espHistorySeq||who!==activeUser||!$('espHistoryDialog').open)return;
 const pts=d.points.filter(p=>Number.isFinite(p.value)&&Number.isFinite(p.ts));$('espHistoryStatus').textContent=pts.length?'Подтверждённые показания · '+d.unit+' · '+pts.length+' интервалов':'Нет истории за период';
 if(!pts.length)return;
 const svg=$('espHistoryGraph'),lo=Math.min(...pts.map(p=>p.min)),hi=Math.max(...pts.map(p=>p.max)),t0=pts[0].ts,t1=Math.max(t0+d.bucket_seconds,pts.at(-1).ts);
 const x=t=>50+(t-t0)/(t1-t0)*570,y=v=>210-(v-lo)/(hi-lo||1)*180;
 svg.append(energySVG('line',{x1:50,y1:30,x2:50,y2:210,stroke:'#8b7453'}),energySVG('line',{x1:50,y1:210,x2:620,y2:210,stroke:'#8b7453'}),energySVG('text',{x:4,y:25,fill:'currentColor','font-size':11},String(hi)),energySVG('text',{x:4,y:226,fill:'currentColor','font-size':11},String(lo)));
 let prior=null;for(const p of pts){if(prior&&p.ts-prior.ts===d.bucket_seconds)svg.append(energySVG('line',{x1:x(prior.ts),y1:y(prior.value),x2:x(p.ts),y2:y(p.value),stroke:'#e4bd78','stroke-width':2}));svg.append(energySVG('circle',{cx:x(p.ts),cy:y(p.value),r:2,fill:'#e4bd78'}));prior=p}
 for(const p of pts.slice(-100).reverse()){const r=$('espHistoryRows').insertRow();cell(r,formatStamp(p.ts));cell(r,Number(p.value.toFixed(3))+' '+d.unit);cell(r,Number(p.min.toFixed(3)));cell(r,Number(p.max.toFixed(3)))}
 }catch(e){if(seq===espHistorySeq&&who===activeUser)$('espHistoryStatus').textContent=e.message}
}
$('espHistoryHours').onchange=()=>run(espHistoryLoad);$('espHistoryClose').onclick=()=>$('espHistoryDialog').close();$('espHistoryDialog').onclose=()=>{espHistorySeq++;espHistoryTarget=null};
setInterval(()=>{if(isAdmin()&&!document.hidden&&!$('panel').hidden&&!document.querySelector('dialog[open]')&&['devices','discovery','energy','sitemap'].some(id=>!$(id).hidden)&&!$('espNativeAdd').disabled)espRefresh().catch(()=>{})},15000);
function localScanCell(r,d){
 const state=d.registry?.state;
 const labels={added:'✓ Уже добавлено',new:'Новое устройство',address_changed:'Уже добавлено · изменился IP',address_conflict:'Конфликт адреса',unknown:'Идентификатор неизвестен'};
 const td=cell(r,''),s=el('p',labels[state]||'Статус неизвестен');
 if(state==='address_changed')s.textContent+=d.registry.stored_address?' · ранее '+d.registry.stored_address:' · адрес не задан';
 s.setAttribute('role','status');td.append(s);return td;
}
$('esphomeScan').onclick=()=>run(async()=>{if(!isAdmin())return;const who=activeUser,b=$('esphomeScan');b.disabled=true;try{msg('Поиск ESPHome…');$('esphomeRows').replaceChildren();const ds=await api('esphome/discover',{});if(who!==activeUser||!isAdmin())return;for(const d of ds){const r=$('esphomeRows').insertRow();cell(r,d.name);cell(r,d.address);cell(r,d.api_port??'—');cell(r,d.web_port??'—');const td=localScanCell(r,d),state=d.registry?.state;if(state==='new'||state==='unknown')button(td,'Выбрать',()=>{if(who!==activeUser||!isAdmin())return;$('esphomeIP').value=d.address;$('esphomePort').value=d.web_port??80;$('espNativeIP').value=d.address;$('espNativePort').value=d.api_port??6053})}msg('Найдено узлов ESPHome: '+ds.length)}finally{b.disabled=false}});
$('esphomeRead').onclick=()=>run(async()=>{const b=$('esphomeRead');b.disabled=true;$('esphomeResult').textContent='Чтение…';try{const d=await api('esphome/read',{address:$('esphomeIP').value.trim(),port:Number($('esphomePort').value),domain:$('esphomeDomain').value,entity:$('esphomeEntity').value.trim()});$('esphomeResult').textContent=d.id+' · '+d.state+' · '+d.checked_at}catch(e){$('esphomeResult').textContent='Нет подтверждённого показания';throw e}finally{b.disabled=false}});
$('discoveryManual').onclick=()=>{if(isAdmin())openEdit()};
$('scan').onclick=()=>run(async()=>{if(!isAdmin())return;const who=activeUser,b=$('scan');b.disabled=true;try{msg('Поиск…');$('scanRows').replaceChildren();const ds=await api('scan',{});if(who!==activeUser||!isAdmin())return;for(const d of ds){const r=$('scanRows').insertRow();cell(r,d.id);cell(r,d.address);cell(r,d.version);
 const td=localScanCell(r,d),state=d.registry?.state;if(d.driver_hint?.id)td.append(el("small",d.driver_hint.title+" · неподтверждённый драйвер","subtle"));
 if(['new','added','address_changed'].includes(state))button(td,state==='new'?'Добавить':'Настройки',async()=>{
  if(who!==activeUser||!isAdmin())return;
  await page('devices');if(who!==activeUser||!isAdmin())return;
  const saved=deviceData.find(x=>x.id===d.id);
  if(saved)openEdit(saved);
  else if(state==='new')openEdit(d);
  else throw Error('Обновите список устройств');
  if(saved&&state==='address_changed')$('editMessage').textContent='Обнаружен адрес '+d.address+'. Проверяйте адрес перед изменением.';
 })}msg('Найдено устройств: '+ds.length)}finally{b.disabled=false}});
$('merge').onclick=()=>run(async()=>{const b=$('merge');b.disabled=true;try{msg('Поиск…');const d=await api('discovery/merge',{});$('scanRows').replaceChildren();msg('Найдено: '+d.found+'; добавлено: '+d.added+'; восстановлено адресов: '+(d.recovered||0));await loadDevices()}finally{b.disabled=false}});
$('importBtn').onclick=()=>run(async()=>{const file=$('importFile').files[0];if(!file||file.size>2000000)throw Error('Выберите JSON до 2 МБ');if(!confirm('Импортировать ключи? Существующие ключи совпадающих Device ID будут обновлены.'))return;const ds=JSON.parse(await file.text());if(!Array.isArray(ds))throw Error('Ожидается массив devices.json');const d=await api('import',{devices:ds});$('importFile').value='';msg('Импортировано: '+d.imported+'; пропущено: '+d.skipped);await loadDevices()});
setInterval(()=>{if(!$('panel').hidden&&!document.hidden&&!$('yandex').hidden&&!visibilityBusy&&!yandexLoading&&!$('yandexDeviceDialog').open)loadYandexAccount().catch(()=>{})},30000);
