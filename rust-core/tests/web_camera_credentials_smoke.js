'use strict';
const fs=require('node:fs'),assert=require('node:assert/strict'),vm=require('node:vm');
const html=fs.readFileSync(process.argv[2]||'app/index.html','utf8');
const a=html.indexOf('function cameraCredentialChoiceNeeded()'),b=html.indexOf('function cameraVerifyLine(',a+1);
assert(a>=0&&b>a,'Missing credential confirmation');
const nodes={camUsername:{value:''},camPassword:{value:''},camChangeSecret:{checked:false},cameraSave:{disabled:false},camVerifyMjpeg:{},camVerifyStatus:{},cameraEditStatus:{},cameraEditForm:{},cameraEditDialog:{open:true}};
const ctx=vm.createContext({$:id=>nodes[id],isAdmin:()=>true,activeUser:{},cameraVerifyRequest:null});
function handler(marker){const i=html.indexOf(marker),j=html.indexOf('\n};',i);assert(i>=0&&j>i);return html.slice(i,j+3);}
vm.runInContext(html.slice(a,b)+handler("$('camVerifyMjpeg').onclick=async")+handler("$('cameraEditForm').onsubmit=async"),ctx);
async function main(){
 assert.equal(ctx.cameraCredentialChoiceNeeded(),false);
 for(const id of ['camUsername','camPassword']){
  nodes[id].value='draft';
  assert.equal(ctx.cameraCredentialChoiceNeeded(),true);
  await nodes.camVerifyMjpeg.onclick();await nodes.cameraEditForm.onsubmit({preventDefault(){}});
  for(const status of [nodes.camVerifyStatus,nodes.cameraEditStatus]){assert.match(status.textContent,/не выбраны для видео/);assert.doesNotMatch(status.textContent,/draft/);}
  assert.equal(nodes[id].value,'draft');
  nodes.camChangeSecret.checked=true;assert.equal(ctx.cameraCredentialChoiceNeeded(),false);
  nodes.camChangeSecret.checked=false;nodes[id].value='';
 }
 console.log('CAMERA CREDENTIALS PASS: explicit choice for preview and save; draft kept and hidden');
}
main().catch(e=>{console.error(e);process.exitCode=1});
