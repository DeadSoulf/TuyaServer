'use strict';
// Synthetic regression for TS-13. No backend, private recordings or physical devices.
function runArchiveSeekChecks(html, equal) {
 const slice=(a,b)=>{const start=html.indexOf(a),end=html.indexOf(b,start+1);if(start<0||end<0)throw Error('Missing archive source: '+a);return html.slice(start,end)};
 const ended=html.split('\n').find(line=>line.startsWith("$('archiveVideo').onended="));
 if(!ended)throw Error('Missing ended handler');
 const source=slice('function clearArchiveAhead()','async function fetchCompatible(')
  +slice('function cancelArchiveVideo()','function stopArchive()')
  +slice('function archiveAt(','async function openArchiveSegment(')+ended;
 const calls=[],video={ended:false,pause(){calls.push('pause')},removeAttribute(name){calls.push('remove:'+name)},load(){calls.push('load')}};
 const nodes={archiveVideo:video,archiveCursor:{value:0},archiveTime:{textContent:''},archiveStatus:{textContent:''}};
 const ctx={archiveWindow:{after:100,before:300},archiveView:{after:100,before:200},
  archiveSegments:[{start:110,end:130},{start:150,end:175},{start:300,end:310}],
  archiveIndex:0,archivePlayEpoch:1,archiveSeek:4,archiveWantPlay:true,
  archiveAhead:{abort:{abort(){calls.push('abort-ahead')}}},archiveFetch:{abort(){calls.push('abort-fetch')}},
  archiveObject:'blob:test',URL:{revokeObjectURL(v){calls.push('revoke:'+v)}},
  $:id=>nodes[id],clock:t=>'T'+t,drawArchive(){calls.push('draw')},
  setArchiveView(t){ctx.archiveView={after:t,before:300};calls.push('view:'+t)},
  openArchiveSegment(...args){calls.push(args)}};
 // Execute only the reviewed archive functions extracted from the actual HTML.
 const api=new Function('ctx','with(ctx){'+source+';return {archiveAt};}')(ctx);
 const same=(actual,expected)=>equal(JSON.stringify(actual),JSON.stringify(expected));
 api.archiveAt(120);same(calls.splice(0),[[0,10,true]]);
 api.archiveAt(140,false);same(calls.splice(0),[[1,0,false]]);
 api.archiveAt(80);same(calls.splice(0),[[0,0,true]]);
 api.archiveAt(NaN);same(calls.splice(0),[]);
 api.archiveAt(350);same(calls.splice(0),['abort-ahead','abort-fetch','pause','remove:src','load','revoke:blob:test','view:299','draw']);
 equal(ctx.archiveIndex,-1);equal(ctx.archivePlayEpoch,2);equal(ctx.archiveFetch,null);
 equal(ctx.archiveAhead,null);equal(ctx.archiveObject,null);equal(ctx.archiveSeek,null);equal(ctx.archiveWantPlay,false);
 equal(nodes.archiveCursor.value,299);equal(nodes.archiveTime.textContent,'T299');
 equal(nodes.archiveStatus.textContent,'После выбранного времени записей нет');
 video.ended=true;video.onended();same(calls.splice(0),[]);
 ctx.archiveIndex=0;video.ended=false;video.onended();same(calls.splice(0),[]);
 video.ended=true;video.onended();same(calls.splice(0),[[1,0]]);
 ctx.archiveIndex=1;video.onended();same(calls.splice(0),[]);equal(nodes.archiveStatus.textContent,'Конец доступной записи');
 ctx.archiveIndex=0;
 ctx.archiveSegments=[{start:110,end:130.5},{start:111,end:125},{start:120,end:130.5},{start:128,end:145}];
 video.onended();same(calls.splice(0),[[3,2.5]]);
 ctx.archiveSegments[3].start=130.5;
 video.onended();same(calls.splice(0),[[3,0]]);
 ctx.archiveWindow.before=130;
 video.onended();same(calls.splice(0),[]);
}
if(typeof require==='function'){
 const fs=require('node:fs'),assert=require('node:assert/strict');
 runArchiveSeekChecks(fs.readFileSync(process.argv[2]||'app/index.html','utf8'),assert.equal);
 console.log('ARCHIVE SEEK PASS: inside/gap/day bounds, cancellation, stale ended, day boundary');
}
