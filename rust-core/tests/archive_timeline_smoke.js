'use strict';
// Synthetic timeline regression (TS-12); no backend, cameras or recordings.
function runArchiveTimelineChecks(html,equal){
 const slice=(a,b)=>{const i=html.indexOf(a),j=html.indexOf(b,i+1);if(i<0||j<0)throw Error('Missing '+a);return html.slice(i,j)};
 const source=slice('function localDate(','function clock(')+slice('function setArchiveView(','async function prepareArchive(');
 const paint={clearRect(){},fillRect(){},beginPath(){},moveTo(){},lineTo(){},stroke(){}};
 const nodes={archiveDate:{value:'2026-03-29'},archiveZoom:{value:'1'},archiveCursor:{value:0,disabled:true},
  archiveTimeline:{width:800,height:24,getContext(){return paint}},
  archiveTime:{textContent:'old'},archiveBegin:{textContent:'old'},archiveEnd:{textContent:'old'},archiveZone:{textContent:'old'}};
 const context={houseTimezone:'Europe/Kyiv',archiveView:null,archiveWindow:null,archiveSegments:[],$:id=>nodes[id],clock:t=>'T'+t};
 const a=new Function('ctx','with(ctx){'+source+';return {dateBounds,setArchiveView,drawArchive};}')(context);
 let day=a.dateBounds();equal(day.before-day.after,23*3600);
 nodes.archiveDate.value='2026-10-25';day=a.dateBounds();equal(day.before-day.after,25*3600);
 context.archiveWindow=day;
 a.setArchiveView(day.after-3600);equal(nodes.archiveCursor.disabled,false);equal(nodes.archiveCursor.value,day.after);equal(nodes.archiveTime.textContent,'T'+day.after);
 a.setArchiveView(day.before+3600);equal(nodes.archiveCursor.value,day.before-1);equal(nodes.archiveTime.textContent,'T'+(day.before-1));equal(context.archiveView.before,day.before);
 nodes.archiveZoom.value='24';a.setArchiveView(day.before-1);equal(context.archiveView.before-context.archiveView.after,24*3600);
 context.archiveView=null;a.drawArchive();equal(nodes.archiveCursor.disabled,true);
 for(const id of ['archiveBegin','archiveEnd','archiveZone','archiveTime'])equal(nodes[id].textContent,'—');
 nodes.archiveDate.value='';equal(a.dateBounds(),null);
}
if(typeof require==='function'){
 const fs=require('node:fs'),assert=require('node:assert/strict');
 runArchiveTimelineChecks(fs.readFileSync(process.argv[2]||'app/index.html','utf8'),assert.equal);
 console.log('ARCHIVE TIMELINE PASS: DST, zoom, cursor label, cleared timeline');
}
