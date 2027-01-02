#!/usr/bin/env node
'use strict';
// Offline diagnostic for explicitly selected Tuya discovery broadcasts.
// No network sockets, no credential handling, no registry writes.
const fs = require('node:fs');
const crypto = require('node:crypto');
const assert = require('node:assert/strict');
const key = Buffer.from('6c1ec8e2bb9bb59ab50b0daf649b410a','hex');
const ports = new Set([6666,6667,7000]);
const ident = /^[A-Za-z0-9_-]{1,128}$/;
const macRe = /^(?:[0-9A-F]{2}:){5}[0-9A-F]{2}$/;
function ip(b) {return [...b].join('.');}
function mac(b) {return [...b].map(x=>x.toString(16).padStart(2,'0')).join(':').toUpperCase();}
function privateIp(a) {
  if(typeof a!=='string'||!/^\d{1,3}(?:\.\d{1,3}){3}$/.test(a))return false;
  const v=a.split('.').map(Number);
  return v.every(x=>x>=0&&x<=255)&&ip(v)===a&&(v[0]===10||v[0]===172&&v[1]>=16&&v[1]<=31||v[0]===192&&v[1]===168);
}
function checkSelection(s) {
  assert(s && Array.isArray(s.devices) && s.devices.length>=1 && s.devices.length<=16);
  assert(privateIp(s.broadcast));
  const targets = new Map(), ips = new Set();
  for (const d of s.devices) {
    assert(d && macRe.test(d.mac) && !(parseInt(d.mac.slice(0,2),16)&1) && d.mac!=='00:00:00:00:00:00' && privateIp(d.ip) && d.ip!==s.broadcast);
    assert(!targets.has(d.mac)&&!ips.has(d.ip));
    targets.set(d.mac,d.ip);ips.add(d.ip);
  }
  return {targets,broadcast:s.broadcast};
}
function crc32(data) {let c=0xffffffff;for(const x of data){c^=x;for(let i=0;i<8;i++)c=(c>>>1)^((c&1)?0xedb88320:0);}return (c^0xffffffff)>>>0;}
function ecb(b) {assert(b.length>0&&b.length<=1440&&b.length%16===0);const d=crypto.createDecipheriv('aes-128-ecb',key,null);return Buffer.concat([d.update(b),d.final()]);}
function decode(b,source) {
  assert(b.length>=4&&b.length<=1500);
  let p;
  switch (b.readUInt32BE(0)) {
    case 0x6699:{
      assert(b.length>=50&&b.readUInt16BE(4)===0&&b.readUInt32BE(b.length-4)===0x9966);
      const n=b.readUInt32BE(14);assert(n>=28&&n<=1440&&b.length===22+n&&[0,19,35].includes(b.readUInt32BE(10)));
      const d=crypto.createDecipheriv('aes-128-gcm',key,b.subarray(18,30));
      d.setAAD(b.subarray(4,18));d.setAuthTag(b.subarray(b.length-20,b.length-4));
      p=Buffer.concat([d.update(b.subarray(30,b.length-20)),d.final()]);
      if(p.length>=4&&p.readUInt32BE(0)===0)p=p.subarray(4);
      break;
    }
    case 0x55aa:{
      assert(b.length>=28&&b.readUInt32BE(12)===b.length-16&&b.readUInt32BE(b.length-4)===0xaa55&&[0,19,35].includes(b.readUInt32BE(8)));
      const end=b.length-8;assert(crc32(b.subarray(0,end))===b.readUInt32BE(end));
      p=b.subarray(20,end);if(p[0]!==123)p=ecb(p);break;
    }
    default:p=ecb(b);
  }
  while(p.length&&p[p.length-1]===0)p=p.subarray(0,p.length-1);
  const v=JSON.parse(p.toString('utf8')), id=v.gwId??v.id;
  assert(typeof id==='string'&&ident.test(id)&&typeof v.productKey==='string'&&ident.test(v.productKey)&&['3.4','3.5'].includes(v.version)&&v.ip===source);
  return {device_id:id,product:v.productKey,version:v.version,verified:false};
}
function packet(frame,selected) {
  if(frame.length<42||!frame.subarray(0,6).equals(Buffer.alloc(6,255)))return null;
  const m=mac(frame.subarray(6,12)),expect=selected.targets.get(m);
  if(!expect)return null;
  let proto=frame.readUInt16BE(12),off=14;
  for(let tags=0;[0x8100,0x88a8].includes(proto)&&tags<2;tags++){
    if(frame.length<off+4)return null;
    proto=frame.readUInt16BE(off+2);off+=4;
  }
  if(proto!==0x0800||frame.length<off+20||(frame[off]>>4)!==4)return null;
  const ihl=(frame[off]&15)*4, len=frame.readUInt16BE(off+2);
  if(ihl<20||len<ihl+8||frame.length<off+len||frame[off+9]!==17||(frame.readUInt16BE(off+6)&0x3fff))return null;
  const source=ip(frame.subarray(off+12,off+16)),dst=ip(frame.subarray(off+16,off+20));
  if(source!==expect||!['255.255.255.255',selected.broadcast].includes(dst))return null;
  const udp=off+ihl,n=frame.readUInt16BE(udp+4);
  if(n<12||n!==len-ihl||!ports.has(frame.readUInt16BE(udp+2)))return null;
  try{return {mac:m,address:source,...decode(frame.subarray(udp+8,udp+n),source)};}catch{return null;}
}
function readCapture(b,selection) {
  const selected=checkSelection(selection);
  assert(b.length<=2*1024*1024&&b.length>=28,'capture size');
  let endian,ifaces=[],off=0,pkt=0;
  const found=new Map(),conflicts=new Set();
  while(off<b.length){
    assert(b.length-off>=12,'truncated block');
    if(b.readUInt32BE(off)===0x0a0d0d0a){
      assert(b.length-off>=28);
      const bom=b.readUInt32BE(off+8);assert(bom===0x1a2b3c4d||bom===0x4d3c2b1a,'byte order');endian=bom===0x4d3c2b1a?'LE':'BE';ifaces=[];
    }
    assert(endian,'not pcapng');
    const u32=(i)=>b['readUInt32'+endian](i),u16=(i)=>b['readUInt16'+endian](i);
    const type=u32(off),n=u32(off+4);assert(n>=12&&n%4===0&&off+n<=b.length&&u32(off+n-4)===n,'invalid block');
    if(type===1){assert(n>=20);ifaces.push(u16(off+8));assert(ifaces.length<=128);}
    if(type===6){
      assert(n>=32);const i=u32(off+8),cap=u32(off+20),orig=u32(off+24);
      assert(i<ifaces.length&&cap<=orig&&cap<=n-32&&((cap+3)&~3)<=n-32,'invalid packet block');
      if(ifaces[i]===1&&cap===orig&&cap<=2048){
        pkt++;const d=packet(b.subarray(off+28,off+28+cap),selected);
        if(d&&!conflicts.has(d.mac)){
          const old=found.get(d.mac);
          if(old&&JSON.stringify(old)!==JSON.stringify(d)){found.delete(d.mac);conflicts.add(d.mac);}
          else found.set(d.mac,d);
        }
      }
    }
    off+=n;
  }
  const counts=new Map();for(const d of found.values())counts.set(d.device_id,(counts.get(d.device_id)||0)+1);
  const candidates=[...found.values()].filter(d=>counts.get(d.device_id)===1);
  return {ethernet_packets:pkt,selected: selected.targets.size,conflicts:conflicts.size+found.size-candidates.length,candidates};
}
function regularRead(path,max) {
  const s=fs.lstatSync(path);assert(s.isFile()&&!s.isSymbolicLink()&&s.size<=max);return fs.readFileSync(path);
}
function selfTest() {
  const m='10:22:33:44:55:66',source='192.168.88.20',selection={broadcast:'192.168.88.255',devices:[{mac:m,ip:source}]};
  const data=Buffer.from(JSON.stringify({gwId:'fixture',ip:source,version:'3.5',productKey:'fixture_product'}));
  const head=Buffer.alloc(18);head.writeUInt32BE(0x6699);head.writeUInt32BE(19,10);head.writeUInt32BE(data.length+28,14);
  const iv=Buffer.alloc(12,4),cipher=crypto.createCipheriv('aes-128-gcm',key,iv);cipher.setAAD(head.subarray(4));
  const suffix=Buffer.from('00009966','hex'),message=Buffer.concat([head,iv,cipher.update(data),cipher.final(),cipher.getAuthTag(),suffix]);
  const h=Buffer.alloc(20);h.writeUInt32BE(0x55aa);h.writeUInt32BE(19,8);h.writeUInt32BE(data.length+12,12);
  const crc=Buffer.alloc(8);crc.writeUInt32BE(crc32(Buffer.concat([h,data])));crc.writeUInt32BE(0xaa55,4);const legacy=Buffer.concat([h,data,crc]);
  function eth(payload, destination=6667, macHex=m.replaceAll(':','')){const e=Buffer.alloc(42);e.fill(255,0,6);Buffer.from(macHex,'hex').copy(e,6);e.writeUInt16BE(0x0800,12);e[14]=0x45;e.writeUInt16BE(28+payload.length,16);e[23]=17;Buffer.from([192,168,88,20]).copy(e,26);Buffer.from([255,255,255,255]).copy(e,30);e.writeUInt16BE(12345,34);e.writeUInt16BE(destination,36);e.writeUInt16BE(8+payload.length,38);return Buffer.concat([e,payload]);}
  function block(t,p){const n=12+((p.length+3)&~3),z=Buffer.alloc(n);z.writeUInt32LE(t);z.writeUInt32LE(n,4);p.copy(z,8);z.writeUInt32LE(n,n-4);return z;}
  const section=Buffer.alloc(16);section.writeUInt32LE(0x1a2b3c4d);section.writeUInt16LE(1,4);section.fill(255,8);
  const ifd=Buffer.alloc(8);ifd.writeUInt16LE(1);ifd.writeUInt32LE(65535,4);
  function ep(f){const p=Buffer.alloc(20);p.writeUInt32LE(f.length,12);p.writeUInt32LE(f.length,16);return block(6,Buffer.concat([p,f]));}
  function capture(...frames){return Buffer.concat([block(0x0a0d0d0a,section),block(1,ifd),...frames.map(ep)]);}
  assert.equal(readCapture(capture(eth(message),eth(legacy)),selection).candidates.length,1);
  assert.equal(readCapture(capture(eth(message,443),eth(message,6667,'122233445566')),selection).candidates.length,0);
  const wrong=Buffer.from(message);wrong[35]^=1;assert.equal(readCapture(capture(eth(wrong)),selection).candidates.length,0);
  const bad=Buffer.from(legacy);bad[24]^=1;assert.equal(readCapture(capture(eth(bad)),selection).candidates.length,0);
  assert.throws(()=>readCapture(capture(eth(message)).subarray(0,-1),selection));
  assert.throws(()=>checkSelection({broadcast:selection.broadcast,devices:[...selection.devices,...selection.devices]}));
  console.log('PASS: both Tuya broadcast framings, integrity, source MAC/port restriction, malformed capture and duplicate selection');
}
if(require.main===module){
  try {
    if(process.argv[2]==='--self-test'&&process.argv.length===3)selfTest();
    else {
      assert(process.argv.length===5,'Usage: node edge-passive-discovery.js CAPTURE.pcapng SELECTION.json OUTPUT.json');
      const data=readCapture(regularRead(process.argv[2],2*1024*1024),JSON.parse(regularRead(process.argv[3],16384)));
      fs.writeFileSync(process.argv[4],JSON.stringify(data,null,2)+'\n',{flag:'wx',mode:0o600});
      console.log('Selected:',data.selected,'candidates:',data.candidates.length,'conflicts:',data.conflicts,'(unverified; no keys or registry changes)');
    }
  } catch(e){console.error('Diagnostic rejected:',e.message);process.exitCode=1;}
}
module.exports={readCapture,checkSelection,decode};
