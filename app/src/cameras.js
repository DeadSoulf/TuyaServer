function formatDetectionStatus(d){
 if(d?.enabled===false)return 'Детекция выключена';
 const rate=v=>typeof v==='number'&&Number.isFinite(v)&&v>=0&&v<=1000?v.toLocaleString('ru-RU',{maximumFractionDigits:2}):'—';
 if(d?.enabled!==true&&d?.enabled!==false&&[d?.fps,d?.process_fps,d?.skipped_fps].every(v=>rate(v)==='—'))return 'Данные о детекции недоступны';
 const state=d?.enabled===true?'Детекция включена':d?.enabled===false?'Детекция выключена':'Состояние детекции неизвестно';
 return state+' · кадр/с: детекция '+rate(d?.fps)+', обработка '+rate(d?.process_fps)+', пропуски '+rate(d?.skipped_fps);
}
function formatOnvifPtz(d){
 if(d?.configuration_present!==true)return d?.configuration_present===false?' PTZ не заявлен основным профилем.':' Данные PTZ недоступны.';
 const describe=v=>v===true?'заявлено':v===false?'не заявлено':'нет данных';
 return ' PTZ (только сведения): панорама/наклон '+describe(d.continuous_pan_tilt)+', зум '+describe(d.continuous_zoom)+'. Управление не выполнялось.';
}
function formatGo2rtcStatus(d){
 if(!d)return 'go2rtc: данные недоступны';
 const labels={negotiated:'согласованы дорожки',configured:'настроен, дорожки не согласованы',no_producer:'нет источника',not_configured:'не настроен',unknown:'неизвестно'};
 const fmt=x=>{const codes=Array.isArray(x?.codecs)?x.codecs.filter(c=>['H264','H265','MJPEG','VP8','VP9','AV1','AAC','OPUS','PCMA','PCMU'].includes(c)):[];return (labels[x?.state]||'нет данных')+(codes.length?' · '+codes.join(', '):'')};
 return 'go2rtc · основной: '+fmt(d.main)+'; дополнительный: '+fmt(d.sub)+' (не проверка кадров)';
}
function cameraDetails(title){
 const details=el('details',undefined,'camera-card-details');details.append(el('summary',title));return details;
}
function cameraDiagnosticCard(c,name,who){
 const tile=el('div',undefined,'tile camera-compact-card');
 const status=c.state==='receiving'?'Видео поступает':c.state==='no_frames'?'Нет видео':'Нет данных';
 tile.append(el('b',name||'Камера'),el('small',status));
 const b=el('button','Посмотреть кадр');b.type='button';b.onclick=()=>{if(who===activeUser&&isAdmin())openCameraFrame(c.id)};tile.append(b);
 const details=cameraDetails('Диагностика');
 details.append(el('small','ID: '+c.id),el('p',c.fps==null?'FPS: нет данных':c.fps+' FPS'),el('p',formatDetectionStatus(c.detection),'subtle'),el('p',formatGo2rtcStatus(c.go2rtc),'subtle'));
 tile.append(details);return tile;
}
async function frigateCheck(){
 if(!isAdmin())return;const who=activeUser,b=$('frigateRefresh'),box=$('frigateCameras'),status=$('frigateStatus');if(b.disabled)return;b.disabled=true;box.replaceChildren();status.textContent='Проверка…';
 try{const [d,registry]=await Promise.all([api('frigate/status'),cameraList()]);if(who!==activeUser||!isAdmin())return;const names=new Map((registry||[]).map(c=>[c.id,c.name]));const states={available:'Frigate отвечает',not_configured:'Не подключён. Владелец должен настроить локальный порт на сервере.',config_invalid:'Ошибка настройки порта',offline:'Frigate не отвечает',stats_unavailable:'Версия получена, статистика недоступна',busy:'Проверка уже выполняется',preview_disabled:'В тестовом режиме подключение отключено'};
 status.textContent=(states[d.state]||'Неизвестное состояние')+(d.version?' · '+d.version:'')+(d.go2rtc?' · go2rtc: '+(d.go2rtc.state==='available'?'API доступен':'диагностика недоступна'):'');
 for(const c of d.cameras||[])box.append(cameraDiagnosticCard(c,names.get(c.id),who));
 if(d.state==='available'&&!d.cameras?.length)status.textContent+=' · Нет камер';
 }catch(e){if(who===activeUser)status.textContent=e.message}finally{b.disabled=false}
}
$('frigateRefresh').onclick=()=>run(frigateCheck);
async function openMapCamera(id){
 if(!isAdmin()||!/^cam_[0-9a-f]{32}$/.test(id))return;
 const who=activeUser;stopArchive();videoTab='live';for(const k of ['live','archive','settings']){$('videoTab'+k).setAttribute('aria-pressed',String(k==='live'));$('videoPane'+k).hidden=k!=='live'}
 $('videoLayout').value='1';requestedMapCamera=id;await page('cameras');if(who!==activeUser||!cameraVisible())return;
 if(!videoRows.some(c=>c.id===id)){stopLive();$('videoLiveStatus').textContent='Камера ещё не активирована во Frigate';return}

}
const liveChoices=new Map();let requestedMapCamera=null,videoTab='live',videoRows=[],videoPlayers=[],videoLoadEpoch=0,archiveSegments=[],archiveIndex=-1,archiveEpoch=0,archiveWindow=null,archiveView=null,archiveSeek=null,archiveWantPlay=false,archivePlayEpoch=0,archiveFetch=null,archiveObject=null,archiveAhead=null;
const validVideoId=id=>typeof id==='string'&&/^[a-zA-Z0-9_-]{1,128}$/.test(id);
const cameraVisible=()=>!!activeUser&&!$('cameras').hidden&&document.visibilityState!=='hidden';
function stopLive(){videoLoadEpoch++;for(const stop of videoPlayers)stop();videoPlayers=[];$('videoGrid').replaceChildren();}
function clearArchiveAhead(){if(archiveAhead)archiveAhead.abort.abort();archiveAhead=null;}
async function boundedVideoBlob(response,limit,signal){
 const length=response.headers.get('Content-Length');
 if(length!==null&&(!/^\d+$/.test(length)||Number(length)<=0||Number(length)>limit))throw Error('Недопустимый размер MP4');
 if(!response.body)throw Error('Пустой ответ');
 const reader=response.body.getReader();let size=0;const parts=[];
 try{while(true){if(signal?.aborted)throw new DOMException('Aborted','AbortError');const {done,value}=await reader.read();if(done)break;size+=value.byteLength;if(size>limit)throw Error('Фрагмент слишком большой');parts.push(value)}
 if(!size||length!==null&&size!==Number(length))throw Error('Неполный MP4');return new Blob(parts,{type:'video/mp4'});
 }finally{try{await reader.cancel()}catch{}reader.releaseLock()}
}
async function fetchCompatible(id,file,signal){
 let r;
 for(let tries=0;tries<8;tries++){
  if(signal.aborted)throw new DOMException('Aborted','AbortError');
  r=await fetch('/api/video/'+encodeURIComponent(id)+'/compatible/'+file,{credentials:'same-origin',cache:'no-store',signal});
  if(r.status!==429)break;
  await new Promise(resolve=>setTimeout(resolve,1000));
 }
 if(!r.ok)throw Error('HTTP '+r.status);
 if(!(r.headers.get('Content-Type')||'').startsWith('video/mp4'))throw Error('Не видеоданные');
 return boundedVideoBlob(r,16*1024*1024,signal);
}
function prefetchArchiveNext(){
 if(videoTab!=='archive'||!cameraVisible()||archiveIndex<0||archiveAhead||archiveIndex+1>=archiveSegments.length)return;
 const next=archiveContinuation();if(!next)return;
 const id=$('archiveCamera').value,file=archiveSegments[next.index].file,abort=new AbortController();
 const mode=$('archiveCodec').value,ahead={id,file,mode,abort,promise:null,blob:null};archiveAhead=ahead;
 const fetchNext=async()=>{if(mode==='compatible')return fetchCompatible(id,file,abort.signal);const r=await fetch('/api/video/'+encodeURIComponent(id)+'/segment/'+file,{credentials:'same-origin',cache:'no-store',signal:abort.signal});if(!r.ok||r.headers.get('Content-Type')!=='video/mp4')return null;return boundedVideoBlob(r,16*1024*1024,abort.signal)};
 ahead.promise=fetchNext().then(blob=>{ahead.blob=blob;return blob}).catch(()=>null);
}
function cancelArchiveVideo(){archivePlayEpoch++;if(archiveFetch)archiveFetch.abort();archiveFetch=null;const v=$('archiveVideo');v.pause();v.removeAttribute('src');v.load();if(archiveObject)URL.revokeObjectURL(archiveObject);archiveObject=null;archiveSeek=null;archiveWantPlay=false;}
let archiveClipRequest=null;
function cancelArchiveClip(){
 if(archiveClipRequest)archiveClipRequest.abort();
 archiveClipRequest=null;$('archiveClipExport').disabled=false;$('archiveClipStatus').textContent='';
}
function stopArchive(){archiveEpoch++;cancelArchiveClip();clearArchiveEvents();archiveIndex=-1;clearArchiveAhead();cancelArchiveVideo();archiveSegments=[];archiveWindow=null;archiveView=null;$('archiveStatus').textContent='';drawArchive();}
function videoMode(mode){if(!activeUser||(mode==='settings'&&!isAdmin()))return;videoTab=mode;for(const k of ['live','archive','settings']){$('videoTab'+k).setAttribute('aria-pressed',String(k===mode));$('videoPane'+k).hidden=k!==mode;}if(mode!=='live')stopLive();if(mode!=='archive')stopArchive();if(mode==='live')run(refreshLive);if(mode==='archive')run(prepareArchive);if(mode==='settings')run(frigateCheck);}
function fullVideo(node){if(document.fullscreenElement){document.exitFullscreen().catch(()=>{});return}if(node.requestFullscreen)node.requestFullscreen().catch(()=>{});else if(node.querySelector('video')?.webkitEnterFullscreen)node.querySelector('video').webkitEnterFullscreen();}
// Bounded exponential backoff; reset only when the browser can render a frame.
function liveRetryDelay(attempt){return Math.min(60000,2500*2**Math.max(0,Math.min(attempt,5)))+Math.floor(Math.random()*750)}
function livePlayer(tile,video,status,id,stream='main'){
 let stopped=false,socket=null,ms=null,objectUrl=null,buffer=null,queue=[],queued=0,timer=null,stallTimer=null,attempt=0,serial=0,lastMediaTime=0,lastProgress=0,videoPlayPending=false;
 function dispose(){serial++;videoPlayPending=false;clearTimeout(timer);clearInterval(stallTimer);timer=stallTimer=null;if(socket){socket.onclose=null;socket.onmessage=null;socket.onerror=null;socket.close();socket=null}video.pause();video.removeAttribute('src');video.load();if(objectUrl)URL.revokeObjectURL(objectUrl);objectUrl=null;ms=null;buffer=null;queue=[];queued=0;}
 function retry(message){if(stopped)return;dispose();status.textContent=message;if(cameraVisible()&&videoTab==='live'){const delay=liveRetryDelay(attempt);attempt=Math.min(attempt+1,10);timer=setTimeout(connect,delay);}}
 function connect(){if(stopped||!cameraVisible()||videoTab!=='live')return;dispose();const seq=serial;const M=window.MediaSource;
 if(!M||!M.isTypeSupported('video/mp4; codecs="avc1.640029"')){status.textContent='Браузер не поддерживает MSE/H.264';return}
 status.textContent='Подключение…';lastMediaTime=0;lastProgress=performance.now();stallTimer=setInterval(()=>{if(!alive())return;if(video.currentTime>lastMediaTime+.05){lastMediaTime=video.currentTime;lastProgress=performance.now();attempt=0}else if(performance.now()-lastProgress>20000)retry('Нет воспроизводимых кадров, переподключение…')},2000);ms=new M();objectUrl=URL.createObjectURL(ms);video.src=objectUrl;
 function alive(){return !stopped&&seq===serial}
 function pump(){if(!alive()||!buffer||buffer.updating)return;try{
  if(buffer.buffered.length){const first=buffer.buffered.start(0),end=buffer.buffered.end(buffer.buffered.length-1);if(end-first>20&&video.currentTime-first>10){buffer.remove(first,Math.min(video.currentTime-5,end-5));return}if(end-video.currentTime>5)video.currentTime=Math.max(first,end-1);}
  if(queue.length){const part=queue.shift();queued-=part.byteLength;buffer.appendBuffer(part);}
 }catch(_){retry('Ошибка декодирования, переподключение…')}}
 ms.addEventListener('sourceopen',()=>{if(!alive())return;
 const ws=new WebSocket('wss://'+location.host+'/api/video/'+encodeURIComponent(id)+'/live?stream='+stream+'&hevc='+String(M.isTypeSupported('video/mp4; codecs="hvc1.1.6.L153.B0"')));socket=ws;ws.binaryType='arraybuffer';
 timer=setTimeout(()=>{if(alive())retry('Нет данных потока, переподключение…')},12000);
 ws.onmessage=e=>{if(!alive())return;
  if(typeof e.data==='string'){try{const m=JSON.parse(e.data);if(m.type==='error'){retry('Поток недоступен, повтор…');return}if(m.type==='mse'&&!buffer){if(!M.isTypeSupported(m.value)){dispose();status.textContent='Кодек не поддерживается браузером — выберите другой поток';return}buffer=ms.addSourceBuffer(m.value);video.dispatchEvent(new CustomEvent('cameraaudio',{detail:/mp4a/i.test(m.value)}));buffer.addEventListener('updateend',pump);buffer.addEventListener('error',()=>{if(alive())retry('Ошибка видеопотока')});}}catch(_){retry('Некорректный поток')}return}
  if(!buffer||!(e.data instanceof ArrayBuffer))return;
  clearTimeout(timer);timer=setTimeout(()=>{if(alive())retry('Нет новых кадров, переподключение…')},12000);
  queued+=e.data.byteLength;if(queued>12*1024*1024||queue.length>80){retry('Буфер переполнен, переподключение…');return}queue.push(e.data);pump();
  const label=video.readyState>=2?'Онлайн':'Буферизация…';if(status.textContent!==label)status.textContent=label;if(video.paused&&!videoPlayPending){videoPlayPending=true;video.play().catch(()=>{if(alive()&&!video.muted){video.muted=true;video.dispatchEvent(new Event('autoplayblocked'));return video.play().catch(()=>{});}}).finally(()=>{if(alive())videoPlayPending=false})}
 };
 ws.onerror=()=>{if(alive())retry('Ошибка связи, переподключение…')};ws.onclose=()=>{if(alive())retry('Поток закрыт, переподключение…')};
 },{once:true});
 }
 connect();return ()=>{stopped=true;dispose()};
}
let archiveStorageBusy=false;
async function archiveStorage(){
 if(!isAdmin()||!cameraVisible()||archiveStorageBusy)return;archiveStorageBusy=true;const who=activeUser;try{const d=await api('video/storage');if(who!==activeUser||!cameraVisible())return;const gib=x=>(Number(x)/1073741824).toFixed(1);
 $('videoStorage').textContent=d.mounted?'HDD_02 · свободно '+gib(d.available_bytes)+' ГиБ из '+gib(d.total_bytes)+' · занято '+d.used_percent+'%'+(d.warning==='ok'?'':' · ВНИМАНИЕ: заканчивается место'):'HDD_02 не подключён — проверьте хранилище';
 }catch(e){if(who===activeUser&&cameraVisible())$('videoStorage').textContent='Хранилище: '+e.message}finally{archiveStorageBusy=false}
}
setInterval(()=>{if(cameraVisible())void archiveStorage()},60000);
async function videoInventory(liveOnly=false){
 void archiveStorage();
 const who=activeUser;const [d,r]=await Promise.all([api('frigate/status'),api('cameras')]);if(who!==activeUser||!activeUser)return [];
 if(liveOnly&&d.state!=='available')throw Error(d.state==='busy'?'Frigate занят, обновите список камер.':'Frigate не подтвердил список активных камер.');
 const names=new Map((r.cameras||[]).map(x=>[x.id,x]));const rows=new Map();
 for(const c of d.cameras||[])if(validVideoId(c.id)&&names.has(c.id))rows.set(c.id,{id:c.id,name:names.get(c.id)?.name||c.id,hasSub:!!names.get(c.id)?.has_substream,online:c.state==='receiving',active:names.get(c.id).enabled===true&&!names.get(c.id).archived});
 for(const c of r.cameras||[])if(validVideoId(c.id)&&!rows.has(c.id))rows.set(c.id,{id:c.id,name:c.name,hasSub:!!c.has_substream,online:false,active:false});
 return [...rows.values()];
}
async function refreshLive(){stopLive();if(!cameraVisible()||videoTab!=='live')return;const requested=requestedMapCamera;requestedMapCamera=null;const epoch=videoLoadEpoch,box=$('videoGrid'),status=$('videoLiveStatus');status.textContent='Получение списка камер…';try{
 const rows=await videoInventory(true);if(epoch!==videoLoadEpoch||videoTab!=='live'||!cameraVisible())return;videoRows=rows.filter(c=>c.active);
 const picker=$('videoCamera');const selected=requested||picker.value;picker.replaceChildren();picker.append(new Option('Все камеры',''));for(const c of videoRows)picker.append(new Option(c.name,c.id));if(videoRows.some(c=>c.id===selected))picker.value=selected;else if(selected){picker.append(new Option('Камера недоступна',selected));picker.value=selected;status.textContent='Камера отключена или ещё не активирована во Frigate';return}
 if(requested)liveChoices.delete(requested+':single');renderLive();
 }catch(e){if(epoch===videoLoadEpoch)status.textContent=e.message}}
