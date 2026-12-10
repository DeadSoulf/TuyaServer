const assert=require('node:assert/strict'),fs=require('node:fs'),vm=require('node:vm');
const s=fs.readFileSync(process.argv[2],'utf8');
const a=s.indexOf('async function api(path,body)'),b=s.indexOf('function mobileConnection(ok)',a);
assert(a>=0&&b>a);
let result,attempts=0,logins=0,connected=[];
const c=vm.createContext({fetch:async()=>{attempts++;if(result instanceof Error)throw result;return result},
  mobileConnection:v=>connected.push(v),showLogin:()=>logins++});
vm.runInContext(s.slice(a,b),c);
(async()=>{
 result=new Error('offline');await assert.rejects(c.api('devices/switch',{}));assert.equal(connected.at(-1),false);assert.equal(attempts,1);
 result={status:200,ok:true,json:async()=>{throw Error('invalid')}};await assert.rejects(c.api('devices'));assert.equal(connected.at(-1),false);
 result={status:401,ok:false,json:async()=>{throw Error('invalid')}};await assert.rejects(c.api('devices'));assert.equal(logins,1);assert.equal(connected.at(-1),false);
 result={status:403,ok:false,json:async()=>({detail:'denied'})};await assert.rejects(c.api('devices'),/denied/);assert.equal(connected.at(-1),true);
 result={status:200,ok:true,json:async()=>({ok:true})};assert.equal((await c.api('health')).ok,true);assert.equal(connected.at(-1),true);
 assert.equal(attempts,5);console.log('WEB CONNECTION PASS');
})().catch(e=>{console.error(e);process.exitCode=1});
