const $=id=>document.getElementById(id);
let houseTimezone='UTC',timezoneBusy=false;
function formatStamp(value,options={dateStyle:'short',timeStyle:'short'}){
 if(value===null||value===undefined||value==='')return '—';
 const d=value instanceof Date?value:typeof value==='number'?new Date(value*1000):new Date(/^\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}(?::\d{2}(?:\.\d+)?)?$/.test(value)?value.replace(' ','T')+'Z':value);
 if(!Number.isFinite(d.getTime()))return '—';
 return new Intl.DateTimeFormat('ru-RU',{...options,timeZone:houseTimezone}).format(d)
}
async function syncTimezone(options=false){
 const d=await api('timezone'+(options?'?options=1':''));
 if(d.timezone!==houseTimezone){houseTimezone=d.timezone;updateClock()}
 return d
}
async function timezoneSettings(){
 const d=await syncTimezone(isAdmin()),sel=$('houseTimezone');
 sel.replaceChildren();for(const z of d.options||[d.timezone])energyOption(sel,z,z);sel.value=d.timezone;sel.disabled=!isAdmin();$('timezoneSave').hidden=!isAdmin();$('timezoneNow').textContent=formatStamp(new Date())
}
$('timezoneSave').onclick=()=>run(async()=>{if(!isAdmin()||timezoneBusy)return;timezoneBusy=true;$('timezoneSave').disabled=true;try{const d=await api('timezone',{timezone:$('houseTimezone').value});houseTimezone=d.timezone;updateClock();$('timezoneMessage').textContent='Сохранено. Время и календарные периоды обновлены.';outdoorData=null;outdoorLoaded=false;outdoorEditing=null;await timezoneSettings()}finally{timezoneBusy=false;$('timezoneSave').disabled=false}});