// A hidden tile does not keep a decoder/stream open indefinitely. A short
// grace period avoids repeated connections while the grid is being scrolled.
function liveTileLifecycle(tile,start,stop,position,Observer=window.IntersectionObserver){
 let disposed=false,running=false,pending=null,observer=null;
 const cancel=()=>{clearTimeout(pending);pending=null};
 const visible=on=>{if(disposed)return;cancel();
  if(on&&!running)pending=setTimeout(()=>{pending=null;if(!disposed&&!running){running=true;start()}},Math.min(1500,position*120));
  if(!on&&running)pending=setTimeout(()=>{pending=null;if(!disposed&&running){running=false;stop()}},3000);
 };
 if(Observer){observer=new Observer(entries=>{for(const e of entries)if(e.target===tile)visible(e.isIntersecting)}, {rootMargin:'120px'});observer.observe(tile)}else visible(true);
 return {restart:()=>{if(!disposed&&running){stop();start()}},dispose:()=>{disposed=true;cancel();observer?.disconnect();if(running){running=false;stop()}}};
}
function renderLive(){stopLive();if(!cameraVisible()||videoTab!=='live')return;const box=$('videoGrid'),n=Number($('videoLayout').value),id=$('videoCamera').value;const rows=id?videoRows.filter(c=>c.id===id):videoRows;box.style.gridTemplateColumns='repeat('+Math.sqrt(n)+',minmax(0,1fr))';
 for(let i=0;i<n;i++){const c=rows[i],tile=el('div',undefined,'videoTile');if(!c){tile.append(el('p','Нет камеры','subtle'));box.append(tile);continue}
 const top=el('div',undefined,'camera-live-heading'),label=el('b',c.name),full=el('button','⛶');full.type='button';full.title='Полноэкранный режим';full.setAttribute('aria-label','На весь экран: '+c.name);full.onclick=()=>fullVideo(tile);top.append(label,full);
 const v=document.createElement('video');v.autoplay=true;v.muted=true;v.playsInline=true;v.controls=false;v.addEventListener('dblclick',()=>fullVideo(tile));const status=el('small','Ожидание','subtle');const choice=document.createElement('select');choice.setAttribute('aria-label','Видеопоток '+c.name);choice.append(new Option('Основной','main'));if(c.hasSub)choice.append(new Option('Доп.','sub'));choice.hidden=!c.hasSub;choice.value=c.hasSub?(liveChoices.get(c.id+':'+(n===1?'single':'grid'))||(n===1?'main':'sub')):'main';let stop=()=>{};const key=c.id+':'+(n===1?'single':'grid');const start=()=>{liveChoices.set(key,choice.value);stop=livePlayer(tile,v,status,c.id,choice.value)};const pause=()=>{stop();stop=()=>{};status.textContent='Ожидание просмотра'};const sound=el('button','Звук');sound.type='button';
 let hasAudio=false,wantAudio=n===1;
 const syncAudio=()=>{
  const selected=n===1||document.fullscreenElement===tile;
  sound.hidden=!hasAudio||!selected;v.muted=sound.hidden||!wantAudio;
  sound.textContent=v.muted?'Включить звук':'Выключить звук';
 };
 v.addEventListener('cameraaudio',e=>{hasAudio=e.detail;syncAudio()});
 v.addEventListener('autoplayblocked',()=>{wantAudio=false;syncAudio()});
 v.addEventListener('emptied',()=>{hasAudio=false;syncAudio()});
 sound.onclick=()=>{wantAudio=!wantAudio;syncAudio();if(!v.muted)v.play().catch(()=>{wantAudio=false;syncAudio()})};
 document.addEventListener('fullscreenchange',syncAudio);
 videoPlayers.push(()=>document.removeEventListener('fullscreenchange',syncAudio));
 syncAudio();top.insertBefore(sound,full);top.insertBefore(choice,full);tile.append(top,v,status);box.append(tile);const lifecycle=liveTileLifecycle(tile,start,pause,i);choice.onchange=()=>{liveChoices.set(key,choice.value);lifecycle.restart()};videoPlayers.push(()=>lifecycle.dispose());}
 $('videoLiveStatus').textContent=rows.length?'Камер в просмотре: '+Math.min(n,rows.length):'Камеры ещё не активированы во Frigate';
}
function localDate(d){
 const parts=new Intl.DateTimeFormat('en-CA',{timeZone:houseTimezone,year:'numeric',month:'2-digit',day:'2-digit'}).formatToParts(d);
 const get=t=>parts.find(x=>x.type===t)?.value;return get('year')+'-'+get('month')+'-'+get('day');
}
function dayStart(date){const guess=Date.parse(date+'T00:00:00Z');if(!Number.isFinite(guess))return NaN;let lo=Math.floor(guess/1000)-129600,hi=Math.floor(guess/1000)+129600;while(lo<hi){const mid=Math.floor((lo+hi)/2);if(localDate(new Date(mid*1000))<date)lo=mid+1;else hi=mid}return localDate(new Date(lo*1000))===date?lo:NaN;}
function dateBounds(){const v=$('archiveDate').value;if(!/^\d{4}-\d{2}-\d{2}$/.test(v))return null;const next=new Date(v+'T00:00:00Z');next.setUTCDate(next.getUTCDate()+1);const a=dayStart(v),b=dayStart(next.toISOString().slice(0,10));if(!Number.isFinite(a)||!Number.isFinite(b)||b<=a)return null;return {after:a,before:b}}
function clock(t){return formatStamp(t,{hour:'2-digit',minute:'2-digit',second:'2-digit',hourCycle:'h23'})}
function setArchiveView(t){
 if(!archiveWindow)return;const a=archiveWindow.after,b=archiveWindow.before,span=Math.min(b-a,Number($('archiveZoom').value)*3600);
 const start=Math.max(a,Math.min(b-span,Math.floor(t-span/2)));archiveView={after:start,before:start+span};
 const slider=$('archiveCursor');slider.min=start;slider.max=start+span-1;slider.value=Math.max(start,Math.min(start+span-1,t));slider.disabled=false;$('archiveTime').textContent=clock(Number(slider.value));drawArchive();
}
function drawArchive(){const canvas=$('archiveTimeline'),ctx=canvas.getContext('2d');if(ctx){ctx.clearRect(0,0,canvas.width,canvas.height);ctx.fillStyle='#394454';ctx.fillRect(0,0,canvas.width,canvas.height);}if(!archiveView){$('archiveCursor').disabled=true;for(const id of ['archiveBegin','archiveEnd','archiveZone','archiveTime'])$(id).textContent='—';return;}if(!ctx)return;
 const a=archiveView.after,d=archiveView.before-a,w=canvas.width;for(const s of archiveSegments){const x=Math.max(0,(s.start-a)/d*w),end=Math.min(w,(s.end-a)/d*w);if(end<=x)continue;ctx.fillStyle=s.motion?'#e9a23b':'#34a77b';ctx.fillRect(x,4,Math.max(1,end-x),canvas.height-8);}
 ctx.strokeStyle='#b4c0ce';ctx.lineWidth=1;for(let i=1;i<6;i++){const x=i*w/6;ctx.beginPath();ctx.moveTo(x,0);ctx.lineTo(x,canvas.height);ctx.stroke();}
 const x=(Number($('archiveCursor').value)-a)/d*w;ctx.fillStyle='#f87171';ctx.fillRect(Math.max(0,Math.min(w-2,x)),0,2,canvas.height);
 $('archiveBegin').textContent=clock(a);$('archiveEnd').textContent=clock(archiveView.before);$('archiveZone').textContent=houseTimezone;
}
let archiveEventRequest=null;
function clearArchiveEvents(){if(archiveEventRequest)archiveEventRequest.abort();archiveEventRequest=null;$('archiveEventsList').replaceChildren();$('archiveEventsStatus').textContent='';}
$('archiveEventsLoad').onclick=async()=>{
 if(!cameraVisible()||videoTab!=='archive'||!archiveWindow||archiveEventRequest)return;
 const id=$('archiveCamera').value,w=archiveWindow,who=activeUser,epoch=archiveEpoch,abort=new AbortController();if(!validVideoId(id))return;
 archiveEventRequest=abort;$('archiveEventsStatus').textContent='Загрузка событий объектов…';$('archiveEventsList').replaceChildren();
 const current=()=>archiveEventRequest===abort&&who===activeUser&&epoch===archiveEpoch&&cameraVisible()&&videoTab==='archive';
 try{
  const response=await fetch('/api/video/'+encodeURIComponent(id)+'/events?after='+w.after+'&before='+w.before,{cache:'no-store',credentials:'same-origin',signal:abort.signal});
  if(!response.ok)throw Error('События недоступны: HTTP '+response.status);
  const data=await response.json();if(!current())return;
  for(const e of (data.events||[]).slice(0,100)){
   if(!Number.isFinite(e.start)||e.start<w.after||e.start>=w.before||typeof e.label!=='string')continue;
   const b=el('button',clock(e.start)+' · '+e.label+(Number.isFinite(e.score)?' · '+Math.round(e.score*100)+'%':'')+(e.recording===false?' · без записи':''));b.type='button';
   b.onclick=()=>{if(who===activeUser&&epoch===archiveEpoch&&cameraVisible()&&videoTab==='archive'){if(archiveSegments.some(s=>s.start<=e.start&&s.end>e.start))archiveAt(Math.floor(e.start));else $('archiveEventsStatus').textContent='Для этого события нет доступной записи.'}};
   $('archiveEventsList').append(b);
  }
  $('archiveEventsStatus').textContent=data.events?.length?'Событий: '+data.events.length+(data.limited?' (последние 100)':''):'События объектов не найдены; это не означает отсутствия движения.';
 }catch(e){if(current()&&e.name!=='AbortError')$('archiveEventsStatus').textContent=e.message}
 finally{if(archiveEventRequest===abort)archiveEventRequest=null}
};
async function prepareArchive(){stopArchive();const epoch=archiveEpoch;const who=activeUser;try{const rows=await videoInventory();if(epoch!==archiveEpoch||who!==activeUser||videoTab!=='archive')return;const s=$('archiveCamera'),prev=s.value;s.replaceChildren();for(const c of rows)s.append(new Option(c.name,c.id));if(rows.some(c=>c.id===prev))s.value=prev;if(!$('archiveDate').value)$('archiveDate').value=localDate(new Date());if(!rows.length){$('archiveStatus').textContent='Камер нет';return}await loadArchive()}catch(e){if(epoch===archiveEpoch)$('archiveStatus').textContent=e.message}}
async function loadArchive(){stopArchive();const epoch=archiveEpoch,id=$('archiveCamera').value,w=dateBounds();if(!validVideoId(id)||!w)return;archiveWindow=w;setArchiveView(w.after);const slider=$('archiveCursor');$('archiveStatus').textContent='Загрузка записей…';try{
 const d=await api('video/'+encodeURIComponent(id)+'/recordings?after='+w.after+'&before='+w.before);if(epoch!==archiveEpoch||videoTab!=='archive')return;
 archiveSegments=(d.segments||[]).filter(x=>Number.isFinite(x.start)&&Number.isFinite(x.end)&&Number.isInteger(x.file)&&x.end>x.start).sort((a,b)=>a.start-b.start);drawArchive();
 if(!archiveSegments.length){$('archiveStatus').textContent='На выбранную дату нет записей';return}
 $('archiveStatus').textContent='Фрагментов: '+archiveSegments.length+' · выберите время';setArchiveView(Math.max(w.after,Math.floor(archiveSegments[0].start)));$('archiveTime').textContent=clock(Number(slider.value));drawArchive();
 }catch(e){if(epoch===archiveEpoch)$('archiveStatus').textContent=e.message}}
