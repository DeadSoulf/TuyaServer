package org.tuyaserver.mobile;

import android.app.AlertDialog;
import android.graphics.Rect;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.View;
import android.view.TextureView;
import android.view.WindowManager;
import android.widget.*;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.concurrent.*;
import org.json.*;
import static org.tuyaserver.mobile.MainActivity.*;

/** Camera dashboard: visible live tiles; archive and events are separate modes. */
final class CameraWall {
 private final MainActivity a;
 final ExecutorService streams=Executors.newFixedThreadPool(5);
 final ExecutorService frames=Executors.newFixedThreadPool(2);
 final ExecutorService focused=Executors.newSingleThreadExecutor();
 private final ArrayList<GridTile> liveTiles=new ArrayList<>();
 private int mode; // 0 live, 1 archive, 2 events
 private String signature;
 private boolean denied;
 private static final class GridTile {final View frame;final GridStream stream;final String id;GridTile(View f,GridStream s,String id){frame=f;stream=s;this.id=id;}}
 android.graphics.Bitmap copyFrame(String id){for(GridTile t:liveTiles)if(t.id.equals(id))return t.stream.copyFrame();return null;}
 void suspend(){for(GridTile t:liveTiles)t.stream.setWanted(false);}
 private void deny(){denied=true;suspend();a.closeCameraDialog();a.entryScreen("Доступ к камерам изменился. Выполните вход снова.");}
 private String signature(){
  StringBuilder b=new StringBuilder().append(mode).append(wide).append(a.generation).append(a.optionalError);
  JSONArray rows=a.arr(a.extra,"cameras"),stats=a.arr(a.catalog,"cameras");
  for(int i=0;i<rows.length();i++){JSONObject r=rows.optJSONObject(i);if(r==null)continue;for(String k:new String[]{"id","name","enabled","archived","has_substream","pending","restart_required","revision","mode","transport","detect_objects"})b.append(r.optString(k)).append('\u0001');}
  if(a.extra!=null)b.append(a.extra.optBoolean("ptz_control_enabled"));return b.toString();
 }
 boolean canKeep(){return active()&&signature!=null&&a.extra!=null&&a.optionalError.isEmpty()&&signature.equals(signature());}
 private final Runnable scan=this::visibleTiles;
 private ScrollView viewport;
 void resetForRender(){clear();}
 private boolean wide;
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
  TextView menu=action("⋮","Управление камерами",this::tools);menu.setTextSize(26);if(a.admin())row.addView(menu);
  return row;
 }
 private boolean active(){return a.visible&&a.tab==CAMERAS&&a.api!=null&&a.token!=null;}
 private void menu(String title,ArrayList<String> labels,ArrayList<Runnable> actions){
  if(!active())return;
  suspend();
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
  menu("Управление камерами",new ArrayList<>(Arrays.asList("Найти камеры в сети","Проверить новую камеру","Диагностика Frigate")),
   new ArrayList<Runnable>(Arrays.<Runnable>asList(a::onvifDiscover,a::cameraVerifyDraft,a::frigateCheck)));
 }
 private void options(JSONObject row,JSONObject state,String id,String name){
  ArrayList<String> labels=new ArrayList<>();ArrayList<Runnable> actions=new ArrayList<>();
  if(row.optBoolean("enabled")){
   if(row.optBoolean("has_substream")){labels.add("Дополнительный поток");actions.add(()->a.openCameraVideo(id,name,true,true));}
   labels.add("Последний кадр");actions.add(()->a.cameraFrame(id,name));
   if(LiveCameraDialog.supportsPtz(a,row)){
    labels.add("Управление PTZ");actions.add(()->a.cameraPtz(row));
   }
  }
  labels.add("Сведения о камере");actions.add(()->details(row,state,name));
  labels.add("Проверить видеопотоки");actions.add(()->a.cameraVerifySaved(row));
  if(a.admin()&&MainActivity.cameraSyncRetryable(row)){labels.add("Повторить синхронизацию");actions.add(()->a.cameraRetrySync(row));}
  menu(name,labels,actions);
 }
 private void details(JSONObject row,JSONObject state,String name){
  JSONArray latest=a.arr(a.catalog,"cameras");for(int i=0;i<latest.length();i++){JSONObject st=latest.optJSONObject(i);if(st!=null&&row.optString("id").equals(st.optString("id"))){state=st;break;}}
  String mode=row.optString("mode");
  JSONObject detection=state==null?null:state.optJSONObject("detection");
  String details="Запись · "+("continuous".equals(mode)?"постоянная":"motion".equals(mode)?"по движению":"выключена")
    +"\nЧастота кадров · "+(state==null||state.isNull("fps")?"—":state.optString("fps")+" FPS")
    +"\nДетекция · "+(detection==null||detection.isNull("enabled")?"нет данных":detection.optBoolean("enabled")?"включена":"выключена")
    +"\nЧастота детекции · "+(detection==null||detection.isNull("fps")?"—":detection.optString("fps")+" FPS")
    +"\nДетекция в настройках · "+(row.optBoolean("detect_objects")?"включена":"выключена")
    +(a.admin()&&MainActivity.cameraSyncIncomplete(row)?"\n"+MainActivity.cameraSyncState(row).message:"");
  AlertDialog d=new AlertDialog.Builder(a).setTitle(name).setMessage(details).setPositiveButton("Закрыть",null).create();
  a.cameraDialog=d;d.setOnDismissListener(x->{if(a.cameraDialog==d)a.cameraDialog=null;});d.show();
 }
 void render(){
  if(a.extra==null){a.caption(a.content,"Загрузка камер…");return;}
  signature=signature();denied=false;
  LinearLayout modes=new LinearLayout(a);
  String[] names={"Онлайн","Архив","События"};
  for(int i=0;i<names.length;i++){final int selected=i;Button b=a.button(names[i],()->{if(mode!=selected){mode=selected;a.render();if(a.scroll!=null)a.scroll.post(()->a.scroll.scrollTo(0,0));}});if(mode==i)b.setTextColor(GOLD);modes.addView(b,weight());}
  a.content.addView(modes);

  JSONArray rows=a.arr(a.extra,"cameras"),stats=a.arr(a.catalog,"cameras");
  java.util.HashMap<String,JSONObject> states=new java.util.HashMap<>();
  for(int i=0;i<stats.length();i++){JSONObject st=stats.optJSONObject(i);if(st!=null)states.put(st.optString("id"),st);}
  int width=a.getResources().getConfiguration().screenWidthDp;
  int cols=mode!=0||wide||width<340||a.getResources().getConfiguration().fontScale>1.35f?1:width>=720?3:2;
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
  if(count==0){a.caption(a.content,"Камер пока нет");if(a.admin())a.content.addView(a.button("Найти камеры в сети",a::onvifDiscover));return;}
  while(count%cols!=0){LinearLayout.LayoutParams blank=weight();blank.leftMargin=dp(8);line.addView(new Space(a),blank);count++;}
  viewport=a.scroll;viewport.setOnScrollChangeListener((v,x,y,ox,oy)->{a.handler.removeCallbacks(scan);a.handler.postDelayed(scan,120);});
  a.handler.post(scan);
 }
 private View tile(JSONObject row,JSONObject state,String id,String name){
  boolean enabled=row.optBoolean("enabled");
  String status=state==null?"":state.optString("state");
  boolean online=enabled&&"receiving".equals(status);
  String note=!enabled?"Отключена":online?"В сети":"no_frames".equals(status)?"Нет видео":"Нет данных";
  LinearLayout card=a.vertical();card.setBackground(a.surface(false));card.setClipToOutline(true);
  if(mode!=0){card.addView(a.button(name,()->{if(mode==1)a.openCameraVideo(id,name,false,false);else a.openCameraEvents(id,name);}));return card;}
  FrameLayout frame=new FrameLayout(a){
   @Override protected void onMeasure(int w,int h){
    super.onMeasure(w,MeasureSpec.makeMeasureSpec(MeasureSpec.getSize(w)*9/16,MeasureSpec.EXACTLY));
   }
  };
  frame.setBackgroundColor(0xff10181e);
  TextureView video=new TextureView(a);frame.addView(video,new FrameLayout.LayoutParams(-1,-1));
  ImageView cover=new ImageView(a);cover.setScaleType(ImageView.ScaleType.FIT_CENTER);cover.setBackgroundColor(0xff10181e);frame.addView(cover,new FrameLayout.LayoutParams(-1,-1));
  TextView mark=a.text(enabled?"Ожидание":"Отключена",12,TEXT);mark.setPadding(dp(5),dp(3),dp(5),dp(3));mark.setBackgroundColor(0xaa10181e);
  frame.addView(mark,new FrameLayout.LayoutParams(-2,-2,Gravity.TOP|Gravity.START));
  if(enabled){
   boolean useSub=!wide&&row.optBoolean("has_substream");
   GridStream stream=new GridStream(a,video,cover,mark,id,useSub,row.optBoolean("has_substream"),streams,frames,()->active()&&a.cameraDialog==null,this::deny);liveTiles.add(new GridTile(frame,stream,id));
   frame.setFocusable(true);frame.setOnClickListener(v->a.openCameraVideo(id,name,true,false));
  }
  frame.setContentDescription(name+", "+note+(enabled?", открыть камеру":""));
  card.addView(frame,new LinearLayout.LayoutParams(-1,-2));
  LinearLayout title=new LinearLayout(a);title.setGravity(Gravity.CENTER_VERTICAL);title.setPadding(dp(10),dp(8),dp(8),0);
  TextView dot=a.text("●",11,enabled?0xffeab771:MUTED);dot.setContentDescription(enabled?"Включена":"Отключена");
  title.addView(dot);TextView text=a.text(name,14,TEXT);text.setSingleLine();text.setEllipsize(TextUtils.TruncateAt.END);text.setPadding(dp(6),0,0,0);title.addView(text,weight());card.addView(title);
  LinearLayout actions=new LinearLayout(a);actions.setGravity(Gravity.CENTER_VERTICAL);
  TextView archive=action("Архив","Архив · "+name,()->a.openCameraVideo(id,name,false,false));archive.setGravity(Gravity.START|Gravity.CENTER_VERTICAL);archive.setPadding(dp(10),0,0,0);
  actions.addView(archive,weight());
  TextView more=action("⋮","Параметры · "+name,()->options(row,state,id,name));more.setTextSize(24);if(a.admin())actions.addView(more);card.addView(actions);

  return card;
 }
 private int decoderBudget(){
  android.app.ActivityManager manager=(android.app.ActivityManager)a.getSystemService(android.content.Context.ACTIVITY_SERVICE);
  int memory=manager==null?192:manager.getMemoryClass();
  // Allocate live decoders according to the app memory class; all other visible tiles use snapshots.
  return Math.max(2,Math.min(12,memory/40));
 }
 private void visibleTiles(){
  if(!active()||viewport==null||denied)return;
  if(a.cameraDialog!=null){suspend();a.handler.postDelayed(scan,500);return;}
  // Only tiles at least half visible compete for the bounded decoder budget.
  int limit=decoderBudget(),used=0;
  Rect bounds=new Rect();
  for(GridTile tile:liveTiles){
   boolean visible=tile.frame.getGlobalVisibleRect(bounds)&&LivePolicy.visible(bounds.height(),tile.frame.getHeight());
   boolean want=visible&&used<limit;if(want)used++;
   tile.stream.setGridMode(visible,want);
  }
  a.handler.postDelayed(scan,500);
 }
 void clear(){
  signature=null;for(GridTile tile:liveTiles)tile.stream.close();liveTiles.clear();
  a.handler.removeCallbacks(scan);
  if(viewport!=null){viewport.setOnScrollChangeListener(null);viewport=null;}
 }
 void destroy(){clear();streams.shutdownNow();frames.shutdownNow();focused.shutdownNow();}
}
