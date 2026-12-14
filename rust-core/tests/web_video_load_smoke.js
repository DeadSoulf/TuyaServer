'use strict';
const assert=require('node:assert/strict'),fs=require('node:fs'),vm=require('node:vm');
const s=fs.readFileSync(process.argv[2],'utf8');
const section=(a,b)=>{let x=s.indexOf(a),y=s.indexOf(b,x+1);assert(x>=0&&y>x);return s.slice(x,y)};
let now=0,timers=new Map(),next=0,observer,starts=0,stops=0;
const c=vm.createContext({window:{},setTimeout:(fn,ms)=>{timers.set(++next,{fn,at:now+ms});return next},clearTimeout:id=>timers.delete(id)});
vm.runInContext(section('function liveTileLifecycle(','function renderLive('),c);
function advance(ms){const end=now+ms;while(true){const n=[...timers.entries()].filter(([_,t])=>t.at<=end).sort((a,b)=>a[1].at-b[1].at)[0];if(!n)break;now=n[1].at;timers.delete(n[0]);n[1].fn()}now=end}
class Observer{constructor(cb){this.cb=cb;observer=this}observe(tile){this.tile=tile}disconnect(){this.closed=true}emit(on){this.cb([{target:this.tile,isIntersecting:on}])}}
const tile={};
const life=c.liveTileLifecycle(tile,()=>starts++,()=>stops++,3,Observer);
observer.emit(true);advance(359);assert.equal(starts,0);advance(1);assert.equal(starts,1);
observer.emit(false);advance(2999);assert.equal(stops,0);
observer.emit(true);advance(3001);assert.equal(stops,0);
observer.emit(false);advance(3000);assert.equal(stops,1);
observer.emit(true);advance(360);assert.equal(starts,2);
life.restart();assert.equal(starts,3);assert.equal(stops,2);
life.dispose();assert.equal(stops,3);assert(observer.closed);
observer.emit(true);advance(10000);assert.equal(starts,3);
const pending=c.liveTileLifecycle(tile,()=>starts++,()=>stops++,3,Observer);observer.emit(true);pending.dispose();advance(1000);assert.equal(starts,3);
const fallback=c.liveTileLifecycle(tile,()=>starts++,()=>stops++,0,null);advance(0);assert.equal(starts,4);fallback.dispose();assert.equal(stops,4);
// Source wiring: scope status polling to visible pages; preserve explicitly
// chosen camera if a refreshed inventory no longer includes it.
assert(s.includes("if(liveOnly&&d.state!=='available')throw Error"));
assert(s.includes("else if(selected){picker.append(new Option('Камера недоступна',selected))"));
assert(s.includes("systemDiagnosticsAt>=60000"));
assert(s.includes("if(!isAdmin()||!cameraVisible()||archiveStorageBusy)return;"));
assert(s.includes("if(overviewVisible()||obsEnergyVisible())obsLivePowerRender()"));
console.log('VIDEO LOAD PASS: stagger, viewport stop/grace, resume, stream switch, dispose and safe fallback');