let activeUser=null,userEditing=false;
const isAdmin=()=>activeUser?.role==='admin',canOperate=()=>isAdmin()||activeUser?.role==='operator';
const roleName=(r,owner=false)=>owner?'Владелец дома':({admin:'Администратор семьи',operator:'Член семьи',viewer:'Гость (просмотр)'})[r]||'—';
let secretAllowed=false;
function setTransport(data){secretAllowed=!!data.secret_transport;$('transportWarning').hidden=!!data.secure_transport;$('familyTransport').hidden=secretAllowed;}
const sharedPages=new Set(['overview','devices','energy','climate','systemSettings','cameras']);
function allowedPage(id){return isAdmin()||sharedPages.has(id)}
function applyAccess(){
 $('edgeTransport').hidden=!isAdmin();
 if(!isAdmin()){edgeListEpoch++;edgeList=[];$('edgeInfo').close();$('edgeInfoBody').replaceChildren();if($('deviceTransport').value==='edge')$('deviceTransport').value='all';$('deviceCards').replaceChildren();$('deviceRows').replaceChildren()}
 if(!isAdmin()){edgeEpoch++;$('edgeFound').replaceChildren();$('edgeScope').replaceChildren()}
 if(!isAdmin()){$('scanRows').replaceChildren();$('esphomeRows').replaceChildren()}
 if(!isAdmin())edgeResetMonitor();
 $('obsBulkOpen').hidden=!canOperate();if(!isAdmin()){$('overviewPlanMount').hidden=true;$('sitemap').hidden=true;}
 $('obsSessionManagement').hidden=!isAdmin();$('frigatePanel').hidden=!activeUser;$('videoTabsettings').hidden=!isAdmin();$('frigateRefresh').hidden=!isAdmin();$('videoStorage').hidden=!isAdmin();if(!isAdmin()&&videoTab==='settings')videoMode('live');if(!isAdmin()){stopLive();stopArchive();cameraDiscoveryView=null;$('onvifDevices').replaceChildren();$('onvifStatus').textContent='';$('cameraRegistry').replaceChildren();$('cameraManagerStatus').textContent='';if($('cameraEditDialog').open)$('cameraEditDialog').close();}
 $('accountInfo').hidden=!activeUser;$('accountInfo').textContent=activeUser?activeUser.username+' · '+roleName(activeUser.role,activeUser.owner):'';
 for(const b of document.querySelectorAll('#nav button[data-page],#sectionTabs button[data-tab-page],button[data-go]'))b.hidden=!allowedPage(b.dataset.page||b.dataset.tabPage||b.dataset.go);
 for(const id of ['addDevice','arrangeCards','siteEdit','userManagement','editDetail','deleteDetail','directTechnical','dpDetails','pilotPanel','zigbeeObservationSection'])$(id).hidden=!isAdmin();
 for(const b of $('mobileNav').querySelectorAll('button[data-mobile-page]'))b.hidden=!allowedPage(b.dataset.mobilePage);
 updateSectionNav(mobilePage);
 for(const key of ['Topology','Outdoor','Journal']){$('energyTab'+key).hidden=!isAdmin();if(!isAdmin())$('energyPane'+key).hidden=true}
 $('zigbeeRawTable').parentElement.hidden=!isAdmin();$('zigbeeRead').hidden=!canOperate();$('refreshDetail').hidden=!canOperate();$('topologySave').hidden=!isAdmin();$('topologyReset').hidden=!isAdmin();$('outdoorSave').hidden=!isAdmin();$('outdoorNow').hidden=!isAdmin();
}
function resetUserForm(){userEditing=false;$('userFormTitle').textContent='Добавить пользователя';$('userForm').reset();$('newUsername').readOnly=false;$('newPassword').required=true;$('saveUser').textContent='Добавить члена семьи';$('cancelUser').hidden=true}
let usersEpoch=0;
async function loadUsers(){
 if(!isAdmin())return false;
 const who=activeUser,epoch=++usersEpoch,box=$('userList'),status=$('usersListStatus'),refresh=$('usersRefresh');
 refresh.disabled=true;box.replaceChildren();status.textContent='Загрузка аккаунтов и прав…';
 try{
  const data=await api('users');if(who!==activeUser||epoch!==usersEpoch||!isAdmin())return false;
  if(!Array.isArray(data.users))throw Error('Некорректный список аккаунтов');
  for(const u of data.users){
   const row=el('div',undefined,'user-entry'),info=el('div',undefined,'user-account-info');
   info.append(el('strong',u.username),el('small',roleName(u.role,u.owner)+(u.enabled?' · активен':' · отключён')+(u.owner?' · основной аккаунт':'')));
   const g=u.grant_counts;let detail;
   if(u.role==='admin')detail='Полный административный доступ в пределах политики сервера';
   else if(g&&['view','control','cameras'].every(k=>Number.isSafeInteger(g[k])&&g[k]>=0))detail=g.view+' просмотр · '+g.control+' управление · '+g.cameras+' камеры (назначено)';
   else detail='Назначенные права: откройте список доступа';
   if(!u.enabled)detail='Вход отключён · '+detail;
   info.append(el('span',detail,'subtle'));row.append(info);
   if(!u.owner&&u.username!==who.username)button(row,'Изменить',async()=>{userEditing=true;$('userFormTitle').textContent='Изменить: '+u.username;$('newUsername').value=u.username;$('newUsername').readOnly=true;$('newRole').value=u.role;$('newEnabled').checked=u.enabled;$('newPassword').value='';$('newPassword').required=false;$('saveUser').textContent='Сохранить';$('cancelUser').hidden=false;$('userMessage').textContent='Пустой пароль сохраняет текущий. Изменение завершает сеансы этого пользователя.';$('userFormTitle').scrollIntoView({block:'start'})});
   if(!u.owner&&u.role!=='admin')button(row,'Права доступа',async()=>openFamilyAccess(u.username));
   box.append(row);
  }
  const count=data.users.filter(u=>!u.owner).length;
  status.textContent='Аккаунтов: '+data.users.length+' · дополнительных: '+count+(count===0?' · Создан только основной аккаунт.':'');
  return true;
 }catch(e){if(who===activeUser&&epoch===usersEpoch)status.textContent='Не удалось загрузить пользователей: '+e.message+'. Нажмите «Обновить список».';return false}
 finally{if(who===activeUser&&epoch===usersEpoch)refresh.disabled=false}
}
$('usersRefresh').onclick=()=>void loadUsers();
let familyAccess=null,familyDraft=new Map(),familyAccessBusy=false,familyAccessEpoch=0;
function accessMatches(mode,source,draft,original){
 const level=draft.get(source);
 switch(mode){
  case 'camera':return source.startsWith('camera:');
  case 'assigned':return !!level;
  case 'hidden':return !level;
  case 'control':return level==='control';
  case 'changed':return (original[source]||'')!==(level||'');
  default:return true;
 }
}
const accessFilter=el('select'),accessSummary=el('p',undefined,'subtle');
accessFilter.setAttribute('aria-label','Фильтр прав доступа');
for(const [v,t] of [['all','Все устройства'],['camera','Камеры'],['assigned','С доступом'],['hidden','Без доступа'],['control','С управлением'],['changed','Изменённые права']])energyOption(accessFilter,v,t);
accessFilter.onchange=renderFamilyAccess;
accessSummary.setAttribute('role','status');
$('familyAccessRows').before(accessFilter,accessSummary);
async function openFamilyAccess(username){
 accessFilter.value='all';accessSummary.textContent='';
 const req=++familyAccessEpoch;familyAccess=null;familyDraft=new Map();$('familyAccessRows').replaceChildren();$('familyAccessEditor').hidden=false;$('familyAccessTitle').textContent='Доступ: '+username;$('familyAccessMessage').textContent='Загрузка…';$('familyAccessSave').disabled=true;
 try{const d=await api('family-access?'+new URLSearchParams({username}));if(req!==familyAccessEpoch||!isAdmin())return;familyAccess=d;familyDraft=new Map(Object.entries(d.grants));$('familyAccessSearch').value='';renderFamilyAccess();$('familyAccessMessage').textContent='Назначенные права с сервера. Изменения применяются только после сохранения.';$('familyAccessSave').disabled=false;$('familyAccessEditor').scrollIntoView({block:'start'})}catch(e){if(req===familyAccessEpoch)$('familyAccessMessage').textContent='Не удалось загрузить права: '+e.message;}
}
function renderFamilyAccess(){
 const area=$('familyAccessRows');area.replaceChildren();if(!familyAccess)return;
 const q=$('familyAccessSearch').value.trim().toLowerCase(),groups=new Map();
 const items=[...familyAccess.devices,...Object.keys(familyAccess.grants).filter(s=>!familyAccess.devices.some(d=>d.source===s)).map(source=>({source,name:'Недоступное устройство',location:'Не в текущем списке',switch_available:false}))];
 const matches=items.filter(d=>accessMatches(accessFilter.value,d.source,familyDraft,familyAccess.grants)&&(!q||[d.name,d.location,d.source].join(' ').toLowerCase().includes(q)));
 const summary=()=>{const changed=items.filter(d=>accessMatches('changed',d.source,familyDraft,familyAccess.grants)).length;
 accessSummary.textContent='Показано '+matches.length+' из '+items.length+' · С доступом '+familyDraft.size+' · Изменений '+changed+'. Групповые кнопки действуют только на показанные строки помещения.';};
 summary();
 area.onchange=()=>{if(['all','camera'].includes(accessFilter.value))summary();else renderFamilyAccess()};
 for(const d of matches){const loc=d.location||'Без помещения';if(!groups.has(loc))groups.set(loc,[]);groups.get(loc).push(d)}
 for(const [loc,devices] of groups){const section=el('div',undefined,'family-room');section.append(el('strong',loc));const actions=el('div',undefined,'dialog-actions');
 button(actions,'Просмотр всем',async()=>{for(const d of devices)familyDraft.set(d.source,'view');renderFamilyAccess()});button(actions,'Скрыть все',async()=>{for(const d of devices)familyDraft.delete(d.source);renderFamilyAccess()});section.append(actions);
 for(const d of devices){const row=el('div',undefined,'family-device'),sel=el('select');sel.setAttribute('aria-label','Доступ: '+d.name);for(const [value,label] of [['','Нет доступа'],['view','Просмотр'],['control','Управление']]){if(value==='control'&&(d.source.startsWith('camera:')||familyAccess.role!=='operator'||!d.switch_available&&familyDraft.get(d.source)!=='control'))continue;energyOption(sel,value,label)}sel.value=familyDraft.get(d.source)||'';if(!sel.value&&familyDraft.get(d.source)==='control'){familyDraft.set(d.source,'view');sel.value='view'}sel.onchange=()=>{if(sel.value)familyDraft.set(d.source,sel.value);else familyDraft.delete(d.source)};row.append(el('span',d.name),sel);section.append(row)}area.append(section)}
 if(!groups.size)area.append(el('p','Нет устройств'));
}
$('familyAccessSearch').oninput=renderFamilyAccess;
$('familyAccessClose').onclick=()=>{familyAccessEpoch++;familyAccess=null;$('familyAccessEditor').hidden=true;};
$('familyAccessSave').onclick=()=>run(async()=>{if(!familyAccess||familyAccessBusy)return;familyAccessBusy=true;$('familyAccessSave').disabled=true;const username=familyAccess.username;try{await api('family-access',{username,revision:familyAccess.revision,grants:Object.fromEntries(familyDraft)});await openFamilyAccess(username);if(familyAccess?.username===username)$('familyAccessMessage').textContent='Права сохранены. Пользователю нужно войти повторно.';await loadUsers()}catch(e){$('familyAccessMessage').textContent=e.message}finally{familyAccessBusy=false;$('familyAccessSave').disabled=!familyAccess}});
$('cancelUser').onclick=resetUserForm;
$('ownPasswordForm').onsubmit=async e=>{e.preventDefault();if(!activeUser)return;const form=$('ownPasswordForm'),button=$('ownPasswordSave'),status=$('ownPasswordStatus');if(button.disabled)return;if(!secretAllowed||location.protocol!=='https:'){status.textContent='Для смены пароля требуется HTTPS.';form.reset();return}if($('ownNewPassword').value!==$('ownRepeatPassword').value){status.textContent='Новые пароли не совпадают.';return}button.disabled=true;status.textContent='Сохранение…';try{await api('account/password',{current_password:$('ownCurrentPassword').value,new_password:$('ownNewPassword').value});form.reset();showLogin()}catch(err){status.textContent=err.message}finally{form.reset();button.disabled=false}};
$('userForm').onsubmit=async e=>{e.preventDefault();if(!isAdmin())return;if(!secretAllowed&&(!userEditing||$('newPassword').value)){ $('userMessage').textContent='Для новых паролей нужен HTTPS или SSH-туннель.';$('newPassword').value='';return}const b=$('saveUser');const created=!userEditing,username=$('newUsername').value.trim().toLowerCase(),role=$('newRole').value;if(role==='admin'&&$('newPassword').value&&$('newPassword').value.length<15){$('userMessage').textContent='Для администратора нужно не менее 15 символов.';return}b.disabled=true;try{await api('users',{username:$('newUsername').value,role:$('newRole').value,enabled:$('newEnabled').checked,password:$('newPassword').value,create:!userEditing});resetUserForm();await loadUsers();$('userMessage').textContent='Сохранено.';if(created&&role!=='admin')await openFamilyAccess(username)}catch(err){$('userMessage').textContent=err.message}finally{$('newPassword').value='';b.disabled=false}};
resetUserForm();
async function api(path,body){
 const opt=body===undefined?{cache:'no-store'}:{method:'POST',cache:'no-store',headers:{'Content-Type':'application/json','X-Tuya-Request':'1'},body:JSON.stringify(body)};
 let r;try{r=await fetch('/api/'+path,opt)}catch(e){mobileConnection(false);throw Error('Нет связи с сервером. Команда не повторяется автоматически.')}
 if(r.status===401&&path!=='login')showLogin();
 let d;try{d=await r.json()}catch(e){mobileConnection(false);throw Error('Сервер вернул некорректный ответ. Команда не повторяется автоматически.')}
 mobileConnection(true);
 if(!r.ok){const err=Error(d&&typeof d.detail==='string'?d.detail:'Ошибка запроса');err.httpStatus=r.status;throw err}
 return d;
}
function mobileConnection(ok){const n=$('mobileConnection');n.hidden=ok;n.textContent=ok?'':'Нет связи с сервером. Показания могут быть устаревшими. Команды не ставятся в очередь.'}
let mobileInstallPrompt=null;
function mobileInstallState(){
 const n=$('mobileInstallInfo'),b=$('mobileInstall'),installed=matchMedia('(display-mode: standalone)').matches||navigator.standalone===true;
 b.hidden=installed||!mobileInstallPrompt;
 n.textContent=installed?'HomeAiServer запущен как приложение.':!window.isSecureContext?'Сейчас HTTP. Для полноценной установки приложения нужен доверенный HTTPS. Можно добавить ярлык страницы через меню браузера.':mobileInstallPrompt?'Нажмите кнопку установки.':'В меню браузера выберите «Установить приложение» или «На экран Домой», если доступно.';
}
window.addEventListener('beforeinstallprompt',e=>{e.preventDefault();mobileInstallPrompt=e;mobileInstallState()});
window.addEventListener('appinstalled',()=>{mobileInstallPrompt=null;mobileInstallState()});
$('mobileInstall').onclick=async()=>{const p=mobileInstallPrompt;if(!p)return;mobileInstallPrompt=null;try{await p.prompt();await p.userChoice}catch(e){msg('Установка не завершена.')}finally{mobileInstallState()}};
window.addEventListener('offline',()=>mobileConnection(false));
window.addEventListener('online',()=>{if(!$('panel').hidden)refreshSystem().catch(()=>{})});
mobileInstallState();
let mobilePage='overview';
const navSectionByPage=Object.freeze({overview:'overview',sitemap:'sitemap',siteEditor:'sitemap',devices:'devices',discovery:'devices',zigbee:'devices',cameras:'cameras',climate:'climate',energy:'climate',alerts:'alerts',events:'alerts',systemSettings:'systemSettings',integrations:'systemSettings',yandex:'systemSettings',cloud:'systemSettings',userAccounts:'systemSettings',diagnostics:'systemSettings',systemUpdates:'systemSettings'});
const mobilePrimary={overview:'overview',sitemap:'overview',devices:'devices',cameras:'cameras',climate:'energy',systemSettings:'systemSettings'};
function setCurrentNav(button,active,exact=true){
 button.classList.toggle('active',active);
 if(active)button.setAttribute('aria-current',exact?'page':'location');else button.removeAttribute('aria-current');
}
function updateSectionNav(id){
 const root=navSectionByPage[id],tabs=$('sectionTabs');let shown=false;
 for(const b of $('nav').querySelectorAll('button[data-page]'))setCurrentNav(b,!b.hidden&&b.dataset.page===root,id===root);
 for(const g of tabs.querySelectorAll('.section-tabs-group')){
  const buttons=[...g.querySelectorAll('button[data-tab-page]')];
  const enabled=buttons.filter(b=>!b.hidden);
  // Visitors do not see inaccessible tabs; the Plan back link appears only while editing.
  g.hidden=g.dataset.section!==root||!(enabled.length>1||id==='siteEditor'&&enabled.length===1);
  if(!g.hidden)shown=true;
  for(const b of buttons)setCurrentNav(b,!g.hidden&&!b.hidden&&b.dataset.tabPage===id);
 }
 tabs.hidden=!shown;
}
function setSidebarCollapsed(collapsed){
 $('panel').classList.toggle('sidebar-collapsed',collapsed);
 const b=$('sidebarToggle'),label=collapsed?'Развернуть меню':'Свернуть меню';
 b.setAttribute('aria-expanded',String(!collapsed));b.setAttribute('aria-label',label);b.setAttribute('title',label);b.querySelector('.nav-label').textContent=label;
 try{localStorage.setItem('homeaiserver-sidebar-collapsed',collapsed?'1':'0')}catch{}
}
$('sidebarToggle').onclick=()=>setSidebarCollapsed(!$('panel').classList.contains('sidebar-collapsed'));
try{setSidebarCollapsed(localStorage.getItem('homeaiserver-sidebar-collapsed')==='1')}catch{}
$('sectionTabs').onclick=e=>{const b=e.target.closest('button[data-tab-page]');if(b&&!b.hidden&&!b.closest('.section-tabs-group').hidden&&allowedPage(b.dataset.tabPage))run(()=>page(b.dataset.tabPage))};
function setMobileMenu(open){
 $('nav').classList.toggle('mobile-open',open);
 $('menuToggle').setAttribute('aria-expanded',String(open));
 if(open)positionMobileMenu();
}
function positionMobileMenu(){
 const nav=$('nav');if(!nav.classList.contains('mobile-open'))return;
 nav.style.setProperty('--menu-top',Math.ceil(document.querySelector('body>header').getBoundingClientRect().bottom)+'px');
 nav.style.setProperty('--menu-bottom',Math.ceil($('mobileNav').getBoundingClientRect().height)+'px');
}
function updateMobileNav(id){
 mobilePage=id;const primary=mobilePrimary[navSectionByPage[id]]||'systemSettings';
 updateSectionNav(id);
 for(const b of $('mobileNav').querySelectorAll('button')){const active=b.dataset.mobilePage===primary;b.classList.toggle('active',active);if(active)b.setAttribute('aria-current','page');else b.removeAttribute('aria-current')}
 setMobileMenu(false);
}
$('mobileNav').onclick=e=>{const b=e.target.closest('button[data-mobile-page]');if(!b||b.hidden)return;const id=b.dataset.mobilePage;
 run(()=>page(id))
};
function msg(s){$('message').textContent=s}
function showLogin(){edgeList=[];edgeListEpoch++;if(activeUser){activeUser=null;window.location.reload();return}activeUser=null;applyAccess();resetUserForm();$('userList').replaceChildren();favoriteEpoch++;favoritesReady=false;favorites=new Set();favoriteOnly=false;$('favoriteCards').replaceChildren();$('headerStatus').hidden=true;$('menuToggle').hidden=true;$('nav').classList.remove('mobile-open');$('menuToggle').setAttribute('aria-expanded','false');for(const id of ['detailDialog','editDialog','zigbeeDialog','yandexDeviceDialog','labelDialog','orderDialog','cardPreferencesDialog','factoryDialog','obsBulkDialog','obsGroupDialog','espHistoryDialog','updateDialog','cameraFrameDialog'])if($(id).open)$(id).close();$('panel').hidden=true;$('login').hidden=false;$('logout').hidden=true}
function showPanel(){try{const target=sessionStorage.getItem('tuya-update-target');if(target&&activeUser?.owner){uiUpdateTarget=target;uiUpdateStarted=Date.now();uiStartUpdatePoll();uiCheckStaged(true)}}catch{}applyAccess();obsRestorePrefs();obsPrefsInit();$('importBtn').disabled=!secretAllowed;for(const b of $('qrForm').querySelectorAll('input,button'))b.disabled=!secretAllowed;$('headerStatus').hidden=false;$('menuToggle').hidden=false;$('panel').hidden=false;refreshSystem();refreshGithubNotice().catch(()=>{});$('login').hidden=true;$('logout').hidden=false}
async function run(fn){try{msg('');await fn()}catch(e){msg(e.message)}}
function cell(row,text){const td=row.insertCell();td.textContent=text??'—';return td}
function button(td,label,fn){const b=document.createElement('button');b.textContent=label;b.onclick=()=>run(async()=>{b.disabled=true;try{await fn()}finally{b.disabled=false}});td.append(b)}
