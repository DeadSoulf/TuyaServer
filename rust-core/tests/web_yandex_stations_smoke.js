'use strict';
const fs=require('node:fs'),vm=require('node:vm'),assert=require('node:assert/strict');
const html=fs.readFileSync(process.argv[2]||'app/index.html','utf8');
const src=html.slice(html.indexOf('function isYandexStation('),html.indexOf('function renderYandexSelection()'));
const nodes=new Map(),el=(tag,text)=>({tag,text,children:[],append(...items){this.children.push(...items)},replaceChildren(){this.children=[]}});
const $=id=>{if(!nodes.has(id))nodes.set(id,el('div',''));return nodes.get(id)};
const devices=[
 {id:'a',name:'Mini',type:'devices.types.smart_speaker.yandex.station.pickle',visible:true,state:'online',functions:[]},
 {id:'b',name:'Midi',type:'devices.types.smart_speaker.yandex.station.cucumber',visible:false,state:'unknown',functions:[]},
 {id:'c',name:'Light',type:'devices.types.smart_speaker.yandex.station.plum',visible:false,state:'unknown',functions:[]},
 {id:'d',name:'Lightbulb',type:'devices.types.light',visible:true,functions:[]}
];
let admin=true,success=true;const issues=[],focused=[];
const c=vm.createContext({$,el,yandexData:{devices},visibilityBusy:false,yandexLoading:false,activeUser:{owner:true},isAdmin:()=>admin,run:f=>f(),deviceDescriptor:d=>d,yandexDeviceType:d=>d.type,artworkHeading:(d,n)=>el('h3',n),button:(p,n,fn)=>{const b=el('button',n);b.onclick=fn;p.append(b)},openYandexDevice:()=>{},saveYandexVisibility:async(id,v)=>{issues.push([id,v]);if(success)devices.find(d=>d.id===id).visible=v;return success},page:async id=>{c.mobilePage=id;issues.push(['page',id])},mobilePage:'yandex',site:{focusDevice:s=>{focused.push(s);return true}},msg:()=>{}});
vm.runInContext(src,c);
(async()=>{
 vm.runInContext('renderYandexStations()',c);assert.equal($('yandexStations').children.length,3);assert.equal($('yandexStationCount').textContent,'3 · в общем списке 1');
 await vm.runInContext("stationToPlan('b')",c);assert.deepEqual(issues,[['b',true],['page','siteEditor']]);assert.deepEqual(focused,['yandex:b']);
 success=false;await vm.runInContext("stationToPlan('c')",c);assert.deepEqual(issues.at(-1),['c',true]);assert.equal(focused.length,1);
 success=true;await vm.runInContext('addAllYandexStations()',c);assert.deepEqual(issues.at(-1),['c',true]);assert(devices.filter(d=>d.id!=='d').every(d=>d.visible));
 await vm.runInContext("stationToPlan('d')",c);assert.deepEqual(focused,['yandex:b']);
 admin=false;const prior=issues.length;await vm.runInContext("stationToPlan('a')",c);await vm.runInContext('addAllYandexStations()',c);assert.equal(issues.length,prior);
 vm.runInContext('renderYandexStations()',c);assert($('yandexStationsAddAll').hidden);assert.equal($('yandexStations').children.length,3);
 console.log('YANDEX STATIONS PASS: all cloud stations, explicit selection, exact plan route, failure and ACL guard');
})().catch(e=>{console.error(e);process.exitCode=1});
