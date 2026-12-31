const fs=require('fs'),vm=require('vm'),assert=require('assert/strict');
const html=fs.readFileSync(process.argv[2]||'app/index.html','utf8');
const start=html.indexOf('let edgeRequest=0;'),end=html.indexOf('async function refreshSettingsPage()',start);
assert(start>0&&end>start);
class E {
 constructor(tag,text=''){this.tag=tag;this.textContent=text;this.children=[];this.hidden=false;this.disabled=false;this.value=''}
 append(...a){this.children.push(...a)}
 replaceChildren(...a){this.children=a;this.textContent=''}
 add(a){this.append(a)}
}
const elems=new Map(),$=id=>{if(!elems.has(id))elems.set(id,new E('div'));return elems.get(id)};
let requests=0,nav=[],loggedOut=0,tick,body,status=200,delayed,fail=false;
const events=$('edgeMonitorEvents');
const ctx={$,el:(tag,text)=>new E(tag,text),activeUser:{role:'admin'},document:{hidden:false,addEventListener(){}},AbortController,Option:class {},
 setTimeout,clearTimeout,setInterval:(fn,ms)=>{assert.equal(ms,30000);tick=fn},formatStamp:t=>'time:'+t,
 run:fn=>fn(),page:async(...args)=>nav.push(args),showLogin:()=>loggedOut++,
 fetch:async(path,options)=>{requests++;assert.equal(path,'/api/edge/nodes');assert.equal(options.cache,'no-store');assert(options.signal instanceof AbortSignal);if(fail)throw Error('fixture');if(delayed)return delayed;return {status,ok:status===200,json:async()=>body}},
 isAdmin:()=>ctx.activeUser?.role==='admin'};
vm.createContext(ctx);vm.runInContext(html.slice(start,end),ctx);
const snap=(state,seen=100,time=200,extra={})=>({state:'ok',checked_at:time,skipped:0,truncated:false,
 nodes:[{site:'site1',node:'node1',seen,status:state,version:'0.1.5',memory_bytes:1048576,load_1m:.5}],...extra});
const refresh=async(value)=>{body=value;await ctx.refreshEdgeNodes()};
const actions=()=>$('edgeRows').children[0].children.at(-1).children;
const texts=()=>events.children.map(x=>x.textContent);
(async()=>{
 await refresh(snap('recent'));assert.equal(texts().length,0);assert.equal(actions().length,2);assert(!actions()[1].disabled);
 await actions()[0].onclick();await actions()[1].onclick();
 assert.deepEqual(nav,[['discovery','saved','node1'],['discovery','start','node1']]);
 // Incomplete snapshots never create loss/recovery, and cannot trigger work.
 await refresh(snap('stale',100,281,{skipped:1}));assert.equal(texts().length,0);assert(actions().every(x=>x.disabled));
 await actions()[1].onclick();assert.equal(nav.length,2);
 assert.match($('edgeNote').textContent,/Неполный реестр/);
 await refresh(snap('stale',100,282));assert.match(texts()[0],/Потеря свежих отчётов/);assert(actions()[1].disabled);assert(!actions()[0].disabled);
 await refresh(snap('stale',100,300));assert.equal(texts().length,1);
 fail=true;await ctx.refreshEdgeNodes();fail=false;assert.equal(texts().length,1);assert.match($('edgeNote').textContent,/Последний подтверждённый снимок/);assert(actions().every(x=>x.disabled));
 await refresh(snap('recent',301,302));assert.match(texts()[0],/Свежие отчёты восстановились/);assert.equal(texts().length,2);
 await refresh(snap('clock',301,200));assert.equal(texts().length,2);
 await refresh(snap('recent',302,303));assert.equal(texts().length,2);
 await refresh(snap('revoked',302,304));assert.equal(texts().length,2);assert.equal($('edgeRows').children[0].children.at(-1).tag,'p');
 // Physical omission and reappearance do not imply loss or recovery.
 await refresh(snap('recent',302,305,{nodes:[]}));await refresh(snap('stale',100,306));assert.equal(texts().length,2);
 // Guard session identity and concurrent requests; clear private stale UI immediately.
 const previous=requests;let done;delayed=new Promise(resolve=>done=resolve);
 const late=ctx.refreshEdgeNodes();await ctx.refreshEdgeNodes();assert.equal(requests,previous+1);
 ctx.activeUser={role:'viewer'};ctx.edgeResetMonitor();assert.equal($('edgeRows').children.length,0);assert.equal(texts().length,0);assert($('edgePanel').hidden);
 done({status:200,ok:true,json:async()=>snap('recent',400,401)});await late;delayed=null;
 assert.equal($('edgeRows').children.length,0);
 tick();assert.equal(requests,previous+1);
 ctx.activeUser={role:'admin'};await refresh(snap('stale',100,500));assert.equal(texts().length,0);
 status=403;await ctx.refreshEdgeNodes();assert($('edgePanel').hidden);assert.equal($('edgeRows').children.length,0);
 status=401;await ctx.refreshEdgeNodes();assert.equal(loggedOut,1);
 status=200;ctx.activeUser={role:'admin'};ctx.edgeResetMonitor();
 const history=[{node:'node1',site:'site1',checked_at:282,loss:true}];
 await refresh(snap('recent',400,500,{history_state:'ok',history_checked_at:490,history}));
 assert.equal(texts().length,1);assert.match(texts()[0],/Потеря свежих отчётов/);
 // Refresh, re-login and partial registry must retain server history, never infer client transitions.
 ctx.edgeResetMonitor();await refresh(snap('recent',400,510,{history_state:'ok',history_checked_at:490,history}));
 assert.equal(texts().length,1);
 await refresh(snap('stale',400,600,{skipped:1,history_state:'stale',history_checked_at:490,history}));
 assert.equal(texts().length,1);assert.match($('edgeHistoryNote').textContent,/свежего полного снимка нет/);
 await refresh(snap('stale',400,605,{history_state:'ok',history_checked_at:600,history:[...history,{node:'node1',site:'site1',checked_at:600,loss:false}]}));
 assert.equal(texts().length,2);
 ctx.edgeResetMonitor();assert.equal(texts().length,0);
 console.log('PASS server Edge history: restart/re-login, partial snapshot, exact persisted history');
 ctx.document.hidden=true;const hiddenRequests=requests;tick();assert.equal(requests,hiddenRequests);
 console.log('PASS Edge monitor: loss and recovery, partial/error isolation, no false events, scoped node actions, poll visibility, session invalidation');
})().catch(e=>{console.error(e);process.exitCode=1});
