package org.tuyaserver.mobile;

import android.app.AlertDialog;
import android.media.MediaDataSource;
import android.media.MediaPlayer;
import android.net.Uri;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.WindowManager;
import android.widget.*;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.concurrent.Future;
import org.json.*;

/** Admin-only video dialog. HTTPS live uses the native fragmented MP4 player;
 *  Noise v1 supports bounded MP4 live bursts and archive files, never an insecure fallback.
 *  Archive bytes live only in a bounded in-memory MediaDataSource. */
final class CameraVideo {
 private final MainActivity a;
 private final Api client;
 private final String auth,id;
 private final int generation;
 private final boolean live,sub;
 boolean eventsOnOpen;
 private boolean archiveLoaded;
 private ArchiveTimeline timeline;
 private long[] starts=new long[0],ends=new long[0];
 private long selectedSecond;
 private final AlertDialog dialog;
 private final SurfaceView surface;
 private final TextView info;
 private final LinearLayout panel;
 private final Button toggle,sound;
 private boolean muted;
 private final ArrayList<Clip> clips=new ArrayList<>();
 private MediaPlayer player;
 private BytesSource source;
 private Future<?> pending,ahead;
 private final VideoWindow window=new VideoWindow();
 private boolean waitingNext,resumeArchive,restorePaused;
 private long liveStarted;

