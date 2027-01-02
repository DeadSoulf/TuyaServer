const fs=require('node:fs'),vm=require('node:vm'),assert=require('node:assert/strict'),path=require('node:path');
const root=process.argv[2]||'.',html=fs.readFileSync(path.join(root,'app/index.html'),'utf8');
const start=html.indexOf('const devicePictures=Object.freeze('),end=html.indexOf('function deviceTitleButton',start);
assert(start>=0&&end>start);
const ctx=vm.createContext({el:(tag,text,cls)=>({tag,text,cls,children:[],append(...a){this.children.push(...a)}})});
vm.runInContext(html.slice(start,end),ctx);
const assets=vm.runInContext('devicePictures',ctx);
const names=['breaker','camera','climate','door','garage','gateway','generic','meter','scene2','scene3','smoke','station','switch','threephase','wall_switch','water'];
assert.deepEqual(Object.keys(assets).sort(),names);
for(const key of names){
 const bytes=Buffer.from(assets[key],'base64'),file=path.join(root,'android/res/drawable-nodpi/device_'+key+'.webp');
 assert(bytes.equals(fs.readFileSync(file)),key);
 assert.equal(bytes.toString('ascii',0,4),'RIFF');
 assert.equal(bytes.readUInt32LE(4)+8,bytes.length);
 assert.equal(bytes.toString('ascii',8,12),'WEBP');
 assert.equal(bytes.toString('ascii',12,16),'VP8X');
 assert.equal(bytes.readUIntLE(24,3)+1,64);assert.equal(bytes.readUIntLE(27,3)+1,64);
 assert(bytes[20]&16,'alpha channel required');
 assert(!fs.existsSync(path.join(root,'android/res/drawable/device_'+key+'.xml')));
}
for(const [device,expected] of [
 [{raw:{profile:{kind:'metering_breaker'}}},'breaker'],
 [{raw:{model:'KWS-306WF'}},'threephase'],[{kind:'smart_meter'},'meter'],
 [{kind:'gate_candidate'},'garage'],[{kind:'camera'},'camera'],
 [{type:'gateway'},'gateway'],[{kind:'relay'},'switch'],[{kind:'scene2'},'scene2'],[{kind:'scene3'},'scene3'],[{kind:'climate',model:'YG500A_SDK'},'smoke'],[{kind:'climate',category:'sj'},'water'],[{kind:'relay',model:'1-Gang Touch Switch'},'wall_switch'],
 [{kind:'contact'},'door'],[{kind:'climate'},'climate'],
 [{type:'esphome',raw:{entities:[{class:'temperature'}]}},'climate'],
 [{kind:'relay',model:'Switch of scene-2Key'},'scene2'],[{kind:'relay',model:'Switch of scene 3key'},'scene3'],[{kind:'unknown',model:'Temperature and humidity sensor'},'climate'],[{kind:'unknown',model:'TO-Q-SYS-JWT'},'meter'],[{kind:'unknown',model:'TO-Q-SY1-JWT'},'breaker'],
 [{kind:'unknown'},'generic'],[{kind:'smart_speaker'},'station']
]){
 assert.equal(ctx.artworkType(device),expected);
 assert.equal(ctx.artworkImage(device).src,'data:image/webp;base64,'+assets[expected]);
}
assert(html.includes("g.append(node('image',{x:o.x-11"));
assert(html.includes("b.append(artworkImage(d),el('span',label))"));
console.log('DEVICE ARTWORK PASS: 16 matching transparent WebP assets, type selection, local URLs and map/card wiring');
