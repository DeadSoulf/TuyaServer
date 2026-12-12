'use strict';
// Real inline Web handler, synthetic DOM and HTTP. No camera connections.
const fs=require('node:fs'),assert=require('node:assert/strict'),vm=require('node:vm');
const html=fs.readFileSync(process.argv[2]||'app/index.html','utf8');
const a=html.indexOf('function clearCameraPreview()'),b=html.indexOf("$('cameraEditClose').onclick",a);
assert(a>=0&&b>a,'Missing stream verification handler');
const mk=(value='')=>({value,valueAsNumber:Number(value),events:{},addEventListener(k,fn){this.events[k]=fn}});
const nodes={camTransport:mk('rtsp_tcp'),camVerifyMjpeg:mk(),camVerifyStatus:mk(),cameraEditDialog:{open:true},cameraSave:{disabled:false},
 camAddress:mk('192.0.2.7'),camPort:mk('554'),camMain:mk('/fixture'),camSub:mk('/sub'),camUsername:mk('fixture-user'),camPassword:mk('fixture-password'),camChangeSecret:{...mk(),checked:true}};
for(const k of ['camPreviewMain','camPreviewSub','camPreviewMainWrap','camPreviewSubWrap','camPreviewFrames'])nodes[k]={hidden:true,removeAttribute(k){delete this[k]}};
const sent=[];let result;
const ctx=vm.createContext({$:id=>nodes[id],activeUser:{role:'admin'},isAdmin:()=>ctx.activeUser.role==='admin',cameraVerifyRequest:null,cameraEditing:null,AbortController,
 fetch:(url,options)=>{sent.push({url,options});return typeof result==='function'?result(options.signal):result}});
vm.runInContext(html.slice(a,b),ctx);
const status=nodes.camVerifyStatus,button=nodes.camVerifyMjpeg;
const verified={state:'verified',reachable:true,verified_stream:true,frames:2,width:640,height:480,codec:'H264',sample_fps:5};
const good=transport=>({ok:true,json:async()=>({transport,read_only:true,saved:false,main:verified,sub:{state:'auth_error',reachable:true,verified_stream:false}})});
async function main(){
 ctx.resetCameraVerify();assert.equal(button.hidden,false);
 nodes.camMain.value='stored:';await button.onclick();assert.match(status.textContent,/редактируемой камеры/);assert.equal(sent.length,0);
 nodes.camMain.value='/fixture';result=good('rtsp_tcp');await button.onclick();
 assert.equal(sent[0].url,'/api/cameras/verify-streams');assert.equal(sent[0].options.headers['X-Tuya-Request'],'1');
 assert.deepEqual(JSON.parse(sent[0].options.body),{id:'',revision:0,address:'192.0.2.7',port:554,transport:'rtsp_tcp',main_path:'/fixture',sub_path:'/sub',preview:true,username:'fixture-user',password:'fixture-password'});
 assert.match(status.textContent,/640×480.*H264.*5 FPS/);assert.match(status.textContent,/Дополнительный: связь есть · отказ в авторизации/);assert.doesNotMatch(status.textContent,/fixture/);
 for(const transport of ['rtsp_udp','rtmp','http_flv','http_mjpeg']){
  nodes.camTransport.value=transport;ctx.resetCameraVerify();result=good(transport);await button.onclick();assert.equal(JSON.parse(sent.at(-1).options.body).transport,transport);
 }
 ctx.cameraEditing={id:'cam_fixture',revision:7};nodes.camMain.value='stored:';nodes.camSub.value='';nodes.camChangeSecret.checked=false;result=good('http_mjpeg');
 const before=sent.length;await button.onclick();assert.equal(sent.length,before);
 nodes.camUsername.value='';nodes.camPassword.value='';await button.onclick();assert.equal(sent.length,before+1);
 const body=JSON.parse(sent.at(-1).options.body);assert.equal(body.id,'cam_fixture');assert.equal(body.revision,7);assert.equal(body.main_path,'stored:');assert.ok(!('password' in body));
 result={status:429};await button.onclick();assert.match(status.textContent,/занята/);
 result={status:403};await button.onclick();assert.match(status.textContent,/Нет доступа/);
 result={status:409};await button.onclick();assert.match(status.textContent,/Камера изменилась/);
 result={ok:true,json:async()=>({verified_stream:true,frames:1})};await button.onclick();assert.match(status.textContent,/не подтвердил/);
 result=signal=>new Promise(r=>signal.addEventListener('abort',()=>r(good('http_mjpeg')),{once:true}));
 const pending=button.onclick();assert.equal(button.disabled,true);
 nodes.camSub.value='/changed';nodes.camSub.events.input();await pending;
 assert.equal(sent.at(-1).options.signal.aborted,true);assert.equal(button.disabled,false);assert.doesNotMatch(status.textContent,/✓/);
 const bmp=Buffer.alloc(54+320*180*3);bmp.write('BM');bmp.writeUInt32LE(bmp.length,2);bmp.writeUInt32LE(54,10);bmp.writeUInt32LE(40,14);bmp.writeInt32LE(320,18);bmp.writeInt32LE(-180,22);bmp.writeUInt16LE(1,26);bmp.writeUInt16LE(24,28);
 result={ok:true,json:async()=>({transport:'http_mjpeg',read_only:true,saved:false,main:{...verified,preview_bmp:bmp.toString('base64')},sub:{state:'not_configured'}})};
 await button.onclick();assert.equal(nodes.camPreviewMainWrap.hidden,false);assert.match(nodes.camPreviewMain.src,/^data:image\/bmp;base64,Qk/);assert.equal(nodes.camPreviewSubWrap.hidden,true);
 nodes.camMain.events.input();assert.equal(nodes.camPreviewFrames.hidden,true);assert.equal(nodes.camPreviewMain.src,undefined);
 ctx.showCameraPreview('Main',{...verified,preview_bmp:'https://example.invalid'});assert.equal(nodes.camPreviewFrames.hidden,true);
 ctx.activeUser={role:'viewer'};const count=sent.length;await button.onclick();assert.equal(sent.length,count);
 const from=html.indexOf('function cameraVendorPaths('),to=html.indexOf("$('camVendorUse').onclick",from);
 vm.runInContext(html.slice(from,to),ctx);
 assert.equal(ctx.cameraVendorPaths('hikvision',12).main,'/Streaming/Channels/1201');
 assert.equal(ctx.cameraVendorPaths('dahua',7).sub,'/cam/realmonitor?channel=7&subtype=1');
 assert.equal(ctx.cameraVendorPaths('reolink',2).main,'/Preview_02_main');
 assert.equal(ctx.cameraVendorPaths('hikvision',65),null);assert.equal(ctx.cameraVendorPaths('invalid',1),null);
 console.log('WEB VERIFY PASS: five transports, independent streams, stored credentials, safe statuses, cancellation and roles');
}
main().catch(e=>{console.error(e);process.exitCode=1;});
