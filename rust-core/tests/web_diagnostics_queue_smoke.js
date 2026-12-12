'use strict';
// Runs only Web handlers with mocked HTTP. No work queue or camera on the network.
const fs=require('node:fs'),assert=require('node:assert/strict'),vm=require('node:vm');
const html=fs.readFileSync(process.argv[2]||'app/index.html','utf8');
for(const m of html.matchAll(/<script>([\s\S]*?)<\/script>/g))new vm.Script(m[1]);
function slice(start,end){const a=html.indexOf(start),b=html.indexOf(end,a+1);assert(a>=0&&b>a,'Missing '+start);return html.slice(a,b)}
const nodes=Object.fromEntries(['previewMessage','previewQueueStatus','previewQueueList'].map(k=>[k,{
 textContent:'',children:[],replaceChildren(){this.children=[]},append(v){this.children.push(v)}}]));
let calls=[],serial=0,resolveGet=[];
const ctx=vm.createContext({$:id=>nodes[id],isAdmin:()=>ctx.activeUser.role==='admin',activeUser:{role:'admin'},previewBusy:false,previewCatalog:{queue_supported:true},
 crypto:{randomUUID:()=> 'uuid-'+(++serial)},el:(_tag,text)=>text,api:async (_path,body)=>body?((calls.push(body),calls.length===1)?Promise.reject(Error('Нет связи')):{id:42,state:'done',reused:true}):{pending:0,items:[]}});
vm.runInContext(slice('let queueListEpoch=','$(\'previewQueueRead\').onclick')+slice('function formatDetectionStatus(','async function frigateCheck('),ctx);
async function main(){
 const body={scenario_id:7,button:1,event:'click'};
 await ctx.queuePreview(body);assert.match(nodes.previewMessage.textContent,/повторном нажатии/);
 await ctx.queuePreview(body);assert.equal(calls[0].request_id,calls[1].request_id);
 assert.match(nodes.previewMessage.textContent,/#42 · Выполнено/);
 await ctx.queuePreview(body);assert.notEqual(calls[2].request_id,calls[1].request_id);
 ctx.activeUser={role:'viewer'};await ctx.queuePreview(body);assert.equal(calls.length,3);
 ctx.activeUser={role:'admin'};
 ctx.api=()=>new Promise(resolve=>resolveGet.push(resolve));
 const old=ctx.queueRead(),recent=ctx.queueRead();
 resolveGet[1]({pending:1,items:[{id:3,state:'pending',scenario_id:7}]});await recent;
 resolveGet[0]({pending:0,items:[{id:2,state:'done',scenario_id:5}]});await old;
 assert.match(nodes.previewQueueStatus.textContent,/Ожидают: 1/);assert.match(nodes.previewQueueList.children[0],/#3/);
 const fromPriorUser=ctx.queueRead();ctx.activeUser={role:'admin'};
 resolveGet[2]({pending:99,items:[]});await fromPriorUser;
 assert.match(nodes.previewQueueStatus.textContent,/Ожидают: 1/);
 assert.match(ctx.queueItemLabel({id:4,state:'rejected',result:{reason:'scenario_changed'}}),/был изменён/);
 const detection=ctx.formatDetectionStatus;
 assert.equal(detection(undefined),'Данные о детекции недоступны');
 assert.equal(detection({enabled:false,fps:0}),'Детекция выключена');
 assert.match(detection({enabled:true,fps:0,process_fps:5,skipped_fps:null}),/детекция 0, обработка 5, пропуски —/);
 assert.match(detection({enabled:null,fps:1,process_fps:'3',skipped_fps:-1}),/неизвестно.*детекция 1, обработка —, пропуски —/);
 const go2rtc=ctx.formatGo2rtcStatus;
 assert.match(go2rtc(undefined),/недоступны/);
 assert.match(go2rtc({main:{state:'negotiated',codecs:['H264','SECRET']},sub:{state:'configured'}}),/согласованы дорожки · H264.*настроен/);
 assert.doesNotMatch(go2rtc({main:{state:'negotiated',codecs:['SECRET']}}),/SECRET/);
 const ptz=ctx.formatOnvifPtz;
 assert.match(ptz(undefined),/недоступны/);
 assert.match(ptz({configuration_present:false}),/не заявлен/);
 assert.match(ptz({configuration_present:true,continuous_pan_tilt:true,continuous_zoom:null}),/панорама\/наклон заявлено, зум нет данных.*Управление не выполнялось/);
 console.log('NIGHT WEB PASS: simulation retry key, out-of-order and prior session, role, empty metrics and read-only PTZ');
}
main().catch(e=>{console.error(e);process.exitCode=1;});
