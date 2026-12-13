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
 private final AlertDialog dialog;
 private final SurfaceView surface;
 private final TextView info;
 private final LinearLayout panel;
 private final Button toggle;
 private final ArrayList<Clip> clips=new ArrayList<>();
 private MediaPlayer player;
 private BytesSource source;
 private Future<?> pending;
 private boolean closed,ready,surfaceReady,playingRequested;
 private int epoch,index=-1,windowHours=1;
 private long dayStart=0,dayEnd=0;
 private Spinner chooser;
 private SeekBar seek;
 private boolean seeking;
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
  surface=new SurfaceView(a);surface.setSecure(true);panel.addView(surface,new LinearLayout.LayoutParams(-1,a.dp(220)));
  surface.getHolder().addCallback(new SurfaceHolder.Callback(){
   @Override public void surfaceCreated(SurfaceHolder h){surfaceReady=true;if(current()&&live&&player==null)openLive();}
   @Override public void surfaceChanged(SurfaceHolder h,int format,int width,int height){}
   @Override public void surfaceDestroyed(SurfaceHolder h){surfaceReady=false;cancelMedia();}
  });
  toggle=a.button("Пауза / продолжить",()->{if(current()&&ready&&player!=null){try{if(player.isPlaying()){if(live){cancelMedia();info.setText("Поток остановлен. Нажмите «Переподключить».");}else{player.pause();playingRequested=false;}}else{player.start();playingRequested=true;}}catch(IllegalStateException ignored){}}});
  panel.addView(toggle);
  if(live)panel.addView(a.button("Переподключить",this::openLive));
  else{
   seek=new SeekBar(a);seek.setEnabled(false);seek.setContentDescription("Позиция записи");panel.addView(seek);
   seek.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener(){
    @Override public void onProgressChanged(SeekBar bar,int progress,boolean fromUser){}
    @Override public void onStartTrackingTouch(SeekBar bar){seeking=true;}
    @Override public void onStopTrackingTouch(SeekBar bar){seeking=false;if(current()&&ready&&player!=null){try{player.seekTo(bar.getProgress());}catch(IllegalStateException ignored){}}}
   });
   LinearLayout times=new LinearLayout(a);
   for(int hours:new int[]{1,6,24})times.addView(a.button(hours+" ч",()->{windowHours=hours;dayStart=dayEnd=0;loadArchive();}),new LinearLayout.LayoutParams(0,-2,1));
   panel.addView(times);
   panel.addView(a.button("Выбрать дату",this::chooseDay));
   captionTime();
   chooser=new Spinner(a);panel.addView(chooser);
   panel.addView(a.button("Воспроизвести",()->openClip(chooser.getSelectedItemPosition(),false)));
   panel.addView(a.button("Следующий фрагмент",()->openClip(index+1,false)));
   panel.addView(a.button("Короткий клип MP4",()->openClip(index>=0?index:chooser.getSelectedItemPosition(),true)));
   panel.addView(a.button("События объектов",this::showEvents));
   panel.addView(a.button("Обновить архив",this::loadArchive));
  }
  ScrollView scroll=new ScrollView(a);scroll.addView(panel);
  dialog=new AlertDialog.Builder(a).setTitle(title+(live?" · онлайн":" · архив")).setView(scroll).setNegativeButton("Закрыть",null).create();
  dialog.setOnDismissListener(x->close());
 }
 void show(){a.cameraDialog=dialog;dialog.show();dialog.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE|WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);if(!live)loadArchive();else if(surfaceReady&&player==null)openLive();}
 private boolean current(){return !closed&&a.videoPreview==this&&a.cameraDialog==dialog&&dialog.isShowing()&&a.visible&&a.admin()&&a.cameraPage()&&a.generation==generation&&client==a.api&&auth.equals(a.token);}
 private void cancelMedia(){
  epoch++;if(pending!=null){pending.cancel(true);pending=null;}
  ready=false;playingRequested=false;seeking=false;a.handler.removeCallbacks(progressTick);if(seek!=null){seek.setEnabled(false);seek.setProgress(0);}
  if(player!=null){player.setOnPreparedListener(null);player.setOnCompletionListener(null);player.setOnErrorListener(null);player.release();player=null;}
  if(source!=null){source.close();source=null;}
  toggle.setEnabled(false);
 }
 private void fail(Exception e,int request){
  if(!current()||request!=epoch)return;
  pending=null;
  if(e instanceof Api.Failure){int code=((Api.Failure)e).status;if(code==401){close();a.entryScreen("Сессия истекла. Разблокируйте вход.");return;}if(code==403){close();return;}if(code==413){info.setText("Фрагмент слишком большой. Выберите короткий клип.");return;}if(code==404){info.setText("Запись недоступна или требуется новый Core.");return;}}
  info.setText("Видео недоступно. Проверьте соединение и кодек.");
 }
 private MediaPlayer prepare(int request){
  MediaPlayer p=new MediaPlayer();player=p;ready=false;toggle.setEnabled(false);
  p.setDisplay(surface.getHolder());p.setVolume(0,0);
  p.setOnPreparedListener(m->{if(!current()||epoch!=request||player!=m)return;ready=true;toggle.setEnabled(true);info.setText(live?(client.noise==null?"Онлайн · HTTPS":"Онлайн · Noise · фрагменты"):"Архив · "+label(clips.get(index)));if(!live&&seek!=null){int duration=Math.max(0,m.getDuration());seek.setMax(duration);seek.setEnabled(duration>0);if(offsetMs>0)m.seekTo(Math.min(offsetMs,Math.max(0,duration-1)));a.handler.removeCallbacks(progressTick);a.handler.post(progressTick);}if(playingRequested)m.start();});
  p.setOnCompletionListener(m->{if(!current()||epoch!=request||player!=m)return;if(live&&client.noise!=null&&playingRequested)openLive();else if(!live&&index+1<clips.size()&&playingRequested)openClip(index+1,false);else{info.setText(live?"Сеанс потока завершён. Переподключите.":"Конец доступных записей");}});
  p.setOnErrorListener((m,what,extra)->{if(current()&&epoch==request&&player==m){cancelMedia();info.setText(live?"Прямой поток не воспроизводится этим устройством. Выберите другой поток или кадры.":"Не удалось воспроизвести MP4. Проверьте кодек или выберите другой фрагмент.");}return true;});
  return p;
 }
 private void updateProgress(){
  if(!current()||live||!ready||player==null||seek==null)return;
  try{if(!seeking)seek.setProgress(Math.max(0,player.getCurrentPosition()));}catch(IllegalStateException ignored){return;}
  a.handler.postDelayed(progressTick,500);
 }
 private void openLive(){
  if(!current()||!surfaceReady)return;
  cancelMedia();if(client.noise!=null){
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
 private long startTime(long end){return dayStart>0?dayStart:end-windowHours*3600L;}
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
  if(!current())return;cancelMedia();clips.clear();index=-1;
  chooser.setAdapter(new ArrayAdapter<String>(a,android.R.layout.simple_spinner_item,new String[0]));
  final int request=epoch;long end=endTime(),start=startTime(end);if(end<=start){info.setText("В выбранном периоде пока нет записей.");return;}
  info.setText("Загрузка списка записей…");
  pending=a.executor.submit(()->{try{
   JSONArray rows=client.get("/video/"+id+"/recordings?after="+start+"&before="+end,auth).getJSONArray("segments");
   if(rows.length()>12000)throw new IOException("Archive limit");
   ArrayList<Clip> list=new ArrayList<>();
   for(int i=0;i<rows.length();i++){JSONObject row=rows.optJSONObject(i);if(row==null)continue;long f=row.optLong("file",-1);double s=row.optDouble("start"),e=row.optDouble("end");if(f>=946684800L&&Double.isFinite(s)&&Double.isFinite(e)&&e>s&&e-s<=120&&s<end&&e>start&&f==(long)Math.floor(s))list.add(new Clip(f,(long)Math.floor(s),(long)Math.ceil(e)));}
   list.sort(Comparator.comparingLong(c->c.start));
   a.handler.post(()->{if(!current()||epoch!=request)return;pending=null;clips.addAll(list);ArrayList<String> labels=new ArrayList<>();for(Clip c:clips)labels.add(label(c));ArrayAdapter<String> adapter=new ArrayAdapter<>(a,android.R.layout.simple_spinner_item,labels);adapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);chooser.setAdapter(adapter);info.setText(clips.isEmpty()?"Записей нет":"Фрагментов: "+clips.size());});
  }catch(Exception e){a.handler.post(()->fail(e,request));}});
 }
 private void openClip(int chosen,boolean shortClip){openClip(chosen,shortClip,0);}
 private void openClip(int chosen,boolean shortClip,int offset){
  if(!current()||!surfaceReady||chosen<0||chosen>=clips.size())return;
  cancelMedia();offsetMs=offset;index=chosen;chooser.setSelection(index);final int request=epoch;Clip clip=clips.get(index);playingRequested=true;info.setText("Получение MP4…");
  pending=a.executor.submit(()->{try{
   long after=shortClip?clip.start:clip.file,end=shortClip?Math.min(clip.end,clip.start+10):0;
   byte[] bytes=client.videoClip(id,after,end,auth);
   if(Thread.currentThread().isInterrupted()){java.util.Arrays.fill(bytes,(byte)0);return;}
   a.handler.post(()->{if(!current()||epoch!=request){java.util.Arrays.fill(bytes,(byte)0);return;}pending=null;try{source=new BytesSource(bytes);MediaPlayer p=prepare(request);p.setDataSource(source);p.prepareAsync();}catch(Exception e){cancelMedia();info.setText("MP4 не поддерживается проигрывателем.");}});
  }catch(Exception e){a.handler.post(()->fail(e,request));}});
 }
 void close(){if(closed)return;closed=true;if(secondary!=null){secondary.dismiss();secondary=null;}cancelMedia();if(a.videoPreview==this)a.videoPreview=null;if(a.cameraDialog==dialog)a.cameraDialog=null;if(dialog.isShowing())dialog.dismiss();}
}
