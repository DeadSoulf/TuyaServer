'use strict';
// Run the real UI handler with a fake clock and a transport that never opens sockets.
const assert=require('node:assert/strict'),fs=require('node:fs'),vm=require('node:vm');
const source=fs.readFileSync(process.argv[2],'utf8').match(/^function openCameraPtz\([\s\S]*?^\}/m)[0];
function fixture(supported=true) {
 const calls=[],buttons=[];
 let delay,pulse,dialog,resolveStart;
 function el(tag,label){
  const node={style:{},label,append(first){this.firstChild??=first},
   addEventListener(name,fn){this[name]=fn},removeEventListener(name){delete this[name]},
   setPointerCapture(){},remove(){},showModal(){this.open=true}};
  if(tag==='dialog')dialog=node;
  if(tag==='button')buttons.push(node);
  return node;
 }
 const document=el(),window=el();document.body=el();
 const c=vm.createContext({el,document,window,activeUser:1,isAdmin:()=>true,
  crypto:{randomUUID:()=> 'synthetic'},
  setTimeout(fn){delay=fn;return 1},clearTimeout(){delay=null},
  setInterval(fn){pulse=fn;return 2},clearInterval(){pulse=null},
  api(path,body){
   assert.equal(path,'cameras/ptz');assert.equal(body.direction,'left');
   calls.push(body.phase||'step');
   if(body.phase==='start')return new Promise(resolve=>{resolveStart=resolve});
   if(body.phase==='stop')resolveStart();
   return Promise.resolve({});
  }});
 vm.runInContext(source,c);
 c.openCameraPtz({id:'demo',revision:2,ptz_protocol:'hcnetsdk',ptz_hold:supported},1);
 const b=buttons[0],ev={button:0,pointerId:3,isPrimary:true,preventDefault(){}};
 b.onpointerdown(ev);
 return {b,ev,calls,start:()=>delay?.(),pulse:()=>pulse?.(),window,document,dialog};
}
for(const cancel of ['onpointercancel','onlostpointercapture']){
 const t=fixture();t.b[cancel](t.ev);t.start();t.b.onpointerup(t.ev);assert.deepEqual(t.calls,[]);
}
for(const support of [true,false]){
 const t=fixture(support);if(!support)t.start();t.b.onpointerup(t.ev);t.start();assert.deepEqual(t.calls,['step']);
}
for(const release of [t=>t.b.onpointerup(t.ev),t=>t.b.onpointercancel(t.ev),t=>t.window.blur(),
 t=>t.dialog.close(),t=>{t.document.hidden=true;t.document.visibilitychange()}]){
 const t=fixture();t.start();t.b.onpointerup({pointerId:8});t.pulse();release(t);
 t.b.onlostpointercapture(t.ev);t.pulse();assert.deepEqual(t.calls,['start','keep','stop']);
}
console.log('WEB PTZ PASS: tap, legacy, release, cancellation, capture, blur, hidden, close');
