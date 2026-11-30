'use strict';
const assert=require('node:assert/strict'),fs=require('node:fs'),vm=require('node:vm');
const s=fs.readFileSync(process.argv[2],'utf8');
const code=s.slice(s.indexOf('function siteFitBounds('),s.indexOf('const site=(()=>{'));
const context={};vm.createContext(context);vm.runInContext(code,context);
const fit=context.siteFitBounds;
assert.equal(fit([]).scale,1);
const a={kind:'building',name:'House',x:-4000,y:-4000,w:1000,h:1000};
const b={kind:'camera',name:'Camera',x:4000,y:4000,range:600};
const f=fit([a,b]);
for(const [x,y] of [[a.x,a.y],[a.x+a.w,a.y+a.h],[b.x-b.range,b.y-b.range],[b.x+b.range,b.y+b.range]]){
 assert(x*f.scale+f.ox>=0&&x*f.scale+f.ox<=800);
 assert(y*f.scale+f.oy>=0&&y*f.scale+f.oy<=600);
}
assert(f.scale<.5);
console.log('MAP FIT PASS: empty plan and distant buildings/camera field');
