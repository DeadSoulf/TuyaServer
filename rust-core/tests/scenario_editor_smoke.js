'use strict';
// Execute the actual editor's pure validation and ordering functions, plus
// save handler against a synthetic catalog. No network or hardware.
const assert=require('node:assert/strict'),fs=require('node:fs'),vm=require('node:vm');
const html=fs.readFileSync(process.argv[2]||'app/index.html','utf8');
for(const m of html.matchAll(/<script>([\s\S]*?)<\/script>/g))new vm.Script(m[1]);
const segment=(a,b)=>{let start=html.indexOf(a),end=html.indexOf(b,start);assert(start>=0&&end>start);return html.slice(start,end)};
const catalog={sources:[{id:'hub/button',buttons:2}],targets:[{id:'a'},{id:'b'}],events:{click:'click'},actions:{on:'on',off:'off',toggle:'toggle'}};
const trigger={source:'hub/button',button:2,event:'click'},actions=[{target:'a',action:'on'},{target:'b',action:'off'}];
const nodes={previewSave:{},previewName:{value:' Test '},previewSource:{value:trigger.source},previewButton:{value:'2'},previewEvent:{value:'click'},previewMessage:{textContent:''}};
const calls=[],ctx=vm.createContext({$:k=>nodes[k],previewBusy:false,isAdmin:()=>true,previewEdit:null,previewActions:actions,previewCatalog:catalog,previewCall:(...a)=>calls.push(a)});
vm.runInContext(segment('function previewValidateDraft(','function renderPreviewActions(')+segment("$('previewSave').onclick=",'let labelEditing='),ctx);
const validate=ctx.previewValidateDraft;
assert.equal(validate('test',trigger,actions,catalog),'');
for(const bad of ['', 'a'.repeat(101),'a\nname'])assert.notEqual(validate(bad,trigger,actions,catalog),'');
for(const bad of [{...trigger,button:3},{...trigger,button:1.5},{...trigger,source:'unknown'},{...trigger,event:'constructor'}])assert.notEqual(validate('test',bad,actions,catalog),'');
for(const bad of [[],[actions[0],actions[0]],[{target:'unknown',action:'on'}],[{target:'a',action:'toString'}]])assert.notEqual(validate('test',trigger,bad,catalog),'');
assert.equal(ctx.previewMoveAction(actions,0,-1),false);
assert.equal(ctx.previewMoveAction(actions,0,1),true);
assert.deepEqual(actions.map(x=>x.target),['b','a']);
nodes.previewSave.onclick();assert.equal(calls.length,1);assert.equal(calls[0][0],'save');assert.equal(calls[0][1].name,'Test');assert.equal(calls[0][1].actions[0].target,'b');
actions[0].target='missing';assert.equal(calls[0][1].actions[0].target,'b');
nodes.previewSave.onclick();assert.equal(calls.length,1);assert.notEqual(nodes.previewMessage.textContent,'');
ctx.isAdmin=()=>false;nodes.previewSave.onclick();assert.equal(calls.length,1);
ctx.previewEdit=42;ctx.copyDraftButton={};nodes.previewCancel={};nodes.previewName.focus=nodes.previewName.select=()=>{};
ctx.previewCopyDraft();assert.equal(ctx.previewEdit,42);
ctx.isAdmin=()=>true;ctx.previewBusy=true;ctx.previewCopyDraft();assert.equal(ctx.previewEdit,42);
ctx.previewBusy=false;nodes.previewName.value='а'.repeat(100);actions[0].target='b';
ctx.previewCopyDraft();assert.equal(ctx.previewEdit,null);assert.equal(calls.length,1);
assert.equal(nodes.previewName.value.length,100);assert.match(nodes.previewName.value,/^Копия/);
nodes.previewSave.onclick();assert.equal(calls.length,2);assert.equal(calls[1][1].scenario_id,null);
assert.equal(calls[1][1].actions[0].target,'b');
vm.runInContext(segment('function accessMatches(','const accessFilter='),ctx);
const draft=new Map([['camera:1','view'],['relay','control']]),prior={'camera:1':'view','other':'view'};
for(const [k,expected] of Object.entries({all:['camera:1','relay','other'],camera:['camera:1'],assigned:['camera:1','relay'],hidden:['other'],control:['relay'],changed:['relay','other']})){
 assert.deepEqual(['camera:1','relay','other'].filter(x=>ctx.accessMatches(k,x,draft,prior)),expected);
}
console.log('ACCESS AND DRAFT PASS: filtered permissions, removals, safe draft copy without source ID');
console.log('SCENARIO EDITOR PASS: bounded catalog validation, duplicate target, ordered actions, immutable save payload, admin guard');