function archiveAt(t,play=true){
 if(!archiveWindow||!archiveSegments.length||!Number.isFinite(t))return;
 t=Math.max(archiveWindow.after,Math.min(archiveWindow.before-1,Math.floor(t)));
 let i=archiveSegments.findIndex(s=>s.start<=t&&s.end>t);
 if(i<0)i=archiveSegments.findIndex(s=>s.start>=t&&s.start<archiveWindow.before);
 if(i<0){
  // An empty tail of the selected day must not leave the old clip playing.
  archiveIndex=-1;clearArchiveAhead();cancelArchiveVideo();
  if(!archiveView||t<archiveView.after||t>=archiveView.before)setArchiveView(t);
  $('archiveCursor').value=t;$('archiveTime').textContent=clock(t);drawArchive();
  $('archiveStatus').textContent='После выбранного времени записей нет';return;
 }
 const s=archiveSegments[i];openArchiveSegment(i,Math.max(0,t-s.start),play);
}
// Skip fully duplicated recordings and seek past overlaps in the next file.
function archiveContinuation(){
 const current=archiveSegments[archiveIndex];
 if(!current||!archiveWindow||current.end>=archiveWindow.before)return null;
 for(let i=archiveIndex+1;i<archiveSegments.length;i++){
  const s=archiveSegments[i];
  if(s.start>=archiveWindow.before)break;
  if(s.end>current.end)return {index:i,offset:Math.max(0,current.end-s.start)};
 }
 return null;
}
async function openArchiveSegment(i,offset=0,play=true){if(i<0||i>=archiveSegments.length)return;const id=$('archiveCamera').value,s=archiveSegments[i],v=$('archiveVideo');if(!validVideoId(id))return;
 archiveIndex=-1;cancelArchiveVideo();archiveIndex=i;archiveSeek=offset;archiveWantPlay=play;const epoch=archivePlayEpoch,who=activeUser,t=Math.floor(s.start+offset);
 if(!archiveView||t<archiveView.after||t>=archiveView.before)setArchiveView(t);
 $('archiveCursor').value=t;$('archiveTime').textContent=clock(t);drawArchive();
 const label=clock(s.start)+' — '+clock(s.end)+(s.motion?' · движение':'');
 if($('archiveCodec').value==='original'){
  const ahead=archiveAhead,blob=ahead?.id===id&&ahead.file===s.file&&ahead.mode==='original'?ahead.blob:null;
  clearArchiveAhead();
  if(blob){archiveObject=URL.createObjectURL(blob);v.src=archiveObject}else v.src='/api/video/'+encodeURIComponent(id)+'/segment/'+s.file;
  v.load();$('archiveStatus').textContent=label;return
 }
 $('archiveStatus').textContent=label+' · подготовка H.264…';
 let ahead=archiveAhead;archiveAhead=null;if(ahead&&(ahead.id!==id||ahead.file!==s.file||ahead.mode!=='compatible')){ahead.abort.abort();ahead=null;}
 const abort=ahead?.abort||new AbortController();archiveFetch=abort;
 try{
  let blob=ahead?await ahead.promise:null;
  if(!blob)blob=await fetchCompatible(id,s.file,abort.signal);
  if(epoch!==archivePlayEpoch||who!==activeUser||videoTab!=='archive')return;
  archiveObject=URL.createObjectURL(blob);v.src=archiveObject;v.load();$('archiveStatus').textContent=label+' · H.264';

 }catch(e){if(epoch===archivePlayEpoch&&e.name!=='AbortError')$('archiveStatus').textContent=label+' · не удалось подготовить видео: '+e.message}
}
$('archiveVideo').onloadedmetadata=()=>{const v=$('archiveVideo');if(archiveIndex<0)return;v.playbackRate=Number($('archiveSpeed').value);if(archiveSeek!=null){v.currentTime=Math.max(0,Math.min(archiveSeek,Math.max(0,v.duration-.05)));archiveSeek=null}if(archiveWantPlay)v.play().catch(()=>{$('archiveStatus').textContent+=' · нажмите Play'})};
$('archiveVideo').onplaying=()=>prefetchArchiveNext();
$('archiveVideo').ontimeupdate=()=>{if(archiveIndex<0||!archiveSegments[archiveIndex])return;const t=archiveSegments[archiveIndex].start+$('archiveVideo').currentTime;if(archiveView&&(t<archiveView.after||t>=archiveView.before))setArchiveView(Math.floor(t));$('archiveCursor').value=Math.floor(t);$('archiveTime').textContent=clock(t);drawArchive()};
$('archiveVideo').onended=()=>{if(archiveIndex<0||!$('archiveVideo').ended)return;const next=archiveContinuation();if(next)openArchiveSegment(next.index,next.offset);else $('archiveStatus').textContent='Конец доступной записи'};
$('archiveVideo').onerror=()=>{if(archiveIndex>=0)$('archiveStatus').textContent='Не удалось воспроизвести фрагмент. Проверьте кодек или выберите другое время.'};
$('archiveTimeline').onclick=e=>{if(!archiveView)return;const rect=e.currentTarget.getBoundingClientRect(),f=Math.max(0,Math.min(1,(e.clientX-rect.left)/rect.width));const t=Math.min(archiveView.before-1,Math.floor(archiveView.after+f*(archiveView.before-archiveView.after)));archiveAt(t)};
$('archiveCursor').oninput=()=>{$('archiveTime').textContent=clock(Number($('archiveCursor').value));drawArchive()};
$('archiveCursor').onchange=()=>archiveAt(Number($('archiveCursor').value));
$('archivePlay').onclick=()=>archiveAt(Number($('archiveCursor').value));
$('archiveBack').onclick=()=>archiveAt(Number($('archiveCursor').value)-10);
$('archiveForward').onclick=()=>archiveAt(Number($('archiveCursor').value)+10);
$('archiveZoom').onchange=()=>setArchiveView(Number($('archiveCursor').value));
$('archivePrev').onclick=()=>{if(archiveView)setArchiveView(archiveView.after-(archiveView.before-archiveView.after)/2)};
$('archiveNext').onclick=()=>{if(archiveView)setArchiveView(archiveView.before+(archiveView.before-archiveView.after)/2)};
$('archiveCodec').onchange=()=>{if(archiveIndex>=0)archiveAt(Number($('archiveCursor').value))};
$('archiveSpeed').onchange=()=>{$('archiveVideo').playbackRate=Number($('archiveSpeed').value)};
$('archiveExport').onclick=()=>{
 if(archiveIndex<0||!archiveSegments[archiveIndex])return;
 const id=$('archiveCamera').value;if(!validVideoId(id))return;
 const a=document.createElement('a');a.href='/api/video/'+encodeURIComponent(id)+'/segment/'+archiveSegments[archiveIndex].file;a.download='camera-'+archiveSegments[archiveIndex].file+'.mp4';document.body.append(a);a.click();a.remove();
};
function archiveClipRange(mark,seconds,window,segments,now){
 if(!window||!Number.isSafeInteger(mark)||!Number.isInteger(seconds)||seconds<1||seconds>60)return null;
 const first=Math.floor(mark),last=first+seconds;
 if(first<window.after||last>window.before||last>now||!segments.some(s=>s.start<=first&&first<s.end))return null;
 return {after:first,before:last};
}
$('archiveClipExport').onclick=async()=>{
 const button=$('archiveClipExport'),status=$('archiveClipStatus'),who=activeUser,epoch=archiveEpoch;
 if(archiveClipRequest||!isAdmin()||videoTab!=='archive')return;
 const id=$('archiveCamera').value,q=archiveClipRange(Number($('archiveCursor').value),$('archiveClipSeconds').valueAsNumber,archiveWindow,archiveSegments,Math.floor(Date.now()/1000));
 if(!validVideoId(id)||!q){status.textContent='Выбери точку с записью и 1–60 секунд в пределах выбранного дня, без будущего времени.';return}
 const abort=new AbortController();archiveClipRequest=abort;button.disabled=true;
 const current=()=>archiveClipRequest===abort&&epoch===archiveEpoch&&who===activeUser&&isAdmin()&&videoTab==='archive';
 status.textContent='Подготовка MP4: '+clock(q.after)+' – '+clock(q.before)+'…';
 try{
  const response=await fetch('/api/video/'+encodeURIComponent(id)+'/export?'+new URLSearchParams(q),{credentials:'same-origin',cache:'no-store',signal:abort.signal});
  if(response.status===401||response.status===403)throw new Error('Нет доступа к экспорту. Проверь вход в систему.');
  if(!response.ok||response.headers.get('content-type')!=='video/mp4')throw new Error('Не удалось получить MP4. Попробуй снова или выбери другой диапазон.');
  const blob=await boundedVideoBlob(response,16*1024*1024,abort.signal);
  if(!current())return;
  if(!blob.size||blob.size>16*1024*1024)throw new Error('Сервер вернул пустой или слишком большой файл.');
  const url=URL.createObjectURL(blob),a=document.createElement('a');a.href=url;a.download='camera-'+id+'-'+q.after+'-'+q.before+'.mp4';document.body.append(a);
  try{a.click()}finally{a.remove();setTimeout(()=>URL.revokeObjectURL(url),1000)}
  status.textContent='MP4 передан браузеру. При пробелах в архиве файл может быть короче выбранного диапазона.';
 }catch(e){if(current()&&e.name!=='AbortError')status.textContent=e.message}
 finally{if(archiveClipRequest===abort){archiveClipRequest=null;button.disabled=false}}
};
$('archiveFull').onclick=()=>fullVideo($('archiveVideoWrap'));
$('archiveCamera').onchange=()=>run(loadArchive);$('archiveDate').onchange=()=>run(loadArchive);$('archiveReload').onclick=()=>run(loadArchive);
$('videoLayout').onchange=()=>renderLive();$('videoCamera').onchange=()=>renderLive();$('videoLiveReload').onclick=()=>run(refreshLive);
for(const k of ['live','archive','settings'])$('videoTab'+k).onclick=()=>videoMode(k);
document.addEventListener('visibilitychange',()=>{if(document.hidden){stopLive();clearArchiveAhead();clearArchiveEvents();if(videoTab==='archive')$('archiveVideo').pause()}else if(cameraVisible()&&videoTab==='live')run(refreshLive)});
window.addEventListener('pagehide',()=>{stopLive();stopArchive()});


