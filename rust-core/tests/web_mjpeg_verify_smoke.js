'use strict';
// Real inline Web handler, synthetic DOM and HTTP. No camera connections.
const fs=require('node:fs'),assert=require('node:assert/strict'),vm=require('node:vm');
const html=fs.readFileSync(process.argv[2]||'app/index.html','utf8');
const a=html.indexOf('function resetCameraVerify()'),b=html.indexOf("$('cameraEditClose').onclick",a);
assert(a>=0&&b>a,'Missing MJPEG verification handler');
const mk=(value='')=>({value,valueAsNumber:Number(value),events:{},addEventListener(k,fn){this.events[k]=fn}});
const nodes={camTransport:mk('rtsp_tcp'),camVerifyMjpeg:mk(),camVerifyStatus:mk(),cameraEditDialog:{open:true},cameraSave:{disabled:false},
 camAddress:mk('192.0.2.7'),camPort:mk('8080'),camMain:mk('/fixture.mjpeg'),camUsername:mk('fixture-user'),camPassword:mk('fixture-password')};
const sent=[];let result;
const ctx=vm.createContext({$:id=>nodes[id],activeUser:{role:'admin'},isAdmin:()=>ctx.activeUser.role==='admin',cameraVerifyRequest:null,AbortController,
 fetch:(url,options)=>{sent.push({url,options});return typeof result==='function'?result(options.signal):result}});
vm.runInContext(html.slice(a,b),ctx);
const status=nodes.camVerifyStatus,button=nodes.camVerifyMjpeg;
const good={ok:true,json:async()=>({verified_stream:true,transport:'http_mjpeg',frames:2,width:640,height:480})};
async function main(){
 ctx.resetCameraVerify();assert.equal(button.hidden,true);await button.onclick();assert.equal(sent.length,0);
 nodes.camTransport.value='http_mjpeg';ctx.resetCameraVerify();assert.equal(button.hidden,false);
 nodes.camMain.value='stored:';await button.onclick();assert.match(status.textContent,/скрытый путь/);assert.equal(sent.length,0);
 nodes.camMain.value='/fixture.mjpeg';result=good;await button.onclick();
 const call=sent[0];assert.equal(call.url,'/api/cameras/verify');assert.equal(call.options.method,'POST');
 assert.equal(call.options.headers['X-Tuya-Request'],'1');
 assert.deepEqual(JSON.parse(call.options.body),{address:'192.0.2.7',port:8080,path:'/fixture.mjpeg',transport:'http_mjpeg',username:'fixture-user',password:'fixture-password'});
 assert.match(status.textContent,/640×480.*не сохранена/);assert.doesNotMatch(status.textContent,/fixture/);
 result={status:429};await button.onclick();assert.match(status.textContent,/занята/);
 result={status:403};await button.onclick();assert.match(status.textContent,/Нет доступа/);
 result={ok:true,json:async()=>({verified_stream:true,frames:1})};await button.onclick();assert.match(status.textContent,/не подтвердил/);
 result=signal=>new Promise(r=>signal.addEventListener('abort',()=>r(good),{once:true}));
 const pending=button.onclick();assert.equal(button.disabled,true);
 nodes.camMain.value='/changed';nodes.camMain.events.input();await pending;
 assert.equal(sent.at(-1).options.signal.aborted,true);assert.equal(button.disabled,false);
 assert.doesNotMatch(status.textContent,/Получено/);
 ctx.activeUser={role:'viewer'};const count=sent.length;await button.onclick();assert.equal(sent.length,count);
 console.log('WEB MJPEG PASS: transport guard, password-safe status, outcomes, form edit cancellation and roles');
}
main().catch(e=>{console.error(e);process.exitCode=1;});
