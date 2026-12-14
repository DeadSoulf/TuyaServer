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

const readingCode=s.slice(s.indexOf('function siteMapReading('),s.indexOf('function siteFitBounds('));
vm.runInContext(readingCode,context);
const reading=context.siteMapReading;
const p={kind:'climate',metrics:[{label:'Температура',unit:'°C',value:23.5},{label:'Влажность',unit:'%',value:48}]};
const zig={type:'zigbee',raw:{profile:p}};
assert.equal(reading(zig,{profile:{...p,fresh:true}}),'23,5 °C · 48 %');
assert.equal(reading(zig,{profile:{...p,fresh:false}}),'— °C · — %');
assert.equal(reading(zig,undefined),'— °C · — %');
assert.equal(reading(zig,{profile:{kind:'climate',fresh:true,metrics:[{label:'Температура',unit:'°C',value:0}]}}),'0 °C');
assert.equal(reading(zig,{profile:{kind:'climate',fresh:true,metrics:[{label:'Температура',unit:'°C',value:null}]}}),'— °C');
assert.equal(reading({type:'wifi',raw:{profile:{kind:'smart_meter',metrics:[{label:'Температура корпуса',unit:'°C',value:42}]}}},null),'');
assert.equal(reading({type:'esphome',raw:{online:true,entities:[{kind:'sensor',class:'temperature',unit:'°C',value:-5.2}]}},null),'-5,2 °C');
assert.equal(reading({type:'yandex',raw:{values:[{instance:'temperature',unit:'unit.temperature.celsius',value:21}]}},null),'21 °C (кэш)');
assert.equal(reading({type:'esphome',raw:{online:false,entities:[{kind:'sensor',class:'temperature',unit:'°C',value:10}]}},null),'— °C');
assert.match(s,/api\('cards\/live'\)/);
assert.match(s,/performance\.now\(\)-mapReadAt<=45000/);
console.log('MAP READINGS PASS: fresh, stale, missing, zero, negative, cloud cache and case temperature');