var cameraDiscoveryView=null,cameraListEpoch=0;
let cameraEditing=null,cameraVerifyRequest=null,cameraProbeEpoch=0,cameraChannels=[];
// A create can commit before the HTTP response is lost. Block re-submission
// until the operator explicitly refreshes and checks the registry.
var cameraCreateGuard='',cameraCreateInFlight=false;
const cameraCreateUnknown='Результат добавления неизвестен. Обновите список камер и проверьте, не появилась ли уже камера. Не добавляйте её повторно до проверки.';
const cameraCreateChecked='Список обновлён. Проверьте, не была ли камера уже добавлена.';
function cameraCreateMayOpen(){
 if(cameraCreateInFlight)return false;
 if(cameraCreateGuard==='refresh'){$('cameraManagerStatus').textContent=cameraCreateUnknown;return false}
 if(cameraCreateGuard==='verify'){
  if(!confirm(cameraCreateChecked+' Продолжить добавление новой камеры?'))return false;
  cameraCreateGuard='';
 }
 return true;
}

function cameraVendorPaths(vendor,channel){
 if(!Number.isInteger(channel)||channel<1||channel>64)return null;
 if(vendor==='hikvision')return {main:'/Streaming/Channels/'+channel+'01',sub:'/Streaming/Channels/'+channel+'02'};
 if(vendor==='dahua')return {main:'/cam/realmonitor?channel='+channel+'&subtype=0',sub:'/cam/realmonitor?channel='+channel+'&subtype=1'};
 if(vendor==='reolink'){const n=String(channel).padStart(2,'0');return {main:'/Preview_'+n+'_main',sub:'/Preview_'+n+'_sub'}}
 return null;
}
$('camVendorUse').onclick=()=>{
 if(!isAdmin()||!$('cameraEditDialog').open||$('cameraSave').disabled||cameraVerifyRequest)return;
 const paths=cameraVendorPaths($('camVendorPreset').value,$('camVendorChannel').valueAsNumber);
 if(!paths){$('camVendorStatus').textContent='Выберите канал 1–64.';return}
 $('camTransport').value='rtsp_tcp';$('camMain').value=paths.main;$('camSub').value=paths.sub;
 if(!cameraEditing&&[80,1935].includes(Number($('camPort').value)))$('camPort').value=554;
 resetCameraVerify();$('camVendorStatus').textContent='Проверка путей выбранного канала. Настройки не сохраняются автоматически.';return $('camVerifyMjpeg').onclick();
};
function cameraEdit(row,address='',onvifPort=80){
 if(!isAdmin()||cameraCreateInFlight||(!row&&!cameraCreateMayOpen()))return;cameraProbeEpoch++;cameraChannels=[];$('camOnvifChannelWrap').hidden=true;cameraEditing=row;$('camMac').value=row?.mac||'';$('camVendorPreset').value='hikvision';$('camVendorChannel').value=1;$('camVendorStatus').textContent='Шаблоны не подтверждают наличие видео. После выбора проверьте потоки.';$('camOnvifPort').value=onvifPort||80;$('camAutoStatus').textContent='Введите логин и пароль ONVIF, затем определите потоки.';
 $('camName').value=row?.name||'';$('camAddress').value=row?.address||address;$('camPort').value=row?.port||554;$('camMain').value=row?.main_path||'';$('camSub').value=row?.sub_path||'';
 $('camUsername').value='';$('camPassword').value='';$('camChangeSecret').checked=!row;
 $('camTransport').value=row?.transport||'rtsp_tcp';$('camDetect').checked=!!row?.detect_objects;$('camEnabled').checked=row?row.enabled:true;$('camMode').value=row?.mode||'continuous';$('camDays').value=row?.days||30;$('cameraEditStatus').textContent='';
 resetCameraVerify();$('cameraEditDialog').showModal();
}
$('camTransport').onchange=()=>{
 resetCameraVerify();if(cameraEditing)return;const port=$('camPort'),current=Number(port.value),t=$('camTransport').value;
 if([80,554,1935].includes(current))port.value=t==='rtmp'?1935:t.startsWith('http_')?80:554;
};
$('camAutoStreams').onclick=async()=>{
 if(!isAdmin())return;const b=$('camAutoStreams'),status=$('camAutoStatus'),who=activeUser,dialog=$('cameraEditDialog'),address=$('camAddress').value,port=Number($('camOnvifPort').value);if(b.disabled)return;const epoch=++cameraProbeEpoch;
 b.disabled=true;status.textContent='Получение ONVIF-профилей…';try{
 const d=await api('cameras/probe',{address,onvif_port:port,username:$('camUsername').value,password:$('camPassword').value});
 if(epoch!==cameraProbeEpoch||!dialog.open||who!==activeUser||!isAdmin()||address!==$('camAddress').value||port!==Number($('camOnvifPort').value))return;
 $('camTransport').value='rtsp_tcp';resetCameraVerify();$('camPort').value=d.port;$('camMain').value=d.main_path;$('camSub').value=d.sub_path||'';
 cameraChannels=Array.isArray(d.channels)?d.channels.slice(0,8):[];
 const picker=$('camOnvifChannel');picker.replaceChildren();for(const [i,ch] of cameraChannels.entries())picker.append(new Option((ch.source_known===false?'Профиль (источник неизвестен) ':'Источник ')+(i+1)+' · '+ch.main.width+'×'+ch.main.height,String(i)));$('camOnvifChannelWrap').hidden=cameraChannels.length<2;
 const fmt=p=>p?p.width+'×'+p.height+' '+p.codec:'не найден';if(d.device&&!$('camName').value.trim())$('camName').value=[d.device.manufacturer,d.device.model].filter(Boolean).join(' ');status.textContent=(d.device?[d.device.manufacturer,d.device.model].filter(Boolean).join(' ')+' · ':'')+'Основной: '+fmt(d.main)+'; дополнительный: '+fmt(d.sub)+'. Пути защищены шифрованием; видеопоток ещё не проверен.'+formatOnvifPtz(d.ptz)+(cameraChannels.length?' · Источников: '+cameraChannels.length+(d.partial?' (неполный список)':'')+(Number.isInteger(d.reported_sources)?' · Заявлено источников: '+d.reported_sources:''):'');
  }catch(e){if(epoch===cameraProbeEpoch&&dialog.open&&who===activeUser&&isAdmin())status.textContent=e.message}finally{b.disabled=false}
};
$('camOnvifChannel').onchange=()=>{
 const ch=cameraChannels[Number($('camOnvifChannel').value)];
 if(!isAdmin()||!$('cameraEditDialog').open||!ch||$('cameraSave').disabled)return;
 $('camTransport').value='rtsp_tcp';$('camPort').value=ch.port;$('camMain').value=ch.main_path;$('camSub').value=ch.sub_path||'';resetCameraVerify();
};
for(const id of ['camAddress','camOnvifPort','camUsername','camPassword'])$(id).addEventListener('input',()=>{cameraProbeEpoch++;cameraChannels=[];$('camOnvifChannelWrap').hidden=true});
function clearCameraPreview(){
 for(const k of ['Main','Sub']){$('camPreview'+k).removeAttribute('src');$('camPreview'+k+'Wrap').hidden=true}
 $('camPreviewFrames').hidden=true;
}
function showCameraPreview(kind,row){
 if(row?.state!=='verified'||row.verified_stream!==true||row.frames!==2||typeof row.preview_bmp!=='string'||row.preview_bmp.length!==230472||!row.preview_bmp.startsWith('Qk')||! /^[A-Za-z0-9+/]+={0,2}$/.test(row.preview_bmp))return;
 $('camPreview'+kind).src='data:image/bmp;base64,'+row.preview_bmp;
 $('camPreview'+kind+'Wrap').hidden=false;$('camPreviewFrames').hidden=false;
}
function resetCameraVerify(){
 clearCameraPreview();
 if(cameraVerifyRequest)cameraVerifyRequest.abort();
 cameraVerifyRequest=null;
 const button=$('camVerifyMjpeg'),status=$('camVerifyStatus');
 button.hidden=status.hidden=false;button.disabled=false;
 status.textContent='Проверка основного и дополнительного потоков без сохранения камеры. Если ввели новый логин или пароль, отметьте их использование для видео.';
}
for(const id of ['camAddress','camPort','camMain','camSub','camUsername','camPassword']){
 $(id).addEventListener('input',resetCameraVerify);
}
$('camChangeSecret').addEventListener('change',resetCameraVerify);
function cameraCredentialChoiceNeeded(){
 return !$('camChangeSecret').checked&&Boolean($('camUsername').value||$('camPassword').value);
}
const cameraCredentialChoiceMessage='Логин или пароль введены, но не выбраны для видео. Отметьте «Использовать введённые логин и пароль для видео» или очистите оба поля, чтобы оставить сохранённые данные.';
function cameraVerifyLine(title,row){
 if(!row||typeof row!=='object')return title+': сервер не подтвердил результат';
 if(row.state==='not_configured')return title+': не задан';
 const reach=row.reachable===true?'связь есть':row.reachable===false?'нет связи':'связь не подтверждена';
 const states={auth_error:'отказ в авторизации — проверьте логин, пароль и разрешение RTSP',path_not_found:'путь потока не найден',timeout:'истекло время проверки',transport_rejected:'камера отклонила выбранный транспорт',limit:'превышен безопасный лимит проверки',sandbox_unavailable:'изолированный декодер недоступен',unsupported:'транспорт не поддерживается',unreachable:'порт недоступен',no_video:'два декодируемых кадра не получены'};
 if(row.state==='verified'&&row.verified_stream===true&&row.frames===2&&Number.isInteger(row.width)&&Number.isInteger(row.height)&&row.width>0&&row.height>0&&row.width<=4096&&row.height<=4096){
  const codec=['H264','H265','MJPEG','MPEG4','MPEG2','VP8','VP9','AV1'].includes(row.codec)?row.codec:'кодек не определён';
  const fps=typeof row.sample_fps==='number'&&Number.isFinite(row.sample_fps)&&row.sample_fps>=.1&&row.sample_fps<=250?' · '+row.sample_fps+' FPS по двум кадрам':typeof row.nominal_fps==='number'&&Number.isFinite(row.nominal_fps)&&row.nominal_fps>=.1&&row.nominal_fps<=250?' · '+row.nominal_fps+' FPS (заявлено)':' · FPS не определён';
  return title+': ✓ '+reach+' · доступ к видео подтверждён · '+row.width+'×'+row.height+' · '+codec+fps;
 }
 return title+': '+reach+' · '+(states[row.state]||'сервер не подтвердил видеопоток');
}
$('camVerifyMjpeg').onclick=async()=>{
 const button=$('camVerifyMjpeg'),status=$('camVerifyStatus'),dialog=$('cameraEditDialog'),who=activeUser;
 if(!dialog.open||!isAdmin()||cameraVerifyRequest||$('cameraSave').disabled)return;
 if(cameraCredentialChoiceNeeded()){status.textContent=cameraCredentialChoiceMessage;return}
 const transport=$('camTransport').value,main_path=$('camMain').value,sub_path=$('camSub').value,address=$('camAddress').value,port=$('camPort').valueAsNumber;
 const validPath=p=>p==='stored:'?!!cameraEditing:p.startsWith('onvif:')?transport.startsWith('rtsp_'):p.startsWith('/')&&!p.startsWith('//');
 if(!address||!Number.isInteger(port)||port<1||port>65535||!validPath(main_path)||(sub_path&&!validPath(sub_path))){
  status.textContent='Введите адрес, корректный порт и пути потоков. Сохранённый путь доступен только для редактируемой камеры.';return;
 }
 clearCameraPreview();const abort=new AbortController();cameraVerifyRequest=abort;button.disabled=true;
 const current=()=>cameraVerifyRequest===abort&&dialog.open&&who===activeUser&&isAdmin();
 status.textContent='Проверяю основной и дополнительный потоки…';
 try{
  const body={id:cameraEditing?.id||'',revision:cameraEditing?.revision||0,address,port,transport,main_path,sub_path,preview:true};
  if($('camChangeSecret').checked){body.username=$('camUsername').value;body.password=$('camPassword').value}
  const r=await fetch('/api/cameras/verify-streams',{method:'POST',cache:'no-store',signal:abort.signal,
   headers:{'Content-Type':'application/json','X-Tuya-Request':'1'},body:JSON.stringify(body)});
  if(!current())return;
  if(r.status===401||r.status===403)throw new Error('Нет доступа к проверке. Проверь вход и разрешённую локальную сеть.');
  if(r.status===429)throw new Error('Проверка занята. Подожди несколько секунд и попробуй снова.');
  if(r.status===409)throw new Error('Камера изменилась. Открой настройки заново.');
  if(r.status===400)throw new Error('Проверь адрес, порт, пути и учётные данные. Сохранённые секреты нельзя использовать для другого адреса, порта или транспорта.');
  if(!r.ok)throw new Error('Проверка видеопотоков недоступна.');
  const d=await r.json().catch(()=>null);if(!current())return;
  if(d?.read_only!==true||d.saved!==false||d.transport!==transport||!d.main||!d.sub)throw new Error('Сервер не подтвердил результат проверки.');
  status.textContent=cameraVerifyLine('Основной',d.main)+'\n'+cameraVerifyLine('Дополнительный',d.sub)+'\nНастройки камеры не изменены. Предпросмотр — отдельные кадры, не прямой эфир.';
  showCameraPreview('Main',d.main);showCameraPreview('Sub',d.sub);
 }catch(e){if(current()&&e.name!=='AbortError')status.textContent=e instanceof TypeError?'Связь с сервером прервалась; проверка не подтверждена.':e.message}
 finally{if(cameraVerifyRequest===abort){cameraVerifyRequest=null;button.disabled=false}}
};
$('cameraEditClose').onclick=()=>$('cameraEditDialog').close();
$('cameraEditDialog').addEventListener('close',()=>{cameraProbeEpoch++;cameraChannels=[];$('camOnvifChannelWrap').hidden=true;resetCameraVerify();$('camUsername').value='';$('camPassword').value='';$('camMain').value='';$('camSub').value='';cameraEditing=null});
$('cameraAdd').onclick=()=>cameraEdit(null);
$('cameraListRefresh').onclick=()=>run(()=>cameraList(true));
function openCameraPtz(c,who){
 if(who!==activeUser||!isAdmin())return;
 const dialog=el('dialog'),title=el('h2','PTZ · '+c.name),form=el('div');dialog.append(title,form);
 const port=el('input');port.type='number';port.min=1;port.max=65535;port.value='80';
 const user=el('input');user.autocomplete='off';user.placeholder='Логин ONVIF';const password=el('input');password.type='password';password.autocomplete='off';password.placeholder='Пароль ONVIF';
 const status=el('p','Введите действующие данные ONVIF. Каждая кнопка отправляет один относительный шаг только после подтверждения.');form.append(el('p','Порт ONVIF'),port,user,password,status);
 const hik=c.ptz_protocol==='hcnetsdk';let hold=null,keepBusy=false;
 const sendHold=(phase,h)=>api('cameras/ptz',{id:c.id,revision:c.revision,onvif_port:80,username:'',password:'',direction:h.direction,confirmed:true,phase,hold_id:h.id});
 const stopHold=()=>{const h=hold;if(!h)return;hold=null;clearTimeout(h.delay);clearInterval(h.timer);if(!h.started){running=false;return;}sendHold('stop',h).catch(()=>{});};
 const visibility=()=>{if(document.hidden)stopHold()};
 if(hik){form.firstChild.hidden=true;port.hidden=user.hidden=password.hidden=true;status.textContent=c.ptz_hold?'Удерживайте кнопку для движения.':'Доступен один шаг за нажатие. Для удержания обновите драйвер PTZ.';document.addEventListener('visibilitychange',visibility);window.addEventListener('blur',stopHold);}
 const buttons=[];let running=false;
 for(const [direction,label] of [['left','←'],['up','↑'],['down','↓'],['right','→'],['zoom_in','Зум +'],['zoom_out','Зум −']]){
  const b=el('button',label);b.type='button';buttons.push(b);form.append(b);
  if(hik){
   b.style.touchAction='none';
   const current=()=>dialog.open&&who===activeUser&&isAdmin()&&!document.hidden;
   b.onpointerdown=e=>{
    if(running||hold||!current()||!e.isPrimary||e.button!==0)return;
    e.preventDefault();b.setPointerCapture(e.pointerId);
    const h={id:crypto.randomUUID(),direction,pointer:e.pointerId};hold=h;running=true;
    if(c.ptz_hold)h.delay=setTimeout(()=>{
     if(hold!==h||!current()){stopHold();return;}
     h.started=true;
     h.timer=setInterval(()=>{
      if(hold!==h||!current()){stopHold();return;}
      if(!keepBusy){keepBusy=true;sendHold('keep',h).catch(()=>{}).finally(()=>keepBusy=false);}
     },250);
     sendHold('start',h).catch(e=>{status.textContent=e.message;}).finally(()=>{if(hold===h)stopHold();running=false;});
    },200);
   };
   b.onpointerup=e=>{
    if(hold?.pointer!==e.pointerId)return;
    const tap=!hold.started&&current();stopHold();
    if(tap){running=true;sendHold(undefined,{direction}).catch(e=>{status.textContent=e.message;}).finally(()=>running=false);}
   };
   b.onpointercancel=b.onlostpointercapture=e=>{if(hold?.pointer===e.pointerId)stopHold();};
   continue;
  }
  b.onclick=async()=>{if(running||!dialog.open||who!==activeUser||!isAdmin())return;
   const p=Number(port.value);if(!Number.isInteger(p)||p<1||p>65535||!user.value||!password.value){status.textContent='Укажите порт, логин и пароль ONVIF.';return}
   if(!confirm('Выполнить один физический шаг PTZ: '+label+' для '+c.name+'?'))return;
   running=true;buttons.forEach(x=>x.disabled=true);status.textContent='Проверка точного профиля и команда…';
   try{const r=await api('cameras/ptz',{id:c.id,revision:c.revision,onvif_port:p,username:user.value,password:password.value,direction,confirmed:true});
    if(dialog.open&&who===activeUser)status.textContent=r.acknowledged?'Камера подтвердила запрос. Проверьте положение по видео.':'Результат неизвестен — проверьте камеру.';
   }catch(e){if(dialog.open&&who===activeUser)status.textContent=e.message}
   finally{password.value='';running=false;buttons.forEach(x=>x.disabled=false)}
  };
 }
 const close=el('button','Закрыть');close.type='button';close.onclick=()=>dialog.close();form.append(close);
 dialog.addEventListener('close',()=>{stopHold();document.removeEventListener('visibilitychange',visibility);window.removeEventListener('blur',stopHold);user.value='';password.value='';dialog.remove()},{once:true});document.body.append(dialog);dialog.showModal();
}
async function openCameraDetection(c,who){
 if(who!==activeUser||!isAdmin()||c.archived)return;
 const d=await api('cameras/detection/'+encodeURIComponent(c.id));
 if(who!==activeUser||!isAdmin())return;
 const dialog=el('dialog'),status=el('p','При сохранении настройки автоматически передаются Frigate. Во время перезапуска видеомодуля все видеопотоки и запись временно прервутся.');
 dialog.append(el('h2','Детекция · '+c.name),status);
 const fields={};
 const spec=[['threshold','Порог изменения яркости (1–255)',1,255,1],['contour_area','Минимальная область движения (1–1000)',1,1000,1],['object_score','Порог уверенности объекта (0.50–0.99)',0.5,0.99,0.01],['left','Левая граница зоны',0,1,0.01],['top','Верхняя граница зоны',0,1,0.01],['right','Правая граница зоны',0,1,0.01],['bottom','Нижняя граница зоны',0,1,0.01]];
 const zone=el('input');zone.type='checkbox';zone.checked=d.settings.zone_enabled===true;
 const label=el('label','Отслеживать зону person/car ');label.append(zone);dialog.append(label);
 const preview=el('div');preview.style.cssText='position:relative;width:100%;max-width:420px;aspect-ratio:16/9;background:#222;overflow:hidden;border:1px solid #888';
 const image=el('img');image.alt='Последний кадр';image.style.cssText='display:block;width:100%;height:100%;object-fit:fill';const rect=el('div');rect.style.cssText='position:absolute;border:2px solid #ffd54a;box-sizing:border-box;background:rgba(255,213,74,.14);pointer-events:none';preview.append(image,rect);dialog.append(preview);
 // Fixed authenticated same-origin camera frame. No external image URLs.
 image.src='/api/frigate/cameras/'+encodeURIComponent(c.id)+'/frame?t='+Date.now();
 const draw=()=>{const v=Object.fromEntries(Object.entries(fields).map(([k,x])=>[k,x.valueAsNumber]));rect.hidden=!zone.checked||![v.left,v.top,v.right,v.bottom].every(Number.isFinite)||v.right<=v.left||v.bottom<=v.top;rect.style.left=(100*v.left)+'%';rect.style.top=(100*v.top)+'%';rect.style.width=(100*(v.right-v.left))+'%';rect.style.height=(100*(v.bottom-v.top))+'%'};
 for(const [key,title,min,max,step] of spec){const l=el('label',title),input=el('input');input.type='number';input.min=min;input.max=max;input.step=step;input.value=String(d.settings[key]);input.addEventListener('input',draw);fields[key]=input;l.append(input);dialog.append(l)}
 zone.addEventListener('change',draw);draw();
 dialog.append(el('p','Зона отмечает присутствие объектов, но сама по себе не ограничивает все события и не является маской приватности. Чем выше порог и минимальная область, тем меньше чувствительность к движению.'));
 const save=el('button','Сохранить'),close=el('button','Закрыть');save.type=close.type='button';dialog.append(save,close);
 close.onclick=()=>dialog.close();dialog.addEventListener('close',()=>{image.removeAttribute('src');dialog.remove()},{once:true});
 save.onclick=async()=>{if(save.disabled||!dialog.open||who!==activeUser||!isAdmin())return;
  const settings={zone_enabled:zone.checked};for(const [k,x] of Object.entries(fields)){if(!x.checkValidity()||!Number.isFinite(x.valueAsNumber)){status.textContent='Проверьте диапазоны значений.';return}settings[k]=x.valueAsNumber}
  if(settings.right-settings.left<0.01||settings.bottom-settings.top<0.01){status.textContent='Зона должна иметь ненулевую ширину и высоту.';return}
  save.disabled=true;status.textContent='Сохранение и синхронизация…';try{const result=await api('cameras/detection',{id:c.id,revision:d.revision,settings});if(who===activeUser&&isAdmin()){dialog.close();await cameraList();cameraSyncStatus(result,who)}}catch(e){if(dialog.open&&who===activeUser)status.textContent=e.message}finally{save.disabled=false}
 };
 document.body.append(dialog);dialog.showModal();
}
function cameraSyncMessage(result){
 if(result?.pending===true)return 'Настройки сохранены, но не переданы Frigate. Повторите синхронизацию в карточке камеры.';
 if(result?.restart_required===true)return 'Настройки переданы Frigate, но запрос перезапуска не подтверждён. Повторите синхронизацию.';
 if(result?.restart_requested===true)return 'Настройки переданы Frigate. Запрос перезапуска принят; проверьте видео после запуска.';
 return 'Настройки сохранены. Состояние видеопотока проверьте отдельно.';
}
function cameraSyncStatus(result,who){
 if(who!==activeUser||!isAdmin())return;
 const status=$('cameraManagerStatus');status.textContent=cameraSyncMessage(result);
 // Только совместимость со старым сервером: обычное сохранение и новый API
 // сами запрашивают рестарт; повтор на новом API доступен в карточке камеры.
 if(result?.restart_required===true&&typeof result.restart_requested!=='boolean'){
  const retry=el('button','Повторить перезапуск Frigate');retry.type='button';
  retry.onclick=()=>run(async()=>{if(retry.disabled||who!==activeUser||!isAdmin()||!confirm('Перезапустить только Frigate? Все видеопотоки и запись временно прервутся.'))return;
   retry.disabled=true;try{const r=await api('cameras/restart-frigate',{});cameraSyncStatus(r,who)}finally{retry.disabled=false}});
  status.append(retry);
 }
}
function cameraRegistryCard(c,who,ptzEnabled=false){
 const tile=el('div',undefined,'tile camera-compact-card');
 const state=c.archived?'В архиве':c.enabled?'Включена':'Отключена';
 tile.append(el('b',c.name),el('small',state+(c.pending?' · Не передано':c.restart_required?' · Перезапуск не подтверждён':'')));
 const current=()=>who===activeUser&&isAdmin();
 const edit=el('button',c.archived?'Восстановить / изменить':'Настройки');edit.type='button';edit.onclick=()=>{if(current())cameraEdit(c)};tile.append(edit);
 if(ptzEnabled&&c.ptz_supported!==false&&c.enabled&&!c.archived&&!c.pending&&!c.restart_required&&String(c.transport).startsWith('rtsp_')){const ptz=el('button','PTZ · управление');ptz.type='button';ptz.onclick=()=>{if(current())openCameraPtz(c,who)};tile.append(ptz)}
 const details=cameraDetails('Дополнительно');details.append(el('small',c.address+':'+c.port),el('p',c.pending?'Изменения не переданы Frigate':c.restart_required?'Запрос перезапуска Frigate не подтверждён':'Конфигурация передана Frigate; наличие видео проверяется отдельно','subtle'));
 if(!c.archived){const detect=el('button','Зона и чувствительность');detect.type='button';detect.onclick=()=>run(async()=>{if(current())await openCameraDetection(c,who)});details.append(detect)}
 if(!c.archived){const archive=el('button','Убрать из активных');archive.type='button';archive.onclick=()=>run(async()=>{if(archive.disabled||!current()||!confirm('Отключить камеру? Записи не удаляются этой командой. Frigate перезапустится: видеопотоки и запись временно прервутся.'))return;archive.disabled=true;try{const result=await api('cameras/archive',{id:c.id,revision:c.revision});if(current()){await cameraList();cameraSyncStatus(result,who)}}finally{archive.disabled=false}});details.append(archive)}
 if(c.pending||c.restart_required){const retry=el('button','Повторить синхронизацию');retry.type='button';retry.onclick=()=>run(async()=>{if(retry.disabled||!current()||!confirm('Повторить синхронизацию камеры? При перезапуске Frigate видеопотоки и запись временно прервутся.'))return;retry.disabled=true;try{const result=await api('cameras/apply',{id:c.id,revision:c.revision});if(current()){await cameraList();cameraSyncStatus(result,who)}}finally{retry.disabled=false}});tile.append(retry)}
 tile.append(details);return tile;
}
async function cameraList(explicitRefresh=false){
 if(!isAdmin())return;const who=activeUser,epoch=++cameraListEpoch,box=$('cameraRegistry'),status=$('cameraManagerStatus');
 const checkCreate=explicitRefresh===true&&cameraCreateGuard==='refresh';box.replaceChildren();status.textContent='Загрузка…';
 try{const d=await api('cameras');if(who!==activeUser||!isAdmin()||epoch!==cameraListEpoch)return;
 if(!Array.isArray(d?.cameras))throw new Error('Сервер не подтвердил список камер.');
 if(cameraDiscoveryView?.who===who)cameraDiscoveryView.refresh(d.cameras);
 for(const c of d.cameras)box.append(cameraRegistryCard(c,who,d.ptz_control_enabled===true));
 if(checkCreate&&cameraCreateGuard==='refresh')cameraCreateGuard='verify';
 status.textContent='Камер в реестре: '+d.cameras.length+(cameraCreateGuard==='refresh'?' · '+cameraCreateUnknown:cameraCreateGuard==='verify'?' · '+cameraCreateChecked:'');
 return d.cameras;
 }catch(e){if(who===activeUser&&isAdmin()&&epoch===cameraListEpoch)status.textContent=e.message}
}
$('cameraEditForm').onsubmit=async e=>{e.preventDefault();if(!isAdmin())return;const who=activeUser,b=$('cameraSave');if(b.disabled)return;if(cameraCredentialChoiceNeeded()){$('cameraEditStatus').textContent=cameraCredentialChoiceMessage;return}
 const creating=!cameraEditing;if(creating&&(cameraCreateInFlight||cameraCreateGuard)){$('cameraEditStatus').textContent=cameraCreateUnknown;return}
 let createSent=false,createConfirmed=false;if(cameraVerifyRequest)resetCameraVerify();b.disabled=true;$('cameraEditStatus').textContent='Сохранение и синхронизация камеры…';try{
 const body={id:cameraEditing?.id||'',revision:cameraEditing?.revision||0,name:$('camName').value,mac:$('camMac').value.trim(),address:$('camAddress').value,port:Number($('camPort').value),main_path:$('camMain').value,sub_path:$('camSub').value,enabled:$('camEnabled').checked,mode:$('camMode').value,days:Number($('camDays').value),transport:$('camTransport').value,detect_objects:$('camDetect').checked};
 if(cameraEditing&&body.mac&&body.address!==cameraEditing.address&&body.mac===cameraEditing.mac&&!confirm('Подтвердите MAC камеры на новом IP. Сохранить эту привязку?'))return;
 if(cameraEditing&&(body.address!==cameraEditing.address||body.port!==cameraEditing.port)&&(body.main_path==='stored:'||body.sub_path==='stored:'))throw new Error('При смене адреса или порта заново введите пути потоков.');
 if(cameraEditing&&(body.address!==cameraEditing.address||body.port!==cameraEditing.port||body.transport!==cameraEditing.transport)&&!$('camChangeSecret').checked)throw new Error('При смене адреса, порта или транспорта явно задайте учётные данные камеры.');
 if($('camChangeSecret').checked){body.username=$('camUsername').value;body.password=$('camPassword').value}
 if(creating){cameraCreateInFlight=true;createSent=true}
 const result=await api('cameras',body);
 if(creating){if(typeof result?.id!=='string'||!result.id)throw new Error('Сервер не подтвердил ID новой камеры.');createConfirmed=true}
 if(who!==activeUser||!isAdmin())return;$('cameraEditDialog').close();await cameraList();cameraSyncStatus(result,who);
 }catch(err){
  // 401/403 may occur after the local commit if access is revoked during sync.
  if(createSent&&!createConfirmed&&![400,422].includes(err.httpStatus)){
   cameraCreateGuard='refresh';if(who===activeUser&&isAdmin()){$('cameraEditDialog').close();$('cameraManagerStatus').textContent=cameraCreateUnknown}
  }else if(who===activeUser&&isAdmin())$('cameraEditStatus').textContent=err.message;
 }finally{if(createSent)cameraCreateInFlight=false;b.disabled=false;$('camUsername').value='';$('camPassword').value=''}
};
function cameraDiscoveryMac(value){
 const mac=typeof value==='string'?value.replaceAll('-',':').toLowerCase():'';
 return /^[0-9a-f]{2}(:[0-9a-f]{2}){5}$/.test(mac)&&!(parseInt(mac.slice(0,2),16)&1)&&mac!=='00:00:00:00:00:00'?mac:'';
}
function cameraDiscoveryPorts(item,key){return Array.isArray(item[key])?item[key].filter(p=>Number.isInteger(p)&&p>0&&p<=65535):[]}
function cameraDiscoveryLabel(item){
 const ways=[];
 if(item.sadp||item.protocol==='sadp'){const kind={ipc:'IP-камера',recorder:'Видеорегистратор',intercom_or_access:'Домофон / СКУД',unknown:'Тип не определён'}[item.device_kind]||'Тип не определён';ways.push(['SADP',item.vendor,item.model,kind].filter(Boolean).join(' · '));if(item.sdk_port)ways.push('SDK '+item.sdk_port);if(item.sadp_http_port)ways.push('HTTP '+item.sadp_http_port);if(item.device_kind==='recorder')ways.push('Каналы: '+(Number(item.analog_channels||0)+Number(item.digital_channels||0)))}
 if(['Hikvision','ONVIF','RTSP'].includes(item.driver_hint))ways.push('Рекомендуемый драйвер · '+item.driver_hint);
 if(item.mac)ways.push('MAC '+item.mac);
 if(item.protocol==='onvif')ways.push('ONVIF '+(item.onvif_port||'порт не определён'));
 if(item.protocol==='ssdp'||item.ssdp)ways.push('SSDP · HTTP '+(item.http_port||'порт неизвестен'));
 if(item.protocol==='mdns'||item.mdns)ways.push('mDNS · объявление RTSP');
 for(const [key,label] of [['rtsp_ports','Ответ RTSP'],['rtsp_open_ports','Открытый порт RTSP'],['mjpeg_ports','HTTP multipart (возможный MJPEG)'],['http_camera_ports','HTTP-признаки камеры'],['rtmp_open_ports','Открытый порт RTMP'],['vendor_open_ports','Фирменные порты (кандидат)']]){const ports=cameraDiscoveryPorts(item,key);if(ports.length)ways.push(label+' '+ports.join(', '))}
 return (ways.join(' · ')||'Способ обнаружения неизвестен')+' · видео не проверено';
}
function cameraDiscoveryDefaults(item){
 const rtsp=cameraDiscoveryPorts(item,'rtsp_ports'),open=cameraDiscoveryPorts(item,'rtsp_open_ports'),mjpeg=cameraDiscoveryPorts(item,'mjpeg_ports');
 if(rtsp.length)return {transport:'rtsp_tcp',port:rtsp[0],path:''};
 if(mjpeg.length)return {transport:'http_mjpeg',port:mjpeg[0],path:'/'};
 if(open.length)return {transport:'rtsp_tcp',port:open[0],path:''};
 return null;
}
function cameraDiscoveryGroups(d){
 const rows=Array.isArray(d.devices)?d.devices:[],streams=Array.isArray(d.stream_candidates)?d.stream_candidates:[],other=Array.isArray(d.other_hosts)?d.other_hosts:[];
 const cameras=[],possible=[...streams],unknown=[...other];
 for(const row of rows){if(row.classification==='other'||row.device_kind==='intercom_or_access'||row.protocol==='lan_hint')unknown.push(row);else if(row.classification==='stream_candidate'||(!row.classification&&['rtsp','mjpeg','http_camera','mdns'].includes(row.protocol)))possible.push(row);else cameras.push(row)}
 return [cameras,possible,unknown];
}
function cameraDiscoveryRegistration(item,registry){
 const rows=Array.isArray(registry)?registry.filter(c=>c.address===item.address):Array.isArray(item.registered_cameras)?item.registered_cameras:[];
 const state=Array.isArray(registry)||item.registry_status?rows.some(c=>!c.archived)?'added':rows.length?'archived':'new':'unknown';
 return {state,rows};
}
function cameraDiscoveryRegistryLabel(reg){
 return reg.state==='added'?'✓ Уже добавлено · '+reg.rows.filter(c=>!c.archived).length+' в реестре':reg.state==='archived'?'В архиве · '+reg.rows.length:reg.state==='new'?'Новое устройство':'Статус реестра неизвестен';
}
$('onvifDiscover').onclick=()=>run(async()=>{
 if(!isAdmin())return;const who=activeUser,b=$('onvifDiscover'),box=$('onvifDevices'),status=$('onvifStatus');if(b.disabled)return;
 b.disabled=true;cameraDiscoveryView=null;box.replaceChildren();status.textContent='Поиск камер: SADP, ONVIF, SSDP, mDNS, RTSP и HTTP…';
 try{const d=await api('cameras/discover',{});if(who!==activeUser||!isAdmin())return;
 const groups=cameraDiscoveryGroups(d),scan=d.lan_scan;let registry=null,selectedGroup=0;
 status.textContent='Камер и регистраторов: '+groups[0].length+' · возможных потоков: '+groups[1].length+' · других устройств: '+groups[2].length+' · видео не проверено'+(d.adapters?.sadp==='unavailable'?' · SADP недоступен':'')+(scan?.partial?' · поиск неполный':'');
 const tabs=el('div',undefined,'section-heading'),list=el('div',undefined,'grid'),buttons=[];
 const names=['Камеры и регистраторы','Возможные видеопотоки','Другие устройства'];
 const render=i=>{if(!isAdmin()||who!==activeUser)return;selectedGroup=i;buttons.forEach((b,j)=>b.setAttribute('aria-pressed',String(i===j)));list.replaceChildren();if(!groups[i].length)list.append(el('p','Нет устройств в этой категории.','subtle'));
 for(const item of groups[i]){const tile=el('div',undefined,'tile');tile.append(el('b',item.model?item.model+' · '+item.address:item.address),el('small',item.source==='arp_cache'?'MAC '+item.mac+' · таблица соседей, тип и связь не подтверждены':cameraDiscoveryLabel(item)));
 const reg=cameraDiscoveryRegistration(item,registry);const observedMac=cameraDiscoveryMac(item.mac);
 const label=el('p',cameraDiscoveryRegistryLabel(reg),reg.state==='added'?'subtle':'');label.setAttribute('role','status');if(reg.state==='added'){label.style.color='var(--success, #21844a)';label.style.fontWeight='600'}tile.append(label);
 for(const match of reg.rows){const edit=el('button',(match.archived?'Восстановить / изменить: ':'Изменить: ')+match.name+' :'+match.port+(match.enabled?'':' · отключена'));edit.type='button';edit.onclick=()=>run(async()=>{if(!isAdmin()||who!==activeUser)return;const fresh=await api('cameras');if(!isAdmin()||who!==activeUser)return;const c=(fresh.cameras||[]).find(c=>c.id===match.id&&c.address===item.address);if(!c){registry=fresh.cameras||[];render(i);return}cameraEdit(c);if(observedMac&&!c.mac&&confirm('Сохранить обнаруженный MAC как подсказку для этой камеры? Проверьте соответствие.'))$('camMac').value=observedMac});tile.append(edit)}
 const moved=(Array.isArray(item.possible_address_changes)?item.possible_address_changes:[]).filter(m=>m.address!==item.address&&(!Array.isArray(registry)||registry.some(c=>c.id===m.id&&c.address===m.address&&c.mac===m.mac)));
 for(const m of moved){const hint=el('button','Возможная смена IP: '+m.name);hint.type='button';hint.onclick=()=>run(async()=>{if(!isAdmin()||who!==activeUser)return;const fresh=await api('cameras');if(!isAdmin()||who!==activeUser)return;const c=(fresh.cameras||[]).find(c=>c.id===m.id&&c.address===m.address&&c.mac===m.mac);if(!c||!confirm('MAC совпадает, но это не подтверждение подлинности. Открыть настройки с новым адресом? Пути и учётные данные нужно ввести заново.'))return;cameraEdit(c);$('camAddress').value=item.address;$('camMain').value='';$('camSub').value='';$('camChangeSecret').checked=true;resetCameraVerify()});tile.append(hint)}
 const registered=reg.state==='added'||reg.state==='archived',multi=item.device_kind!=='ipc';
 const add=el('button',registered?'Добавить другой канал / поток':i===0?'Добавить':'Добавить вручную');add.type='button';add.onclick=()=>{if(!isAdmin()||who!==activeUser)return;if(registered&&!confirm('Этот IP уже есть в реестре. Добавить отдельный канал или другой поток?'))return;cameraEdit(null,item.address,item.onvif_port||item.sadp_http_port||80);if(item.model)$('camName').value=item.model;if(observedMac)$('camMac').value=observedMac;
 const preset=i!==2?cameraDiscoveryDefaults(item):null;if(preset){$('camTransport').value=preset.transport;$('camPort').value=preset.port;$('camMain').value=preset.path;resetCameraVerify()}
 if(item.sadp&&item.device_kind==='ipc'&&preset?.transport==='rtsp_tcp'){$('camMain').value='/Streaming/Channels/101';$('camSub').value='/Streaming/Channels/102';}
 if(item.protocol!=='onvif')$('camAutoStatus').textContent=item.device_kind==='recorder'?'Регистратор: выберите нужный канал и укажите его путь потока вручную.':'ONVIF не обнаружен. Проверьте транспорт, путь и учётные данные. Предложенные пути не подтверждены.';
 };list.append(tile);if(!registered||multi)tile.append(add)}
 };
 names.forEach((name,i)=>{const button=el('button',name+' ('+groups[i].length+')');button.type='button';button.onclick=()=>render(i);buttons.push(button);tabs.append(button)});
 box.append(tabs,list);cameraDiscoveryView={who,refresh:rows=>{registry=rows;render(selectedGroup)}};render(0);
 // Read-only registry refresh supports older Core releases and any save during scan.
 await cameraList();
 }catch(e){if(who===activeUser&&isAdmin())status.textContent=e.message}finally{b.disabled=false}
});

