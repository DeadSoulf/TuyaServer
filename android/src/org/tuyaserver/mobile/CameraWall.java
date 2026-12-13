package org.tuyaserver.mobile;

import android.app.AlertDialog;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Rect;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.*;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.concurrent.*;
import org.json.*;
import static org.tuyaserver.mobile.MainActivity.*;

/** The camera list shows snapshots. Only a deliberate tap opens a live feed. */
final class CameraWall {
 private final MainActivity a;
 private final ExecutorService worker=Executors.newSingleThreadExecutor();
 private final ArrayList<Tile> tiles=new ArrayList<>();
 private final Runnable scan=this::visibleTiles;
 private Future<?> task;
 private ScrollView viewport;
 private int epoch;
 private int displayedGeneration=-1;
 private Api displayedApi;
 private final java.util.HashMap<String,android.graphics.drawable.Drawable> prior=new java.util.HashMap<>();
 void resetForRender(){
  java.util.HashMap<String,android.graphics.drawable.Drawable> keep=new java.util.HashMap<>();
  if(active()&&a.generation==displayedGeneration&&a.api==displayedApi&&a.optionalError.isEmpty()&&a.extra!=null){
   for(Tile tile:tiles)if(tile.view.getDrawable()!=null&&tile.view.getGlobalVisibleRect(new Rect()))keep.put(tile.id,tile.view.getDrawable());
  }
  clear();prior.putAll(keep);
 }
 private boolean wide,ownsSecure;
 private static final class Tile {
  final String id;
  final ImageView view;
  final TextView mark;
  boolean requested;
  Tile(String id,ImageView view,TextView mark){this.id=id;this.view=view;this.mark=mark;}
 }
 CameraWall(MainActivity activity){a=activity;}
 private int dp(int n){return a.dp(n);}
 private LinearLayout.LayoutParams weight(){return new LinearLayout.LayoutParams(0,-2,1);}
 private TextView action(String title,String description,Runnable run){
  TextView v=a.text(title,14,GOLD);v.setGravity(Gravity.CENTER);v.setMinHeight(dp(48));v.setMinWidth(dp(48));
  v.setContentDescription(description);v.setFocusable(true);v.setOnClickListener(x->run.run());
  android.util.TypedValue value=new android.util.TypedValue();
  if(a.getTheme().resolveAttribute(android.R.attr.selectableItemBackground,value,true))v.setBackgroundResource(value.resourceId);
  return v;
 }
 private void layoutLabel(TextView v){
  v.setText(wide?"▦":"☰");v.setContentDescription(wide?"Показать сетку":"Показать крупно");
 }
 View toolbar(){
  LinearLayout row=new LinearLayout(a);row.setGravity(Gravity.CENTER_VERTICAL);
  TextView title=a.text("Камеры",23,TEXT);title.setTypeface(null,Typeface.BOLD);row.addView(title,weight());
  TextView layout=action("","",()->{});layoutLabel(layout);layout.setTextSize(22);
  layout.setOnClickListener(v->{wide=!wide;layoutLabel(layout);a.render();if(a.scroll!=null)a.scroll.post(()->a.scroll.scrollTo(0,0));});
  row.addView(layout);
  TextView refresh=action("↻","Обновить камеры",a::load);refresh.setTextSize(24);row.addView(refresh);
  TextView menu=action("⋮","Управление камерами",this::tools);menu.setTextSize(26);row.addView(menu);
  return row;
 }
 private boolean active(){return a.visible&&a.tab==CAMERAS&&a.admin()&&a.api!=null&&a.token!=null;}
 private void menu(String title,ArrayList<String> labels,ArrayList<Runnable> actions){
  if(!active())return;
  final int generation=a.generation;
  a.closeCameraDialog();
  AlertDialog dialog=new AlertDialog.Builder(a).setTitle(title).setItems(labels.toArray(new String[0]),(d,i)->{
   if(a.cameraDialog!=d||!active()||a.generation!=generation)return;
   a.closeCameraDialog();actions.get(i).run();
  }).setNegativeButton("Закрыть",null).create();
  a.cameraDialog=dialog;dialog.setOnDismissListener(d->{if(a.cameraDialog==dialog)a.cameraDialog=null;});
  dialog.show();
 }
 private void tools(){
  menu("Управление камерами",new ArrayList<>(Arrays.asList("Найти камеры в сети","Проверить новую камеру","Диагностика Frigate","Все разделы")),
   new ArrayList<Runnable>(Arrays.<Runnable>asList(a::onvifDiscover,a::cameraVerifyDraft,a::frigateCheck,a::showMenu)));
 }
 private void options(JSONObject row,JSONObject state,String id,String name){
  ArrayList<String> labels=new ArrayList<>();ArrayList<Runnable> actions=new ArrayList<>();
  if(row.optBoolean("enabled")){
   if(row.optBoolean("has_substream")){labels.add("Дополнительный поток");actions.add(()->a.openCameraVideo(id,name,true,true));}
   labels.add("Последний кадр");actions.add(()->a.cameraFrame(id,name));
   if(a.extra!=null&&a.extra.optBoolean("ptz_control_enabled")&&!row.optBoolean("pending")&&row.optString("transport").startsWith("rtsp_")){
    labels.add("Управление PTZ");actions.add(()->a.cameraPtz(row));
   }
  }
  labels.add("Сведения о камере");actions.add(()->details(row,state,name));
  labels.add("Проверить видеопотоки");actions.add(()->a.cameraVerifySaved(row));
  menu(name,labels,actions);
 }
 private void details(JSONObject row,JSONObject state,String name){
  String mode=row.optString("mode");
  JSONObject detection=state==null?null:state.optJSONObject("detection");
  String details="Запись · "+("continuous".equals(mode)?"постоянная":"motion".equals(mode)?"по движению":"выключена")
    +"\nЧастота кадров · "+(state==null||state.isNull("fps")?"—":state.optString("fps")+" FPS")
    +"\nДетекция · "+(detection==null||detection.isNull("enabled")?"нет данных":detection.optBoolean("enabled")?"включена":"выключена")
    +"\nЧастота детекции · "+(detection==null||detection.isNull("fps")?"—":detection.optString("fps")+" FPS")
    +"\nДетекция в настройках · "+(row.optBoolean("detect_objects")?"включена":"выключена")
    +(row.optBoolean("pending")?"\nЕсть неприменённые настройки":"");
  AlertDialog d=new AlertDialog.Builder(a).setTitle(name).setMessage(details).setPositiveButton("Закрыть",null).create();
  a.cameraDialog=d;d.setOnDismissListener(x->{if(a.cameraDialog==d)a.cameraDialog=null;});d.show();
 }
 void render(){
  if(a.extra==null){a.caption(a.content,"Загрузка камер…");return;}
  JSONArray rows=a.arr(a.extra,"cameras"),stats=a.arr(a.catalog,"cameras");
  java.util.HashMap<String,JSONObject> states=new java.util.HashMap<>();
  for(int i=0;i<stats.length();i++){JSONObject st=stats.optJSONObject(i);if(st!=null)states.put(st.optString("id"),st);}
  int width=a.getResources().getConfiguration().screenWidthDp;
  int cols=wide||width<340||a.getResources().getConfiguration().fontScale>1.35f?1:width>=720?3:2;
  java.util.HashMap<String,Integer> totals=new java.util.HashMap<>(),seen=new java.util.HashMap<>();
  for(int i=0;i<rows.length();i++){
   JSONObject row=rows.optJSONObject(i);if(row==null||row.optBoolean("archived"))continue;
   String key=row.optString("name","Камера");totals.put(key,totals.getOrDefault(key,0)+1);
  }
  int count=0;LinearLayout line=null;
  for(int i=0;i<rows.length();i++){
   JSONObject row=rows.optJSONObject(i);if(row==null||row.optBoolean("archived"))continue;
   String id=row.optString("id");if(!id.matches("cam_[0-9a-f]{32}"))continue;
   if(count%cols==0){line=new LinearLayout(a);line.setBaselineAligned(false);a.content.addView(line,new LinearLayout.LayoutParams(-1,-2));}
   LinearLayout.LayoutParams lp=weight();lp.bottomMargin=dp(10);if(count%cols!=0)lp.leftMargin=dp(8);
   String name=row.optString("name","Камера");
   int ordinal=seen.getOrDefault(name,0)+1;seen.put(name,ordinal);
   line.addView(tile(row,states.get(id),id,totals.get(name)>1?ordinal+" · "+name:name),lp);count++;
  }
  prior.clear();displayedGeneration=a.generation;displayedApi=a.api;
  if(count==0){a.caption(a.content,"Камер пока нет");a.content.addView(a.button("Найти камеры в сети",a::onvifDiscover));return;}
  while(count%cols!=0){LinearLayout.LayoutParams blank=weight();blank.leftMargin=dp(8);line.addView(new Space(a),blank);count++;}
  int flag=WindowManager.LayoutParams.FLAG_SECURE;
  ownsSecure=(a.getWindow().getAttributes().flags&flag)==0;
  if(ownsSecure)a.getWindow().addFlags(flag);
  viewport=a.scroll;viewport.setOnScrollChangeListener((v,x,y,ox,oy)->{a.handler.removeCallbacks(scan);a.handler.postDelayed(scan,120);});
  viewport.post(scan);
 }
 private View tile(JSONObject row,JSONObject state,String id,String name){
  boolean enabled=row.optBoolean("enabled");
  String status=state==null?"":state.optString("state");
  boolean online=enabled&&"receiving".equals(status);
  String note=!enabled?"Отключена":online?"В сети":"no_frames".equals(status)?"Нет видео":"Нет данных";
  LinearLayout card=a.vertical();card.setBackground(a.surface(false));card.setClipToOutline(true);
  FrameLayout frame=new FrameLayout(a){
   @Override protected void onMeasure(int w,int h){
    super.onMeasure(w,MeasureSpec.makeMeasureSpec(MeasureSpec.getSize(w)*9/16,MeasureSpec.EXACTLY));
   }
  };
  frame.setBackgroundColor(0xff10181e);
  ImageView image=new ImageView(a);image.setScaleType(ImageView.ScaleType.CENTER_CROP);image.setSaveEnabled(false);
  if(online)image.setImageDrawable(prior.remove(id));
  frame.addView(image,new FrameLayout.LayoutParams(-1,-1));
  TextView mark=a.text(enabled?"▶":"Ⅱ",17,TEXT);mark.setGravity(Gravity.CENTER);
  GradientDrawable circle=new GradientDrawable();circle.setShape(GradientDrawable.OVAL);circle.setColor(0x99000000);mark.setBackground(circle);
  frame.addView(mark,new FrameLayout.LayoutParams(dp(38),dp(38),Gravity.CENTER));
  if(enabled){frame.setFocusable(true);frame.setOnClickListener(v->a.openCameraVideo(id,name,true,false));}
  frame.setContentDescription(name+", "+note+(enabled?", открыть эфир":""));
  card.addView(frame,new LinearLayout.LayoutParams(-1,-2));
  LinearLayout title=new LinearLayout(a);title.setGravity(Gravity.CENTER_VERTICAL);title.setPadding(dp(10),dp(8),dp(8),0);
  TextView dot=a.text("●",11,online?0xff62d6a3:enabled?0xffeab771:MUTED);dot.setContentDescription(note);
  title.addView(dot);TextView text=a.text(name,14,TEXT);text.setSingleLine();text.setEllipsize(TextUtils.TruncateAt.END);text.setPadding(dp(6),0,0,0);title.addView(text,weight());card.addView(title);
  LinearLayout actions=new LinearLayout(a);actions.setGravity(Gravity.CENTER_VERTICAL);
  TextView archive=action("Архив","Архив · "+name,()->a.openCameraVideo(id,name,false,false));archive.setGravity(Gravity.START|Gravity.CENTER_VERTICAL);archive.setPadding(dp(10),0,0,0);
  actions.addView(archive,weight());
  TextView more=action("⋮","Параметры · "+name,()->options(row,state,id,name));more.setTextSize(24);actions.addView(more);card.addView(actions);
  if(enabled&&!"no_frames".equals(status))tiles.add(new Tile(id,image,mark));
  if(!online){mark.setText(note);mark.setTextSize(12);mark.setBackgroundColor(0xaa111113);mark.setLayoutParams(new FrameLayout.LayoutParams(-1,dp(32),Gravity.CENTER));}
  return card;
 }
 private void visibleTiles(){
  if(!active()||viewport==null)return;
  if(a.cameraDialog!=null){a.handler.postDelayed(scan,1000);return;}
  Rect bounds=new Rect();
  Tile next=null;
  for(Tile tile:tiles){
   if(!tile.view.getGlobalVisibleRect(bounds)){tile.view.setImageDrawable(null);tile.requested=false;continue;}
   if(next==null&&!tile.requested)next=tile;
  }
  if(task!=null||next==null)return;
  final Tile target=next;target.requested=true;
  final int request=epoch,g=a.generation;
  final String auth=a.token;final Api api=a.api;
  task=worker.submit(()->{
   Bitmap bmp=null;int code=0;byte[] bytes=null;
   try{
    bytes=api.cameraFrame(target.id,auth);
    if(!Thread.currentThread().isInterrupted()){
     BitmapFactory.Options opts=new BitmapFactory.Options();opts.inJustDecodeBounds=true;
     BitmapFactory.decodeByteArray(bytes,0,bytes.length,opts);
     if(opts.outWidth>0&&opts.outWidth<=4096&&opts.outHeight>0&&opts.outHeight<=2160){
      opts.inJustDecodeBounds=false;opts.inSampleSize=1;
      while(opts.outWidth/opts.inSampleSize>960||opts.outHeight/opts.inSampleSize>540)opts.inSampleSize*=2;
      bmp=BitmapFactory.decodeByteArray(bytes,0,bytes.length,opts);
     }
    }
   }catch(Api.Failure f){code=f.status;}catch(Exception ignored){}
   finally{if(bytes!=null)Arrays.fill(bytes,(byte)0);}
   final Bitmap result=bmp;final int status=code;
   a.handler.post(()->{
    if(request!=epoch||!active()||g!=a.generation||a.api!=api||!auth.equals(a.token)){
     if(result!=null)result.recycle();return;
    }
    task=null;
    if(status==401||status==403){
     clear();a.closeCameraDialog();a.entryScreen(status==401?"Сессия истекла.":"Доступ к камерам изменился.");return;
    }
    if(target.view.getGlobalVisibleRect(new Rect())){
     target.view.setImageBitmap(result);
     if(result==null){target.mark.setText("Эфир");target.mark.setTextSize(11);}
     else{target.mark.setText("▶");target.mark.setTextSize(17);}
    }else{if(result!=null)result.recycle();target.requested=false;}
    a.handler.post(scan);
   });
  });
 }
 void clear(){
  epoch++;a.handler.removeCallbacks(scan);
  if(task!=null){task.cancel(true);task=null;}
  if(viewport!=null){viewport.setOnScrollChangeListener(null);viewport=null;}
  for(Tile t:tiles)t.view.setImageDrawable(null);
  tiles.clear();prior.clear();displayedApi=null;displayedGeneration=-1;
  if(ownsSecure){a.getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SECURE);ownsSecure=false;}
 }
 void destroy(){clear();worker.shutdownNow();}
}
