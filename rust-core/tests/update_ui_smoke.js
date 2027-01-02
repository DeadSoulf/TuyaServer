const assert=require('node:assert/strict'), fs=require('node:fs'), vm=require('node:vm');
const html=fs.readFileSync(process.argv[2],'utf8');
const a=html.indexOf('let uiUpdateBusy=false,uiStaged=null;'), b=html.indexOf('async function uiUpdates()',a);
assert(a>=0 && b>a);
const nodes=new Map(); const $=id=>{if(!nodes.has(id)){nodes.set(id,{hidden:true,disabled:false,textContent:'',value:undefined,open:false,showModal(){this.open=true},close(){this.open=false},removeAttribute(k){delete this[k]}})}return nodes.get(id)};
let response, calls=[], fail=false, nextTimer=0, activeTimer=new Set(), logins=0;
const ctx=vm.createContext({$,activeUser:{owner:true},fetch:async(path,opts)=>{calls.push([path,opts]); if(fail)throw Error('network down'); return {status:response.code||200,ok:!response.code||response.code===200,json:async()=>response.body}},AbortSignal,setInterval:(fn,ms)=>{assert.equal(ms,2000);activeTimer.add(++nextTimer);return nextTimer},clearInterval:id=>activeTimer.delete(id),showLogin:()=>logins++,api:async(path,body)=>{calls.push([path,body]);return {accepted:true}},confirm:()=>true,updateOffer:m=>{ctx.uiOfferCandidate=m},uiOfferCandidate:null,uiReloadAfterUpdate:false,sessionStorage:{setItem(){},removeItem(){}},console,Date});
vm.runInContext(html.slice(a,b),ctx);
const call=code=>vm.runInContext(code,ctx);
const hash='0123456789abcdef0123456789abcdef01234567';
const candidate={version:'0.99.8',commit:hash,sha256:'a'.repeat(64)};
async function state(stage,pending=false,version='0.99.7',extra={}){
 response={body:{enabled:true,candidate,pending,installed_version:version,progress:{stage,...extra}}};
 await call('uiCheckStaged(true)');
}
(async()=>{
 await state('ready'); assert.equal($('uiInstallStaged').disabled,false);assert.equal($('uiUpdateProgress').hidden,true);
 for(const [s,n] of [['checking',1],['verified',2],['backup',3],['switching',4],['restarting',5],['healthcheck',5]]){
  await state(s,true);assert.equal($('uiUpdateBar').value,n,s);assert.equal($('uiInstallStaged').disabled,true,s);assert.equal(activeTimer.size,1);
 }
 await state('installed',false,'0.99.7',{version:'0.99.7',commit:hash});assert.equal($('uiUpdateBar').value,6);assert.match($('uiTechnicalInfo').textContent,/0\.99\.7 · 0123456789ab/);assert.equal(activeTimer.size,0);
 await state('installed',true,'0.99.7',{version:'0.99.7',commit:hash});assert.equal($('uiUpdateBar').value,0);
 await state('rollback',true);assert.equal($('uiUpdateBar').value,undefined);
 await state('failed_previous_restored',false);assert.match($('uiUpdateStep').textContent,/Предыдущая версия восстановлена/);assert.equal(activeTimer.size,0);
 await state('downloading',true); assert.equal($('uiUpdateBar').value,undefined);assert.match($('uiUpdateStep').textContent,/Скачивание/);
 await state('failed_download_retry',false);assert.equal($('uiInstallStaged').disabled,false);assert.match($('uiUpdateHint').textContent,/Рабочая версия сохранена/);
 await state('ready'); calls=[];response={body:{enabled:true,candidate,pending:true,installed_version:'0.99.7',progress:{stage:'checking'}}};
 $('uiInstallStaged').onclick();await $('updateDialogInstall').onclick();assert.equal(calls.filter(x=>x[0]==='updates/install-staged').length,1);
 await $('updateDialogInstall').onclick();assert.equal(calls.filter(x=>x[0]==='updates/install-staged').length,1);
 fail=true;await call('uiCheckStaged(true)');assert.match($('uiUpdateHint').textContent,/установка не повторяется/);assert.equal($('uiInstallStaged').disabled,true);
 fail=false;response={code:401};await call('uiCheckStaged(true)');assert.equal(activeTimer.size,1);assert.match($('uiUpdateHint').textContent,/Восстановление соединения/);
 await state('installed',false,'0.99.8',{version:'0.99.8',commit:hash});assert.equal($('uiUpdateBar').value,6);assert.equal(call('uiUpdateTarget'),null);
 assert.equal(calls.filter(x=>x[0]==='updates/install-staged').length,1);
 console.log('UI PASS: all progress stages, commit, pending, rollback, network loss, session expiry, no duplicate POST');
})().catch(e=>{console.error(e);process.exitCode=1});

 ;(()=>{
 const start=html.indexOf("let mobilePage='overview';"),end=html.indexOf('function msg(s)',start);
 assert(start>=0&&end>start);
 const make=(dataset={})=>({dataset,hidden:false,attrs:{},style:{setProperty(){}},classList:{items:new Set(),toggle(k,on){if(on)this.items.add(k);else this.items.delete(k)},contains(k){return this.items.has(k)}},setAttribute(k,v){this.attrs[k]=v},getAttribute(k){return this.attrs[k]},removeAttribute(k){delete this.attrs[k]}});
 const roots=['overview','sitemap','devices','cameras','climate','alerts','systemSettings'].map(p=>make({page:p}));
 const mobile=['overview','devices','cameras','energy','systemSettings'].map(p=>make({mobilePage:p}));
 const groups=Object.entries({sitemap:['sitemap'],devices:['devices','discovery','zigbee'],climate:['climate','energy'],alerts:['alerts','events'],systemSettings:['systemSettings','integrations','yandex','cloud','userAccounts','diagnostics','systemUpdates']}).map(([section,pages])=>{const g=make({section});g.buttons=pages.map(p=>({...make({tabPage:p}),closest:()=>g}));g.querySelectorAll=()=>g.buttons;return g});
 const nav=make(),toggle=make(),bar=make(),tabs=make(),panel=make(),sidebar=make(),label={textContent:''};
 nav.querySelectorAll=()=>roots;tabs.querySelectorAll=()=>groups;sidebar.querySelector=()=>label;
 bar.querySelectorAll=()=>mobile;bar.getBoundingClientRect=()=>({height:64});
 const nodes={nav,mobileNav:bar,menuToggle:toggle,sectionTabs:tabs,panel,sidebarToggle:sidebar};
 const visited=[];let admin=true;const shared=new Set(['overview','devices','energy','climate','systemSettings','cameras']);
 const allowedPage=id=>admin||shared.has(id);const store=new Map();
 const c=vm.createContext({$:id=>nodes[id],document:{querySelector:()=>({getBoundingClientRect:()=>({bottom:60})})},localStorage:{getItem:k=>store.get(k),setItem:(k,v)=>store.set(k,v)},allowedPage,run:fn=>fn(),page:id=>visited.push(id)});
 vm.runInContext(html.slice(start,end),c);
 const update=p=>vm.runInContext('updateMobileNav('+JSON.stringify(p)+')',c);
 const activeRoot=()=>roots.filter(b=>b.classList.contains('active')).map(b=>b.dataset.page);
 const activeTabs=()=>groups.filter(g=>!g.hidden).flatMap(g=>g.buttons.filter(b=>!b.hidden).map(b=>b.dataset.tabPage));
 const highlightedTab=()=>groups.flatMap(g=>g.buttons.filter(b=>b.classList.contains('active')).map(b=>b.dataset.tabPage));
 update('systemSettings'); assert.deepEqual(activeRoot(),['systemSettings']);assert.equal(mobile[4].classList.contains('active'),true);
 assert.deepEqual(activeTabs(),['systemSettings','integrations','yandex','cloud','userAccounts','diagnostics','systemUpdates']);
 assert.deepEqual(highlightedTab(),['systemSettings']);
 bar.onclick({target:{closest:()=>mobile[4]}});assert.deepEqual(visited,['systemSettings']);
 vm.runInContext("setMobileMenu(true)",c);assert.equal(nav.classList.contains('mobile-open'),true);assert.equal(toggle.attrs['aria-expanded'],'true');
 update('systemUpdates');assert.equal(nav.classList.contains('mobile-open'),false);assert.equal(toggle.attrs['aria-expanded'],'false');
 assert.deepEqual(activeRoot(),['systemSettings']);assert.deepEqual(highlightedTab(),['systemUpdates']);
 assert.equal(roots[6].getAttribute('aria-current'),'location');
 for(const [page,root,primary] of [['overview','overview','overview'],['sitemap','sitemap','overview'],['siteEditor','sitemap','overview'],['climate','climate','energy'],['energy','climate','energy'],['devices','devices','devices'],['discovery','devices','devices'],['zigbee','devices','devices'],['cameras','cameras','cameras'],['alerts','alerts','systemSettings'],['events','alerts','systemSettings'],['userAccounts','systemSettings','systemSettings'],['yandex','systemSettings','systemSettings'],['cloud','systemSettings','systemSettings'],['integrations','systemSettings','systemSettings'],['diagnostics','systemSettings','systemSettings']]){
  update(page);assert.deepEqual(activeRoot(),[root],page);assert.deepEqual(mobile.filter(b=>b.classList.contains('active')).map(b=>b.dataset.mobilePage),[primary],page);
  assert.equal(nav.classList.contains('mobile-open'),false);
 }
 update('siteEditor');assert.deepEqual(activeTabs(),['sitemap']);
 update('sitemap');assert.equal(tabs.hidden,true);
 update('devices');assert.deepEqual(activeTabs(),['devices','discovery','zigbee']);
 let discovery=groups.find(g=>g.dataset.section==='devices').buttons[1];
 tabs.onclick({target:{closest:()=>discovery}});assert.equal(visited.at(-1),'discovery');
 update('overview');tabs.onclick({target:{closest:()=>discovery}});assert.equal(visited.length,2);
 sidebar.onclick();assert.equal(panel.classList.contains('sidebar-collapsed'),true);assert.equal(sidebar.attrs['aria-expanded'],'false');assert.equal(label.textContent,'Развернуть меню');assert.equal(store.get('homeaiserver-sidebar-collapsed'),'1');
 sidebar.onclick();assert.equal(panel.classList.contains('sidebar-collapsed'),false);assert.equal(sidebar.attrs['aria-expanded'],'true');assert.equal(store.get('homeaiserver-sidebar-collapsed'),'0');
 update('cameras');bar.onclick({target:{closest:()=>mobile[2]}});assert.equal(visited.at(-1),'cameras');mobile[2].hidden=true;
 bar.onclick({target:{closest:()=>mobile[2]}});assert.equal(visited.length,3);
 // Family access: no new destinations, even via tab click.
 admin=false;for(const b of roots)b.hidden=!allowedPage(b.dataset.page);for(const g of groups)for(const b of g.buttons)b.hidden=!allowedPage(b.dataset.tabPage);
 update('devices');assert.equal(tabs.hidden,true);
 update('systemSettings');assert.equal(tabs.hidden,true);const users=groups.find(g=>g.dataset.section==='systemSettings').buttons[4];
 tabs.onclick({target:{closest:()=>users}});assert.equal(visited.length,3);
 update('climate');assert.deepEqual(activeTabs(),['climate','energy']);assert.deepEqual(highlightedTab(),['climate']);
 assert.match(html,/#panel\{--sidebar:210px\}/);assert.match(html,/#panel\.sidebar-collapsed\{--sidebar:64px\}/);
 assert(!html.slice(start,end).includes('scrollIntoView'));
 console.log('Navigation PASS: 7 roots, contextual tabs, mobile, saved collapse, plan return, viewer access and hidden routes');
})();