let cameraFrameId=null,cameraFrameEpoch=0;
function clearCameraFrame(){cameraFrameEpoch++;cameraFrameId=null;const image=$('cameraFrameImage');image.removeAttribute('src');image.hidden=true;$('cameraFrameRefresh').disabled=false;}
function openCameraFrame(id){if(!isAdmin()||!/^[a-zA-Z0-9_-]{1,128}$/.test(id))return;clearCameraFrame();cameraFrameId=id;$('cameraFrameTitle').textContent=id;$('cameraFrameDialog').showModal();refreshCameraFrame();}
function refreshCameraFrame(){if(!isAdmin()||!cameraFrameId||!$('cameraFrameDialog').open)return;const epoch=++cameraFrameEpoch,who=activeUser,image=$('cameraFrameImage'),button=$('cameraFrameRefresh'),status=$('cameraFrameStatus');button.disabled=true;image.hidden=true;image.removeAttribute('src');status.textContent='Получение кадра…';image.onload=()=>{if(epoch!==cameraFrameEpoch||who!==activeUser)return;image.hidden=false;button.disabled=false;status.textContent='Последний доступный кадр · '+new Date().toLocaleTimeString('ru-RU')};image.onerror=()=>{if(epoch!==cameraFrameEpoch||who!==activeUser)return;button.disabled=false;image.hidden=true;status.textContent='Кадр недоступен. Проверьте подключение камеры.'};image.src='/api/frigate/cameras/'+encodeURIComponent(cameraFrameId)+'/frame?t='+Date.now();}
$('cameraFrameClose').onclick=()=>$('cameraFrameDialog').close();$('cameraFrameDialog').addEventListener('close',clearCameraFrame);$('cameraFrameRefresh').onclick=refreshCameraFrame;