 private final Runnable reconnect=()->openLive();
 private boolean closed,ready,surfaceReady,playingRequested;
 private int epoch,index=-1;
 private long dayStart=0,dayEnd=0;
 private int offsetMs;
 private final Runnable progressTick=this::updateProgress;
 private AlertDialog secondary;
 private static final class Clip {
  final long file,start,end;
  Clip(long f,long s,long e){file=f;start=s;end=e;}
 }
 private static final class BytesSource extends MediaDataSource {
  private byte[] data;
  BytesSource(byte[] b){data=b;}
  @Override public synchronized int readAt(long position,byte[] buffer,int offset,int size)throws IOException {
   if(data==null)throw new IOException("Closed");
   if(position<0||offset<0||size<0||offset>buffer.length-size)throw new IOException("Invalid range");
   if(size==0)return 0;if(position>=data.length)return -1;
   int n=(int)Math.min((long)size,data.length-position);
   System.arraycopy(data,(int)position,buffer,offset,n);return n;
  }
  @Override public synchronized long getSize(){return data==null?0:data.length;}
  @Override public synchronized void close(){if(data!=null){java.util.Arrays.fill(data,(byte)0);data=null;}}
 }
 CameraVideo(MainActivity activity,String camera,String title,boolean isLive,boolean useSub){
  a=activity;client=a.api;auth=a.token;generation=a.generation;id=camera;live=isLive;sub=useSub;
  panel=a.vertical();panel.setPadding(a.dp(16),a.dp(10),a.dp(16),a.dp(10));
  info=a.text(live?"Подключение к видеопотоку…":"Выберите период архива",14,MainActivity.MUTED);panel.addView(info);
  surface=new SurfaceView(a);panel.addView(surface,new LinearLayout.LayoutParams(-1,a.dp(220)));
  surface.getHolder().addCallback(new SurfaceHolder.Callback(){
   @Override public void surfaceCreated(SurfaceHolder h){surfaceReady=true;if(current()&&player==null){
    if(live)openLive();
    else if(resumeArchive&&archiveLoaded){resumeArchive=false;seekAt(selectedSecond);if(restorePaused)playingRequested=false;restorePaused=false;}
   }}
   @Override public void surfaceChanged(SurfaceHolder h,int format,int width,int height){}
   @Override public void surfaceDestroyed(SurfaceHolder h){surfaceReady=false;
   if(!live){
    // Listing the archive does not require the display surface.
    if(!archiveLoaded)return;
    restorePaused=!playingRequested&&ready&&index>=0;
    resumeArchive=(playingRequested||restorePaused)&&index>=0;
    if(resumeArchive)selectedSecond=playhead();
   }
   cancelMedia();}
  });
  toggle=a.button(live?"Остановить эфир":"Пауза / продолжить",()->{if(current()&&ready&&player!=null){try{if(player.isPlaying()){if(live){cancelMedia();info.setText("Поток остановлен. Нажмите «Переподключить».");}else{player.pause();playingRequested=false;}}else{player.start();playingRequested=true;a.handler.removeCallbacks(progressTick);a.handler.post(progressTick);}}catch(IllegalStateException ignored){}}});
  panel.addView(toggle);
  sound=a.button("Выключить звук",this::toggleSound);
  sound.setVisibility(android.view.View.GONE);
  panel.addView(sound);
  LinearLayout navigation=new LinearLayout(a);
  navigation.addView(a.button(live?"Архив":"Онлайн",()->a.openCameraVideo(id,title,!live,false)),new LinearLayout.LayoutParams(0,-2,1));
  if(live&&hasSub())navigation.addView(a.button(sub?"HD":"SD",()->a.openCameraVideo(id,title,true,!sub)),new LinearLayout.LayoutParams(0,-2,1));
  navigation.addView(a.button("⛶",()->{android.view.ViewGroup.LayoutParams lp=surface.getLayoutParams();lp.height=lp.height==a.dp(220)?Math.max(a.dp(220),a.getResources().getDisplayMetrics().heightPixels/2):a.dp(220);surface.setLayoutParams(lp);}),new LinearLayout.LayoutParams(0,-2,1));
  panel.addView(navigation);
  if(live)panel.addView(a.button("Переподключить",this::openLive));
  else{
   LinearLayout times=new LinearLayout(a);
   timeline=new ArchiveTimeline(a,this::seekAt);panel.addView(timeline,new LinearLayout.LayoutParams(-1,a.dp(86)));
   for(int minutes:new int[]{5,60,360,1440})times.addView(a.button(minutes<60?minutes+" мин":minutes/60+" ч",()->timeline.zoom(minutes)),new LinearLayout.LayoutParams(0,-2,1));
   panel.addView(times);
   panel.addView(a.button("Выбрать дату",this::chooseDay));
   panel.addView(a.button("Перейти ко времени",this::chooseTime));
   captionTime();
   panel.addView(a.button("Воспроизвести выбранное время",()->seekAt(selectedSecond)));
   LinearLayout steps=new LinearLayout(a);
   steps.addView(a.button("− 10 с",()->seekAt(playhead()-10)),new LinearLayout.LayoutParams(0,-2,1));
   steps.addView(a.button("+ 10 с",()->seekAt(playhead()+10)),new LinearLayout.LayoutParams(0,-2,1));
   panel.addView(steps);
   if(android.os.Build.VERSION.SDK_INT>=29){
    exportStatus=a.text("Сохранить от текущей позиции в «Загрузки» · до 4 МБ",12,MainActivity.TEXT);
    panel.addView(exportStatus);
    LinearLayout bar=new LinearLayout(a);
    for(int seconds:new int[]{5,10,30})bar.addView(a.button("MP4 · "+seconds+" с",()->saveClip(seconds)),new LinearLayout.LayoutParams(0,-2,1));
    panel.addView(bar);
    cancelExport=a.button("Отменить сохранение",this::cancelSave);
    cancelExport.setVisibility(android.view.View.GONE);panel.addView(cancelExport);
   }
   panel.addView(a.button("Следующая запись",()->{int next=index>=0?index+1:ArchiveRange.next(starts,selectedSecond);if(next>=0&&next<clips.size())openClip(next,false);else info.setText("Следующих записей нет");}));
   panel.addView(a.button("События объектов",this::showEvents));
   panel.addView(a.button("Обновить архив",this::loadArchive));
  }
  ScrollView scroll=new ScrollView(a);scroll.addView(panel);
  dialog=new AlertDialog.Builder(a).setView(scroll).setNegativeButton("Закрыть",null).create();
  dialog.setOnDismissListener(x->close());
 }
 void show(){a.cameraDialog=dialog;dialog.show();dialog.getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);dialog.getWindow().setLayout(-1,-1);if(!live){setToday();loadArchive();}else if(surfaceReady&&player==null)openLive();}
 private boolean hasSub(){for(int i=0;i<a.arr(a.extra,"cameras").length();i++){JSONObject row=a.arr(a.extra,"cameras").optJSONObject(i);if(row!=null&&id.equals(row.optString("id")))return row.optBoolean("has_substream");}return sub;}
 private void setToday(){java.util.Calendar d=java.util.Calendar.getInstance();d.set(java.util.Calendar.HOUR_OF_DAY,0);d.set(java.util.Calendar.MINUTE,0);d.set(java.util.Calendar.SECOND,0);d.set(java.util.Calendar.MILLISECOND,0);dayStart=d.getTimeInMillis()/1000L;d.add(java.util.Calendar.DAY_OF_MONTH,1);dayEnd=d.getTimeInMillis()/1000L;}
 private long playhead(){if(index>=0&&ready&&player!=null){try{return clips.get(index).start+player.getCurrentPosition()/1000L;}catch(IllegalStateException ignored){}}return selectedSecond;}
 private void seekAt(long second){if(!current()||live||!archiveLoaded)return;selectedSecond=second;timeline.cursor(second);int pos=ArchiveRange.containing(starts,ends,second);if(pos<0){cancelMedia();index=-1;info.setText("В выбранное время записи нет. Выберите синюю область или следующую запись.");return;}openClip(pos,false,(int)Math.min(120000L,(second-clips.get(pos).start)*1000L));}
 private boolean current(){return !closed&&a.videoPreview==this&&a.cameraDialog==dialog&&dialog.isShowing()&&a.visible&&a.canViewVideo(id)&&a.generation==generation&&client==a.api&&auth.equals(a.token);}
 private void cancelMedia(){
  a.handler.removeCallbacks(reconnect);
  waitingNext=false;window.clear();
  if(ahead!=null){ahead.cancel(true);ahead=null;}
  epoch++;if(pending!=null){pending.cancel(true);pending=null;}
  sound.setVisibility(android.view.View.GONE);
  ready=false;playingRequested=false;a.handler.removeCallbacks(progressTick);
  if(player!=null){player.setOnInfoListener(null);player.setOnPreparedListener(null);player.setOnCompletionListener(null);player.setOnErrorListener(null);player.release();player=null;}
  if(source!=null){source.close();source=null;}
  toggle.setEnabled(false);
 }
 private void fail(Exception e,int request){
  if(!current()||request!=epoch)return;
  pending=null;
  if(e instanceof Api.Failure){int code=((Api.Failure)e).status;if(code==401){close();a.entryScreen("Сессия истекла. Разблокируйте вход.");return;}if(code==403){close();return;}if(code==413){info.setText("Фрагмент слишком большой. Выберите короткий клип.");return;}if(code==404){info.setText("Запись недоступна или требуется новый Core.");return;}}
  info.setText("Видео недоступно. Проверьте соединение и кодек.");
 }
 private void toggleSound(){
  if(!current()||!ready||player==null)return;
  muted=!muted;
  applySound(player);
 }
 private void applySound(MediaPlayer m){
  try{
   float volume=muted?0f:1f;
   m.setVolume(volume,volume);
   sound.setText(muted?"Включить звук":"Выключить звук");
   sound.setVisibility(android.view.View.VISIBLE);
  }catch(IllegalStateException unavailable){sound.setVisibility(android.view.View.GONE);}
 }
 private void detectSound(MediaPlayer m){
  sound.setVisibility(android.view.View.GONE);
  try{
   for(MediaPlayer.TrackInfo track:m.getTrackInfo()){
    if(track.getTrackType()==MediaPlayer.TrackInfo.MEDIA_TRACK_TYPE_AUDIO){
     applySound(m);return;
    }
   }
  }catch(RuntimeException unavailable){
   // Track metadata is optional. Keep video playing on devices without it.
  }
 }
 private MediaPlayer prepare(int request){
  MediaPlayer p=new MediaPlayer();player=p;ready=false;toggle.setEnabled(false);
  p.setDisplay(surface.getHolder());p.setVolume(0,0);
  // Some fragmented streams announce their audio track only after preparation.
  p.setOnInfoListener((m,what,extra)->{
   if(what==MediaPlayer.MEDIA_INFO_METADATA_UPDATE&&ready&&current()&&epoch==request&&player==m)detectSound(m);
   return false;
  });
  p.setOnPreparedListener(m->{if(!current()||epoch!=request||player!=m)return;ready=true;detectSound(m);toggle.setEnabled(true);info.setText(live?(client.noise==null?"Онлайн · HTTPS":"Онлайн · Noise · фрагменты"):"Архив · "+label(clips.get(index)));if(!live){int duration=Math.max(0,m.getDuration());if(offsetMs>0)m.seekTo(Math.min(offsetMs,Math.max(0,duration-1)));a.handler.removeCallbacks(progressTick);a.handler.post(progressTick);}if(playingRequested)m.start();if(playingRequested||!live)prefetch(request);});
  p.setOnCompletionListener(m->{if(!current()||epoch!=request||player!=m)return;if(!playingRequested)return;
   if(live&&client.noise==null){cancelMedia();if(android.os.SystemClock.elapsedRealtime()-liveStarted<5000){info.setText("Поток прерван. Нажмите «Переподключить».");return;}info.setText("Обновление эфира…");a.handler.postDelayed(reconnect,500);return;}
   if(!live&&index+1>=clips.size()){playingRequested=false;a.handler.removeCallbacks(progressTick);info.setText("Конец доступных записей");return;}
   if(!live&&ArchiveRange.gap(clips.get(index).end,clips.get(index+1).start)){playingRequested=false;window.clear();if(ahead!=null){ahead.cancel(true);ahead=null;}a.handler.removeCallbacks(progressTick);info.setText("Перерыв в записи. Нажмите «Следующая запись».");return;}
   int target=live?0:index+1;
   if(window.expect(target)){waitingNext=true;toggle.setEnabled(false);info.setText("Загрузка продолжения…");advance();}
   else if(live)openLive();else openClip(target,false);
  });
  p.setOnErrorListener((m,what,extra)->{if(current()&&epoch==request&&player==m){cancelMedia();info.setText(live?"Прямой поток не воспроизводится этим устройством. Выберите другой поток или кадры.":"Не удалось воспроизвести MP4. Проверьте кодек или выберите другой фрагмент.");}return true;});
  return p;
 }
 private void prefetch(final int request){
  if(live&&client.noise==null||!live&&(index+1>=clips.size()||ArchiveRange.gap(clips.get(index).end,clips.get(index+1).start)))return;
  final int target=live?0:index+1;
  final long file=live?0:clips.get(target).file;
  window.begin(target);
  ahead=a.executor.submit(()->{
   try{
    byte[] bytes=live?client.liveClip(id,sub,auth):client.videoClip(id,file,0,auth);
    if(Thread.currentThread().isInterrupted()){VideoWindow.wipe(bytes);return;}
    a.handler.post(()->{
     if(!current()||request!=epoch){VideoWindow.wipe(bytes);return;}
     ahead=null;if(window.offer(target,bytes))advance();
    });
   }catch(Exception e){a.handler.post(()->{
    if(!current()||request!=epoch)return;
    ahead=null;window.clear();
    if(e instanceof Api.Failure&&(((Api.Failure)e).status==401||((Api.Failure)e).status==403)){fail(e,request);return;}
    if(waitingNext){waitingNext=false;if(live)openLive();else openClip(target,false);}
   });}
  });
 }
 private void advance(){
  byte[] bytes=window.take();if(bytes==null)return;
  cancelMedia();offsetMs=0;playingRequested=true;
  if(!live){index++;selectedSecond=clips.get(index).start;timeline.cursor(selectedSecond);}
  try{source=new BytesSource(bytes);MediaPlayer p=prepare(epoch);p.setDataSource(source);p.prepareAsync();}
  catch(Exception ex){cancelMedia();info.setText("Невозможно открыть следующий фрагмент.");}
 }
 private void chooseTime(){
  if(!current()||!archiveLoaded){info.setText("Дождитесь загрузки архива.");return;}
  java.util.Calendar clock=java.util.Calendar.getInstance();
  clock.setTimeInMillis(selectedSecond*1000L);
  android.app.TimePickerDialog picker=new android.app.TimePickerDialog(a,(view,hour,minute)->{
   if(!current()||clips.isEmpty())return;
   clock.set(java.util.Calendar.HOUR_OF_DAY,hour);clock.set(java.util.Calendar.MINUTE,minute);
   clock.set(java.util.Calendar.SECOND,0);clock.set(java.util.Calendar.MILLISECOND,0);
   long when=clock.getTimeInMillis()/1000L;
   if(when<dayStart||when>=dayEnd){info.setText("Выберите время внутри выбранной даты.");return;}
   seekAt(when);
  },clock.get(java.util.Calendar.HOUR_OF_DAY),clock.get(java.util.Calendar.MINUTE),true);
  secondary=picker;picker.setOnDismissListener(ignored->{if(secondary==picker)secondary=null;});picker.show();
 }
 private void updateProgress(){
  if(!current()||live||!ready||player==null||!playingRequested)return;
  try{selectedSecond=clips.get(index).start+player.getCurrentPosition()/1000L;timeline.cursor(selectedSecond);}catch(IllegalStateException ignored){return;}
  a.handler.postDelayed(progressTick,500);
 }
 private void openLive(){
  if(!current()||!surfaceReady)return;
  cancelMedia();liveStarted=android.os.SystemClock.elapsedRealtime();if(client.noise!=null){
   final int request=epoch;playingRequested=true;info.setText("Получение живого MP4 через Noise…");
   pending=a.executor.submit(()->{try{
    byte[] bytes=client.liveClip(id,sub,auth);
    if(Thread.currentThread().isInterrupted()){java.util.Arrays.fill(bytes,(byte)0);return;}
    a.handler.post(()->{if(!current()||epoch!=request){java.util.Arrays.fill(bytes,(byte)0);return;}pending=null;try{source=new BytesSource(bytes);MediaPlayer p=prepare(request);p.setDataSource(source);p.prepareAsync();}catch(Exception e){cancelMedia();info.setText("MP4 не поддерживается проигрывателем.");}});
   }catch(Exception e){a.handler.post(()->fail(e,request));}});
   return;
  }
  final int request=epoch;playingRequested=true;info.setText("Подключение к H.264 / fMP4…");
  // Exact server endpoint; bearer remains in a header. No token in URL.
  try{MediaPlayer p=prepare(request);java.util.Map<String,String> headers=new java.util.HashMap<>();headers.put("Authorization","Bearer "+auth);headers.put("android-allow-cross-domain-redirect","0");
   p.setDataSource(a,Uri.parse(client.base+"/api/v1/video/"+id+"/live?stream="+(sub?"sub":"main")+"&hevc=false"),headers);p.prepareAsync();
  }catch(Exception e){cancelMedia();info.setText("Не удалось открыть защищённый видеопоток.");}
 }
 private String label(Clip c){return android.text.format.DateFormat.format("dd.MM HH:mm:ss",c.start*1000L)+" — "+android.text.format.DateFormat.format("HH:mm:ss",c.end*1000L);}
 private void captionTime(){a.caption(panel,"Время записей отображается в часовом поясе телефона.");}
 private void chooseDay(){
  if(!current())return;
  java.util.Calendar d=java.util.Calendar.getInstance();
  if(dayStart>0)d.setTimeInMillis(dayStart*1000L);
  android.app.DatePickerDialog picker=new android.app.DatePickerDialog(a,(view,y,m,day)->{
   if(!current())return;
   java.util.Calendar date=java.util.Calendar.getInstance();date.clear();date.set(y,m,day,0,0,0);dayStart=date.getTimeInMillis()/1000L;date.add(java.util.Calendar.DAY_OF_MONTH,1);dayEnd=date.getTimeInMillis()/1000L;loadArchive();
  },d.get(java.util.Calendar.YEAR),d.get(java.util.Calendar.MONTH),d.get(java.util.Calendar.DAY_OF_MONTH));
  secondary=picker;picker.setOnDismissListener(ignored->{if(secondary==picker)secondary=null;});picker.getDatePicker().setMaxDate(System.currentTimeMillis());picker.show();
 }
 private long endTime(){return dayEnd>0?Math.min(dayEnd,System.currentTimeMillis()/1000L):System.currentTimeMillis()/1000L;}
 private long startTime(long end){return dayStart;}
 private void showEvents(){
  if(!current()||pending!=null)return;
  final int request=epoch;long end=endTime(),start=startTime(end);
  if(end<=start)return;
  info.setText("Загрузка событий объектов…");
  pending=a.executor.submit(()->{try{
   JSONObject result=client.get("/video/"+id+"/events?after="+start+"&before="+end,auth);
   JSONArray rows=result.getJSONArray("events");if(rows.length()>100)throw new IOException("Event limit");
   ArrayList<String> labels=new ArrayList<>();ArrayList<Long> times=new ArrayList<>();
   for(int i=0;i<rows.length();i++){JSONObject e=rows.optJSONObject(i);if(e==null)continue;double t=e.optDouble("start");String label=e.optString("label");if(!Double.isFinite(t)||t<start||t>=end||!label.matches("[a-zA-Z0-9_-]{1,64}"))continue;
    times.add((long)Math.floor(t));labels.add(android.text.format.DateFormat.format("dd.MM HH:mm:ss",(long)t*1000L)+" · "+label+(e.optBoolean("recording",true)?"":" · без записи"));}
   a.handler.post(()->{if(!current()||request!=epoch)return;pending=null;info.setText(labels.isEmpty()?"Событий объектов нет; движение проверяется отдельно.":"Событий объектов: "+labels.size());
    if(labels.isEmpty())return;AlertDialog eventDialog=new AlertDialog.Builder(a).setTitle("События объектов").setItems(labels.toArray(new String[0]),(d,i)->{if(!current()||request!=epoch)return;long t=times.get(i);for(int j=0;j<clips.size();j++)if(clips.get(j).start<=t&&clips.get(j).end>t){openClip(j,false,(int)Math.min(120000L,Math.max(0,t-clips.get(j).start)*1000L));return;}info.setText("Нет доступной записи для события.");}).setNegativeButton("Закрыть",null).create();secondary=eventDialog;eventDialog.setOnDismissListener(d->{if(secondary==eventDialog)secondary=null;});eventDialog.show();
   });
  }catch(Exception e){a.handler.post(()->fail(e,request));}});
 }
 private void loadArchive(){
  if(!current())return;cancelMedia();resumeArchive=false;restorePaused=false;clips.clear();index=-1;archiveLoaded=false;
  starts=ends=new long[0];timeline.setRanges(dayStart,dayEnd,starts,ends);selectedSecond=dayStart;
  final int request=epoch;long end=endTime(),start=startTime(end);if(end<=start){info.setText("В выбранном периоде пока нет записей.");return;}
  info.setText("Загрузка списка записей…");
  pending=a.executor.submit(()->{try{
   JSONArray rows=client.get("/video/"+id+"/recordings?after="+start+"&before="+end,auth).getJSONArray("segments");
   if(rows.length()>12000)throw new IOException("Archive limit");
   ArrayList<Clip> list=new ArrayList<>();
   for(int i=0;i<rows.length();i++){JSONObject row=rows.optJSONObject(i);if(row==null)continue;long f=row.optLong("file",-1);double s=row.optDouble("start"),e=row.optDouble("end");if(f>=946684800L&&Double.isFinite(s)&&Double.isFinite(e)&&e>s&&e-s<=120&&s<end&&e>start&&f==(long)Math.floor(s))list.add(new Clip(f,(long)Math.floor(s),(long)Math.ceil(e)));}
   list.sort(Comparator.comparingLong(c->c.start));
   a.handler.post(()->{if(!current()||epoch!=request)return;pending=null;clips.addAll(list);archiveLoaded=true;starts=new long[clips.size()];ends=new long[clips.size()];for(int i=0;i<clips.size();i++){starts[i]=clips.get(i).start;ends[i]=clips.get(i).end;}timeline.setRanges(dayStart,dayEnd,starts,ends);info.setText(clips.isEmpty()?"Записей нет":"Выберите время на шкале");if(eventsOnOpen){eventsOnOpen=false;showEvents();}else if(!clips.isEmpty()){selectedSecond=Math.max(dayStart,clips.get(0).start);if(dayEnd>System.currentTimeMillis()/1000L){Clip last=clips.get(clips.size()-1);long desired=Math.max(dayStart,last.end-60);selectedSecond=ArchiveRange.containing(starts,ends,desired)>=0?desired:Math.max(dayStart,last.start);}timeline.cursor(selectedSecond);if(surfaceReady)seekAt(selectedSecond);else resumeArchive=true;}});
  }catch(Exception e){a.handler.post(()->fail(e,request));}});
 }
 private void openClip(int chosen,boolean shortClip){openClip(chosen,shortClip,0);}
 private void openClip(int chosen,boolean shortClip,int offset){
  if(!current()||!surfaceReady||chosen<0||chosen>=clips.size())return;
  cancelMedia();offsetMs=offset;index=chosen;selectedSecond=clips.get(index).start+offset/1000L;timeline.cursor(selectedSecond);final int request=epoch;Clip clip=clips.get(index);playingRequested=true;info.setText("Получение MP4…");
  pending=a.executor.submit(()->{try{
   long after=shortClip?clip.start:clip.file,end=shortClip?Math.min(clip.end,clip.start+10):0;
   byte[] bytes=client.videoClip(id,after,end,auth);
   if(Thread.currentThread().isInterrupted()){java.util.Arrays.fill(bytes,(byte)0);return;}
   a.handler.post(()->{if(!current()||epoch!=request){java.util.Arrays.fill(bytes,(byte)0);return;}pending=null;try{source=new BytesSource(bytes);MediaPlayer p=prepare(request);p.setDataSource(source);p.prepareAsync();}catch(Exception e){cancelMedia();info.setText("MP4 не поддерживается проигрывателем.");}});
  }catch(Exception e){a.handler.post(()->fail(e,request));}});
 }
 private TextView exportStatus;
 private Button cancelExport;
 private Future<?> saving;
 private int saveGeneration;
 private java.util.concurrent.atomic.AtomicBoolean saveOpen;
 private void cancelSave(){
  if(saving==null)return;
  if(!saveOpen.compareAndSet(true,false))return;
  saveGeneration++;saving.cancel(true);saving=null;
  cancelExport.setVisibility(android.view.View.GONE);
  exportStatus.setText("Сохранение отменено");
 }
 private void saveClip(int seconds){
  if(android.os.Build.VERSION.SDK_INT<29||!current()||saving!=null||live)return;
  long from=playhead(),until=Math.min(Math.min(from+seconds,dayEnd),System.currentTimeMillis()/1000L);
  if(!archiveLoaded||until<=from||ArchiveRange.containing(starts,ends,from)<0){
   exportStatus.setText("Выберите время с записью");return;
  }
  if(!VideoWindow.covers(starts,ends,from,until)){
   exportStatus.setText("В выбранном интервале есть пропуск. Сократите длительность или измените начало.");return;
  }
  final int request=++saveGeneration;
  final java.util.concurrent.atomic.AtomicBoolean gate=new java.util.concurrent.atomic.AtomicBoolean(true);
  saveOpen=gate;
  String fileName="HomeAiServer-"+android.text.format.DateFormat.format("yyyyMMdd-HHmmss",from*1000L)+".mp4";
  exportStatus.setText("Сохранение "+fileName);cancelExport.setVisibility(android.view.View.VISIBLE);
  saving=a.executor.submit(()->{
   byte[] bytes=null;
   try{
    bytes=client.videoClip(id,from,until,auth);
    if(gate.get()&&!Thread.currentThread().isInterrupted())writeClip(fileName,bytes,request,gate);
   }catch(Exception e){
    finishSave(request,e instanceof Api.Failure&&((Api.Failure)e).status==413?"Фрагмент больше 4 МБ. Выберите меньшую длительность.":"Не удалось получить MP4. Проверьте доступ и время записи.");
   }finally{VideoWindow.wipe(bytes);}
  });
 }
 private void writeClip(String name,byte[] bytes,int request,java.util.concurrent.atomic.AtomicBoolean gate){
  android.content.ContentResolver resolver=a.getContentResolver();
  Uri pendingFile=null;
  try{
   android.content.ContentValues fields=new android.content.ContentValues();
   fields.put(android.provider.MediaStore.MediaColumns.DISPLAY_NAME,name);
   fields.put(android.provider.MediaStore.MediaColumns.MIME_TYPE,"video/mp4");
   fields.put(android.provider.MediaStore.MediaColumns.IS_PENDING,1);
   pendingFile=resolver.insert(android.provider.MediaStore.Downloads.EXTERNAL_CONTENT_URI,fields);
   if(pendingFile==null)throw new IOException();
   try(java.io.OutputStream out=resolver.openOutputStream(pendingFile,"w")){
    if(out==null)throw new IOException();
    out.write(bytes);
   }
   if(Thread.currentThread().isInterrupted()||!gate.compareAndSet(true,false))return;
   fields.clear();fields.put(android.provider.MediaStore.MediaColumns.IS_PENDING,0);
   if(resolver.update(pendingFile,fields,null,null)!=1)throw new IOException();
   pendingFile=null;
   finishSave(request,"Сохранено в «Загрузки» · "+name);
  }catch(Exception e){finishSave(request,"Не удалось записать MP4. Проверьте свободное место.");}
  finally{
   if(pendingFile!=null)try{resolver.delete(pendingFile,null,null);}catch(RuntimeException ignored){}
  }
 }
 private void finishSave(int request,String message){
  a.handler.post(()->{
   if(request!=saveGeneration||!current())return;
   saving=null;cancelExport.setVisibility(android.view.View.GONE);exportStatus.setText(message);
  });
 }
 void close(){if(closed)return;cancelSave();closed=true;if(secondary!=null){secondary.dismiss();secondary=null;}cancelMedia();if(a.videoPreview==this)a.videoPreview=null;if(a.cameraDialog==dialog)a.cameraDialog=null;if(dialog.isShowing())dialog.dismiss();}
}
