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
 const mobile=['overview','devices','cameras','energy','systemSettings'].map(p=>make({mobilePage:p}));
 const nav=make(),toggle=make(),bar=make();
 bar.querySelectorAll=()=>mobile;bar.getBoundingClientRect=()=>({height:64});
 const nodes={nav,mobileNav:bar,menuToggle:toggle};
 const visited=[];
 const c=vm.createContext({$:id=>nodes[id],document:{querySelector:()=>({getBoundingClientRect:()=>({bottom:60})})},run:fn=>fn(),page:id=>visited.push(id)});
 vm.runInContext(html.slice(start,end),c);
 vm.runInContext("updateMobileNav('systemSettings')",c);
 assert.equal(mobile[4].classList.contains('active'),true);
 assert.equal(nav.classList.contains('mobile-open'),false);
 bar.onclick({target:{closest:()=>mobile[4]}});
 assert.deepEqual(visited,['systemSettings']);
 vm.runInContext("setMobileMenu(true)",c);
 assert.equal(nav.classList.contains('mobile-open'),true);
 assert.equal(toggle.attrs['aria-expanded'],'true');
 vm.runInContext("setMobileMenu(false)",c);
 assert.equal(toggle.attrs['aria-expanded'],'false');
 vm.runInContext("updateMobileNav('systemUpdates')",c);
 assert.equal(mobile[4].classList.contains('active'),true);
 assert.match(html,/#nav \.nav-group,#nav \.nav-group-toggle,#nav \.nav-children,#nav \.nav-footer\{flex-shrink:0\}/);
 const navHtml=html.slice(html.indexOf('<nav id="nav"'),html.indexOf('</nav>',html.indexOf('<nav id="nav"')));
 assert.match(navHtml,/data-page="systemUpdates"/);
 assert.match(navHtml,/data-page="userAccounts"/);
 assert(!navHtml.includes('data-nav-group='));
 assert(!/class="nav-children"[^>]*\bhidden\b/.test(navHtml));
 for(const [page,primary] of [['overview','overview'],['sitemap','overview'],['climate','overview'],['devices','devices'],['cameras','cameras'],['energy','energy'],['alerts','systemSettings'],['userAccounts','systemSettings'],['siteEditor','systemSettings']]){
  vm.runInContext('updateMobileNav('+JSON.stringify(page)+')',c);
  assert.deepEqual(mobile.filter(b=>b.classList.contains('active')).map(b=>b.dataset.mobilePage),[primary],page);
  assert.equal(nav.classList.contains('mobile-open'),false);
 }
 bar.onclick({target:{closest:()=>mobile[2]}});
 assert.deepEqual(visited,['systemSettings','cameras']);
 mobile[2].hidden=true;
 bar.onclick({target:{closest:()=>mobile[2]}});
 assert.deepEqual(visited,['systemSettings','cameras']);
 assert(!html.slice(start,end).includes('scrollIntoView'));
 console.log('Navigation PASS: direct settings and camera routes, visible flat groups, mobile menu and active state');
})();
