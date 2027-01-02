package org.tuyaserver.mobile;
import android.app.*;
import android.os.*;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.text.InputType;
import android.text.TextWatcher;
import android.text.Editable;
import android.content.res.ColorStateList;
import android.net.Uri;
import android.view.*;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.*;
import org.json.*;
import java.util.*;
import java.util.concurrent.*;
import java.text.NumberFormat;

public final class MainActivity extends Activity {
 static final int BG=0xff111113,CARD=0xff1d1d20,TEXT=0xfff4f1eb,MUTED=0xffb6b1aa,GOLD=0xffe4bd78;
 final ExecutorService executor=Executors.newSingleThreadExecutor();
 final ExecutorService authExecutor=Executors.newSingleThreadExecutor();
 final ExecutorService videoMetadata=Executors.newSingleThreadExecutor();
 Future<?> cameraStatsTask;
 final Handler handler=new Handler(Looper.getMainLooper());
 Api api;NoiseStore noiseStore;String token;String user="",role="";boolean busy=false,visible=false,mobileControl=false,owner=false;LoginVault vault;final UnlockMethods unlockMethods=new UnlockMethods(this);final AuthScreens authScreens=new AuthScreens(this);
 static final String[] PAGES={"Обзор","Устройства","Энергомониторинг","Климат","Избранное","Карта дома","Автоматизация","Интеграции","Журнал событий","Настройки","Диагностика","Дом","Яндекс","Камеры"};
 static final int OVERVIEW=0,DEVICES=1,ENERGY=2,CLIMATE=3,FAVORITES=4,MAP=5,AUTOMATION=6,INTEGRATIONS=7,EVENTS=8,SETTINGS=9,DIAGNOSTICS=10,HOME=11,YANDEX=12,CAMERAS=13;
 final HomePanel home=new HomePanel(this); JSONObject weekUsage; long weekLoadedAt; String weekMeter="";
 JSONObject catalog,extra,mapData,preferences,automationCatalog;JSONArray mapCameras=new JSONArray(); final MobileEditors editors=new MobileEditors(this);String optionalError="",filter="",search="";long planId=0;boolean mapObjectChosen=false;String mapSpace="Участок";String energyPeriod="week";JSONObject energyGraph;MapCanvas mapView;
 ScrollView scroll;TextView sectionTitle;LinearLayout results;boolean rerendering=false;
 boolean admin(){return "admin".equals(role);}
 boolean adminPage(int p){return p==MAP||p==AUTOMATION||p==EVENTS||p==DIAGNOSTICS;}
 JSONArray arr(JSONObject data,String key){JSONArray a=data==null?null:data.optJSONArray(key);return a==null?new JSONArray():a;}
 JSONObject obj(JSONObject data,String key){JSONObject o=data==null?null:data.optJSONObject(key);return o==null?new JSONObject():o;}

 int generation=0,tab=0;boolean updateBusy=false;final UpdateScreen updateScreen=new UpdateScreen(this);final ExecutorService updateExecutor=Executors.newSingleThreadExecutor();LinearLayout root,content,bottomNav;TextView status;
 JSONArray devices=new JSONArray(),sources=new JSONArray();JSONObject energy;
 TextView alertSummaryView;boolean alertPolling=false;
 final EventReplayCursor[] eventCursor={new EventReplayCursor(),new EventReplayCursor(),new EventReplayCursor()};String eventAccount="";
 final EventReplayCursor[] catchup={new EventReplayCursor(),new EventReplayCursor(),new EventReplayCursor()};
 String catchupAccount="";
 void resetEventCursor(){for(int i=0;i<eventCursor.length;i++)eventCursor[i]=new EventReplayCursor();eventAccount="";}
 void resetCatchup(){for(int i=0;i<catchup.length;i++)catchup[i]=new EventReplayCursor();catchupAccount="";}
 boolean integer(Object value){return value instanceof Integer||value instanceof Long;}
 boolean acceptStream(EventReplayCursor cursor,JSONObject stream){
  if(stream==null||!integer(stream.opt("next"))||!integer(stream.opt("high"))||!(stream.opt("more") instanceof Boolean)||!(stream.opt("gap") instanceof Boolean)||!(stream.opt("reset") instanceof Boolean))return false;
  JSONArray items=stream.optJSONArray("items");if(items==null||items.length()>50)return false;
  long[] ids=new long[items.length()];
  for(int j=0;j<ids.length;j++){JSONObject item=items.optJSONObject(j);if(item==null||!integer(item.opt("id")))return false;ids[j]=item.optLong("id",-1);}
  return cursor.accept(stream.optLong("next",-1),stream.optLong("high",-1),stream.optBoolean("more"),stream.optBoolean("gap"),stream.optBoolean("reset"),ids);
 }
 boolean applyCatchup(JSONObject feed){
  EventReplayCursor[] staged={catchup[0].copy(),catchup[1].copy(),catchup[2].copy()};
  if(feed==null||feed.optInt("contract_version")!=1)return false;
  boolean more=false;
  String[] keys={"alert","compound","zigbee"};
  for(int i=0;i<keys.length;i++){
   JSONObject stream=feed.optJSONObject(keys[i]);
   if(!acceptStream(staged[i],stream))return false;
   more|=stream.optBoolean("more");
  }
  System.arraycopy(staged,0,catchup,0,staged.length);
  return more;
 }

 void replayEvents(boolean reset){
  if(!admin()||token==null||busy)return;
  String account=api.base+"\n"+user;
  if(reset||!account.equals(eventAccount)){resetEventCursor();eventAccount=account;}
  final int g=generation;final Api client=api;final String t=token;final JSONObject[] out=new JSONObject[1];
  String path="/event-feed?alert="+eventCursor[0].next+"&compound="+eventCursor[1].next+"&zigbee="+eventCursor[2].next;
  request(()->out[0]=client.get(path,t),()->{
   if(!visible||!admin()||g!=generation||!Objects.equals(token,t)||!account.equals(eventAccount))return;
   StringBuilder message=new StringBuilder();boolean more=false,gap=false,rewind=false,invalid=false;
   if(out[0]==null||out[0].optInt("contract_version")!=1)return;
   String[] keys={"alert","compound","zigbee"},labels={"Уведомления","Составные правила","Zigbee: диагностика"};
   for(int i=0;i<keys.length;i++){
    JSONObject stream=out[0].optJSONObject(keys[i]);if(!acceptStream(eventCursor[i],stream)){invalid=true;continue;}
    more|=stream.optBoolean("more");gap|=eventCursor[i].gap;rewind|=stream.optBoolean("reset");
    JSONArray items=arr(stream,"items");for(int j=0;j<items.length();j++){JSONObject item=items.optJSONObject(j);if(item!=null)message.append(labels[i]).append(" · ").append(item.optString("kind")).append(" · ").append(item.optString("message")).append('\n');}
   }
   if(message.length()==0)message.append("Нет новых записей.\n");
   if(rewind)message.append("Курсор сброшен сервером; повторите чтение.\n");
   if(invalid)message.append("Не удалось проверить часть истории; повторите чтение.\n");
   if(gap)message.append("Часть истории недоступна после ротации.\n");
   if(more)message.append("Есть следующие записи.");
   AlertDialog.Builder history=new AlertDialog.Builder(this).setTitle("Сохранённая история событий").setMessage(message.toString()).setPositiveButton("Закрыть",null);
   if(more||rewind||invalid)history.setNeutralButton(more?"Следующие":"Повторить",(dialog,which)->{
    if(visible&&g==generation&&client==api&&Objects.equals(token,t)&&account.equals(eventAccount))replayEvents(false);
   });
   history.show();
  },false);
 }

 // Foreground catch-up is independent of the optional Android background job.
 private int permissionGeneration=-1;
 private void toggleAlerts(){
  if(!visible||!admin()||token==null)return;
  if(AlertJob.enabled(this)){AlertJob.disable(this);render();return;}
  if(Build.VERSION.SDK_INT>=33&&checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS)!=android.content.pm.PackageManager.PERMISSION_GRANTED){
   permissionGeneration=generation;
   requestPermissions(new String[]{android.Manifest.permission.POST_NOTIFICATIONS},AlertJob.PERMISSION);
   return;
  }
  AlertJob.enable(this);render();
 }
 @Override public void onRequestPermissionsResult(int code,String[] permissions,int[] grants){
  super.onRequestPermissionsResult(code,permissions,grants);
  if(code!=AlertJob.PERMISSION||permissionGeneration!=generation||token==null||!admin())return;
  permissionGeneration=-1;
  if(grants.length==1&&grants[0]==android.content.pm.PackageManager.PERMISSION_GRANTED)AlertJob.enable(this);
  else Toast.makeText(this,"Уведомления отключены в Android",Toast.LENGTH_SHORT).show();
  if(tab==SETTINGS)render();
 }
 final Runnable alertPoll=new Runnable(){public void run(){
  if(visible&&token!=null&&admin()&&!busy&&!alertPolling){
   final int g=generation;final Api client=api;final String t=token;alertPolling=true;
   String account=api.base+"\n"+user;if(!account.equals(catchupAccount)){resetCatchup();catchupAccount=account;}
   final String path="/event-feed?alert="+catchup[0].next+"&compound="+catchup[1].next+"&zigbee="+catchup[2].next;
   executor.execute(()->{
    JSONObject feed=null,summary=null;
    try{feed=client.get(path,t);summary=feed.optJSONObject("summary");}catch(Exception ignored){}
    if(summary==null)try{summary=client.get("/alerts/summary",t);}catch(Exception ignored){}
    final JSONObject result=summary,history=feed;
    handler.post(()->{alertPolling=false;if(!visible||g!=generation||!Objects.equals(token,t)||!admin()||alertSummaryView==null)return;
     alertSummaryView.setVisibility(View.VISIBLE);
     boolean more=applyCatchup(history);
     if(more){handler.removeCallbacks(alertPoll);handler.postDelayed(alertPoll,1500);}
     if(result==null){alertSummaryView.setText("Сводка уведомлений недоступна");return;}
     int n=result.optInt("enabled_rules"),active=result.optInt("active_rules"),unknown=result.optInt("unknown_or_pending"),unread=result.optInt("unread");
     long count=catchup[0].count>Long.MAX_VALUE-catchup[1].count?Long.MAX_VALUE:catchup[0].count+catchup[1].count;
     count=count>Long.MAX_VALUE-catchup[2].count?Long.MAX_VALUE:count+catchup[2].count;
     String recovered=count>0?" · получено событий за сеанс: "+count:"";if(catchup[0].gap||catchup[1].gap||catchup[2].gap)recovered+=" · история неполная";if(more)recovered+=" · загрузка истории…";
     alertSummaryView.setText((n==0?"Правила не настроены · "+unread+" непрочитанных":"Последняя сводка: "+active+" активных · "+unknown+" неизвестно/ожидание · "+unread+" непрочитанных")+recovered);
    });
   });
  }
  if(visible)handler.postDelayed(this,30000);
 }};
 final Runnable poll=new Runnable(){public void run(){if(visible&&token!=null&&!busy&&!home.dragging()&&!(tab==MAP&&mapView!=null&&mapView.draggingMarker())&&(tab<=FAVORITES||tab==HOME||tab==MAP&&cameraDialog==null||tab==CAMERAS&&cameraDialog==null)&&!(getCurrentFocus() instanceof EditText))load();if(visible)handler.postDelayed(this,20000);}};
 @Override public void onCreate(Bundle state){super.onCreate(state);getWindow().setStatusBarColor(BG);getWindow().setNavigationBarColor(BG);getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SECURE);vault=new LoginVault(this);noiseStore=new NoiseStore(this);updateScreen.prepare();}
 @Override protected void onNewIntent(android.content.Intent intent){
  super.onNewIntent(intent);setIntent(intent);if(updateScreen.entryAllowed())applyNoiseIntent(intent);
 }
 void applyNoiseIntent(android.content.Intent intent){
  if(intent==null||intent.getData()==null||!"tuya-noise".equals(intent.getData().getScheme()))return;
  showNoisePairingConfirm(intent.getDataString());
 }
 // Explicit legacy deep links still require the original trusted-key confirmation.
 void showNoisePairingConfirm(String qr){
  try{
   NoiseStore.Pairing p=NoiseStore.parseQr(qr);
   new AlertDialog.Builder(this).setTitle("Проверка ключа HomeAiServer")
    .setMessage("Сервер: "+p.address+"\n\nПубличный ключ сервера:\n"+p.serverKeyHex+
      "\n\nСравните этот ключ с ключом на доверенной консоли сервера. " +
      "При подтверждении заменится прежнее сопряжение и потребуется снова войти.")
    .setNegativeButton("Отмена",null)
    .setPositiveButton("Подтверждаю", (dialog,which)->{
      try{
       String publicKey=noiseStore.pair(qr);
       String address=noiseStore.pairedAddress();
       getPreferences(0).edit().putString("address",address).apply();
       vault.clear();
       loginScreen("Защищённый канал настроен. Зарегистрируйте публичный ключ телефона на сервере.");
       showNoiseEnrollment(publicKey);
      }catch(Exception e){
       new AlertDialog.Builder(this).setTitle("Сопряжение не удалось").setMessage(e.getMessage()).setPositiveButton("ОК",null).show();
      }
    }).show();
  }catch(Exception e){
   new AlertDialog.Builder(this).setTitle("Некорректный QR-код").setMessage(e.getMessage()).setPositiveButton("ОК",null).show();
  }
 }
 void showNoiseEnrollment(String publicKey){
  new AlertDialog.Builder(this).setTitle("Зарегистрируйте телефон на сервере")
   .setMessage("Публичный ключ телефона:\n"+publicKey+
     "\n\nПередайте его владельцу сервера для регистрации. После регистрации введите логин и пароль.")
   .setNeutralButton("Копировать ключ",(di,w)->{
    android.content.ClipboardManager cb=(android.content.ClipboardManager)getSystemService(CLIPBOARD_SERVICE);
    cb.setPrimaryClip(android.content.ClipData.newPlainText("Noise client public key",publicKey));
   }).setPositiveButton("Понятно",null).show();
 }
 // Refresh starts only in the app's bottom navigation, never in the
 // scrolling content, interactive map, or video. Child taps are canceled
 // once the movement exceeds Android touch slop, even for aborted swipes.
 final RefreshSwipe refreshSwipe=new RefreshSwipe();
 View refreshOrigin;String refreshToken;int refreshGeneration,refreshTab;
 int touchPointer=-1;float touchX,touchY;boolean consumeTileTouch=false;
 void clearRefreshGesture(){refreshSwipe.reset();refreshOrigin=null;refreshToken=null;}
 boolean refreshScreen(){return visible&&token!=null&&bottomNav!=null&&bottomNav.isAttachedToWindow()&&bottomNav.isShown()&&cameraDialog==null;}
 boolean insideBottomNav(float x,float y){
  int[] xy=new int[2];bottomNav.getLocationOnScreen(xy);
  return x>=xy[0]&&x<xy[0]+bottomNav.getWidth()&&y>=xy[1]&&y<xy[1]+bottomNav.getHeight();
 }
 boolean manualRefresh(){
  if(!refreshScreen()||busy||home.dragging())return false;
  if(tab==CAMERAS)Toast.makeText(this,"Обновление…",Toast.LENGTH_SHORT).show();
  load();return true;
 }
 void cancelChildTouch(MotionEvent e){
  MotionEvent cancel=MotionEvent.obtain(e);cancel.setAction(MotionEvent.ACTION_CANCEL);
  try{super.dispatchTouchEvent(cancel);}finally{cancel.recycle();}
 }
 @Override public boolean dispatchTouchEvent(MotionEvent e){
  int action=e.getActionMasked();
  if(action==MotionEvent.ACTION_DOWN){
   touchPointer=e.getPointerId(0);consumeTileTouch=false;clearRefreshGesture();
   if(refreshScreen()&&insideBottomNav(e.getRawX(),e.getRawY())){
    refreshOrigin=bottomNav;refreshToken=token;refreshGeneration=generation;refreshTab=tab;
    refreshSwipe.begin(e.getRawX(),e.getRawY(),dp(120),ViewConfiguration.get(this).getScaledTouchSlop(),!busy);
   }
  }
  int i=e.findPointerIndex(touchPointer);if(i>=0){touchX=e.getRawX()+e.getX(i)-e.getX();touchY=e.getRawY()+e.getY(i)-e.getY();}
  // Keep the pre-existing tile-drag interception and priority.
  if(home.dragging()||consumeTileTouch){
   clearRefreshGesture();
   if(!consumeTileTouch){
    consumeTileTouch=true;
    cancelChildTouch(e);
   }
   if(home.dragging())home.handleDrag(e);
   if(action==MotionEvent.ACTION_UP||action==MotionEvent.ACTION_CANCEL){consumeTileTouch=false;touchPointer=-1;}
   return true;
  }
  if(refreshSwipe.tracking()){
   boolean wasConsuming=refreshSwipe.consuming();
   if(action==MotionEvent.ACTION_CANCEL){
    clearRefreshGesture();touchPointer=-1;return wasConsuming||super.dispatchTouchEvent(e);
   }
   if(!refreshScreen()||refreshOrigin!=bottomNav||refreshGeneration!=generation||refreshTab!=tab||!Objects.equals(refreshToken,token)
      ||i<0||e.getPointerCount()!=1||action==MotionEvent.ACTION_POINTER_DOWN||action==MotionEvent.ACTION_POINTER_UP)refreshSwipe.invalidate();
   else if(action==MotionEvent.ACTION_MOVE||action==MotionEvent.ACTION_UP)refreshSwipe.move(touchX,touchY);
   boolean consume=refreshSwipe.consuming();
   if(consume&&!wasConsuming)cancelChildTouch(e);
   if(action==MotionEvent.ACTION_UP){
    boolean fire=refreshSwipe.finish();clearRefreshGesture();touchPointer=-1;
    if(consume){if(fire)manualRefresh();return true;}
   }else if(consume)return true;
  }
  if(action==MotionEvent.ACTION_UP||action==MotionEvent.ACTION_CANCEL)touchPointer=-1;
  return super.dispatchTouchEvent(e);
 }
 @Override public void onConfigurationChanged(android.content.res.Configuration config){
  home.cancelDrag();touchPointer=-1;consumeTileTouch=false;clearRefreshGesture();
  super.onConfigurationChanged(config);
  if(livePreview!=null){livePreview.relayout();return;}
  if(token!=null&&content!=null)render();
 }
 @Override protected void onResume(){super.onResume();visible=true;if(updateScreen.entryAllowed())resumeMain();updateScreen.onResume();}
 void startAfterUpdateCheck(String message){entryScreen("");if(!message.isEmpty()&&status!=null)status.setText(message);applyNoiseIntent(getIntent());if(visible)resumeMain();}
 void resumeMain(){handler.removeCallbacks(poll);handler.post(poll);handler.removeCallbacks(planPoll);handler.postDelayed(planPoll,5000);handler.removeCallbacks(alertPoll);handler.postDelayed(alertPoll,3000);unlockMethods.onResume();authScreens.onResume();}
 @Override protected void onPause(){cameraWall.clear();closeCameraDialog();closeAccountDialog();home.cancelDrag();touchPointer=-1;consumeTileTouch=false;clearRefreshGesture();visible=false;handler.removeCallbacks(planPoll);handler.removeCallbacks(poll);handler.removeCallbacks(alertPoll);if(alertSummaryView!=null)alertSummaryView.setVisibility(View.GONE);updateScreen.onPause();super.onPause();}
 @Override protected void onStop(){super.onStop();home.cancelDrag();closeCameraDialog();closeAccountDialog();unlockMethods.cancel();}
 @Override protected void onDestroy(){AlertJob.disable(this);closeAccountDialog();cameraWall.destroy();generation++;token=null;handler.removeCallbacksAndMessages(null);executor.shutdownNow();authExecutor.shutdownNow();videoMetadata.shutdownNow();updateScreen.close();updateExecutor.shutdownNow();unlockMethods.cancel();super.onDestroy();}
 int dp(float n){return (int)(n*getResources().getDisplayMetrics().density+.5f);}
 TextView text(String s,int size,int color){TextView v=new TextView(this);v.setText(s);v.setTextSize(size);v.setTextColor(color);return v;}
 LinearLayout vertical(){LinearLayout l=new LinearLayout(this);l.setOrientation(LinearLayout.VERTICAL);return l;}
 Button button(String s,Runnable click){Button b=new Button(this);b.setText(s);b.setAllCaps(false);b.setTextColor(TEXT);GradientDrawable bg=new GradientDrawable();bg.setColor(0xff262629);bg.setCornerRadius(dp(16));b.setBackground(bg);b.setMinHeight(dp(48));b.setMinimumHeight(dp(48));b.setPadding(dp(12),dp(8),dp(12),dp(8));LinearLayout.LayoutParams spacing=new LinearLayout.LayoutParams(-1,-2);spacing.topMargin=dp(4);spacing.bottomMargin=dp(4);b.setLayoutParams(spacing);b.setOnClickListener(v->click.run());return b;}
 void addSpacedButton(LinearLayout parent,String label,Runnable action){
  Button b=button(label,action);
  LinearLayout.LayoutParams lp=new LinearLayout.LayoutParams(-1,-2);
  lp.topMargin=dp(6);lp.bottomMargin=dp(6);
  parent.addView(b,lp);
 }
 float desiredTextWidth(TextView view){return (float)Math.ceil(android.text.Layout.getDesiredWidth(view.getText(),view.getPaint()))+view.getCompoundPaddingLeft()+view.getCompoundPaddingRight();}
 LinearLayout compactHeader(final TextView heading,final TextView info){
  LinearLayout header=new LinearLayout(this){
   @Override protected void onMeasure(int widthSpec,int heightSpec){
    int available=Math.max(0,MeasureSpec.getSize(widthSpec)-getPaddingLeft()-getPaddingRight());
    float messageWidth=desiredTextWidth(info);
    boolean inline=heading.getVisibility()!=View.GONE&&info.getVisibility()!=View.GONE&&info.getText().toString().indexOf('\n')<0&&desiredTextWidth(heading)+dp(12)+messageWidth<=available;
    int orientation=inline?HORIZONTAL:VERTICAL;
    if(getOrientation()!=orientation)setOrientation(orientation);
    LinearLayout.LayoutParams h=(LinearLayout.LayoutParams)heading.getLayoutParams(),s=(LinearLayout.LayoutParams)info.getLayoutParams();
    h.width=inline?0:-1;h.weight=inline?1:0;s.width=inline?-2:-1;s.leftMargin=inline?dp(12):0;
    info.setGravity(messageWidth<=available?Gravity.END:Gravity.START);
    super.onMeasure(widthSpec,heightSpec);
   }
  };
  header.setBaselineAligned(false);header.setGravity(Gravity.CENTER_VERTICAL);
  header.addView(heading,new LinearLayout.LayoutParams(-1,-2));header.addView(info,new LinearLayout.LayoutParams(-1,-2));return header;
 }
 void base(){
  clearRefreshGesture();bottomNav=null;cameraWall.clear();
  root=vertical();root.setBackgroundColor(BG);root.setPadding(dp(16),dp(12),dp(16),dp(12));
  root.setOnApplyWindowInsetsListener((v,i)->{v.setPadding(dp(16)+i.getSystemWindowInsetLeft(),dp(12)+i.getSystemWindowInsetTop(),dp(16)+i.getSystemWindowInsetRight(),dp(12)+i.getSystemWindowInsetBottom());return i;});
  setContentView(root);root.requestApplyInsets();
  sectionTitle=text(PAGES[tab],20,TEXT);sectionTitle.setTypeface(Typeface.create("sans-serif-medium",Typeface.NORMAL));sectionTitle.setPadding(0,dp(4),0,dp(4));
  sectionTitle.setVisibility(tab==HOME||tab==CAMERAS?View.GONE:View.VISIBLE);
  status=text("",13,MUTED);status.setPadding(0,dp(4),0,dp(4));
  root.addView(compactHeader(sectionTitle,status),new LinearLayout.LayoutParams(-1,-2));
  alertSummaryView=text("",13,GOLD);alertSummaryView.setVisibility(View.GONE);alertSummaryView.setOnClickListener(v->{if(token!=null&&admin())selectPage(AUTOMATION);});root.addView(alertSummaryView);
 }
 EditText field(String hint,String value,int input){EditText e=new EditText(this);e.setSingleLine(true);e.setHint(hint);e.setText(value);e.setInputType(input);e.setSaveEnabled(false);e.setTextColor(TEXT);e.setHintTextColor(MUTED);root.addView(e);return e;}
 void resumeSaved(JSONObject saved){try{Api candidate=new Api(saved.getString("address"),this);String login=saved.getString("username");JSONObject data=new JSONObject().put("username",login).put("password",saved.getString("password"));busy=true;signIn(candidate,data,login,false,true);}catch(Exception e){busy=false;status.setText("Не удалось открыть сохранённый вход.");}}
 void entryScreen(String message){if(vault.exists()&&vault.remaining()>0)pinScreen(message);else{if(vault.exists())vault.clear();loginScreen(message);}}
 void pinScreen(String message){clearEdgeList();AlertJob.disable(this);clearRefreshGesture();bottomNav=null;cameraWall.clear();closeCameraDialog();closeAccountDialog();resetEventCursor();resetCatchup();generation++;token=null;user="";role="";owner=false;busy=false;home.reset();weekUsage=null;weekLoadedAt=0;weekMeter="";devices=new JSONArray();sources=new JSONArray();energy=null;catalog=null;extra=null;mapData=null;mapCameras=new JSONArray();preferences=null;automationCatalog=null;optionalError="";authScreens.pin(message);}
 void loginScreen(String message){clearEdgeList();AlertJob.disable(this);clearRefreshGesture();bottomNav=null;cameraWall.clear();closeCameraDialog();closeAccountDialog();resetEventCursor();resetCatchup();home.reset();generation++;token=null;user="";role="";busy=false;devices=new JSONArray();sources=new JSONArray();energy=null;catalog=null;extra=null;mapData=null;mapCameras=new JSONArray();preferences=null;automationCatalog=null;planId=0;optionalError="";search="";filter="";authScreens.login(message);}
 void signIn(Api candidate,JSONObject data,String login,boolean remember,boolean saved){
  final int g=generation;status.setText("Подключение…");
  final long queued=android.os.SystemClock.elapsedRealtime();
  authExecutor.execute(()->{
   long started=android.os.SystemClock.elapsedRealtime(), step=started;
   android.util.Log.i("TuyaAuthDiag","queue_ms="+(started-queued));
   int phase=AuthAttempt.HEALTH;
   try{
    JSONObject health;
    try{health=candidate.get("/health",null);}
    catch(Exception first){
     if(!AuthAttempt.retryHealth(first))throw first;
     Thread.sleep(500);
     health=candidate.get("/health",null);
    }
    if(health.optInt("api_version")!=1)throw new java.io.IOException("Incompatible API");
    android.util.Log.i("TuyaAuthDiag","health_ms="+(android.os.SystemClock.elapsedRealtime()-step));
    step=android.os.SystemClock.elapsedRealtime();phase=AuthAttempt.LOGIN;
    handler.post(()->{if(g==generation)status.setText("Авторизация…");});
    JSONObject reply=candidate.post("/auth/login",null,data);String t=reply.getString("access_token");
    if(!t.matches("[A-Za-z0-9_-]{43}"))throw new java.io.IOException("Invalid session token");
    android.util.Log.i("TuyaAuthDiag","login_ms="+(android.os.SystemClock.elapsedRealtime()-step));
    step=android.os.SystemClock.elapsedRealtime();phase=AuthAttempt.SESSION;
    handler.post(()->{if(g==generation)status.setText("Проверка сессии…");});
    JSONObject session=candidate.get("/auth/session",t);JSONObject account=session.getJSONObject("user");String accountRole=account.getString("role");boolean accountOwner=account.optBoolean("owner");boolean control=session.optBoolean("control_enabled");
    android.util.Log.i("TuyaAuthDiag","session_ms="+(android.os.SystemClock.elapsedRealtime()-step)+" total_ms="+(android.os.SystemClock.elapsedRealtime()-started));
    JSONObject enrollment=remember?new JSONObject().put("address",candidate.base).put("username",login).put("password",data.getString("password")):null;
    handler.post(()->{if(g!=generation)return;api=candidate;token=t;user=login;role=accountRole;owner=accountOwner;mobileControl=control;busy=false;getPreferences(0).edit().putString("address",candidate.base).remove("tls_pin").apply();tab=admin()?MAP:HOME;dashboard();if(enrollment!=null)authScreens.setupPin(enrollment,false);else load();});
   }catch(Exception e){
    android.util.Log.i("TuyaAuthDiag","failed_phase="+phase+" elapsed_ms="+(android.os.SystemClock.elapsedRealtime()-step)+" error="+e.getClass().getSimpleName());
    final int failedPhase=phase;final int code=e instanceof Api.Failure?((Api.Failure)e).status:0;
    handler.post(()->{if(g==generation){
     busy=false;
     if(AuthAttempt.discardSaved(saved,failedPhase,code)){vault.clear();loginScreen("Сохранённый пароль больше не подходит. Войдите заново.");}
     else if(failedPhase==AuthAttempt.LOGIN&&code==401)status.setText("Неверный логин или пароль");
     else if(failedPhase==AuthAttempt.SESSION&&code==401)status.setText("Сервер сбросил сессию. Повторите вход. PIN сохранён.");
     else status.setText(AuthAttempt.label(failedPhase)+": "+error(e));
    }});
   }
  });
 }
 String error(Exception e){
  if(e instanceof SecurityException)return "Не удалось подтвердить ключ зашифрованного подключения.";
  if(e instanceof Api.Failure)return e.getMessage();
  if(e instanceof javax.net.ssl.SSLException)return "Не удалось подтвердить подлинность сервера. Проверьте адрес и обратитесь к администратору.";
  if(e instanceof java.net.UnknownHostException)return "Имя сервера не найдено (DNS). Проверьте адрес.";
  if(e instanceof java.net.ConnectException)return "Порт сервера недоступен. Проверьте адрес и сеть.";
  if(e instanceof java.net.NoRouteToHostException)return "Нет маршрута к серверу.";
  if(e instanceof java.net.SocketTimeoutException)return "Сервер не ответил вовремя. Повторите вход.";
  if(e instanceof java.io.EOFException||e instanceof java.net.SocketException)return "Соединение прервано. Повторите вход.";
  if(e instanceof org.json.JSONException)return "Сервер вернул несовместимый JSON.";
  return "Нет связи или несовместимый ответ сервера.";
 }
 GradientDrawable surface(boolean inset){
  GradientDrawable g=new GradientDrawable();g.setColor(inset?BG:CARD);
  g.setCornerRadius(dp(inset?10:16));g.setStroke(dp(1),0xff353538);return g;
 }
 void dashboard(){
  settingsSection=0;
  base();root.setBackgroundColor(BG);
  if(tab==CAMERAS){
   status.setVisibility(View.GONE);
   root.addView(cameraWall.toolbar());
  }
  scroll=new ScrollView(this);scroll.setFillViewport(true);content=vertical();scroll.addView(content);root.addView(scroll,new LinearLayout.LayoutParams(-1,0,1));
  LinearLayout bottom=new LinearLayout(this);bottomNav=bottom;
  int[] sections={0,1,5,2,4};
  String[] labels={"Дом","Устройства","Энергия","Сценарии","Настройки","Камеры"};
  String[] glyphs={"home","devices","energy","automation","settings","cameras"};
  bottom.setBackground(surface(false));bottom.setClipToOutline(true);
  for(int group:sections){final int section=group;boolean selected=navSection(tab)==section;
   LinearLayout item=vertical();item.setGravity(Gravity.CENTER);item.setPadding(dp(1),dp(8),dp(1),dp(8));item.setMinimumHeight(dp(64));
   ImageView icon=new ImageView(this);icon.setImageResource(getResources().getIdentifier("nav_"+glyphs[section],"drawable",getPackageName()));icon.setColorFilter(selected?GOLD:MUTED);item.addView(icon,new LinearLayout.LayoutParams(dp(24),dp(24)));
   TextView label=text(labels[section],11,selected?GOLD:MUTED);label.setGravity(Gravity.CENTER);label.setMaxLines(2);item.addView(label);
   item.setContentDescription(labels[section]+(selected?", выбран":""));item.setSelected(selected);
   item.setOnClickListener(v->selectPage(primaryPage(section)));
   if(selected)item.setAccessibilityDelegate(new View.AccessibilityDelegate(){
    @Override public void onInitializeAccessibilityNodeInfo(View host,AccessibilityNodeInfo info){
     super.onInitializeAccessibilityNodeInfo(host,info);
     if(refreshScreen()&&!busy)info.addAction(new AccessibilityNodeInfo.AccessibilityAction(R.id.accessibility_action_refresh,"Обновить данные"));
    }
    @Override public boolean performAccessibilityAction(View host,int action,Bundle args){
     if(action==R.id.accessibility_action_refresh)return bottomNav==bottom&&host.isAttachedToWindow()&&navSection(tab)==section&&manualRefresh();
     return super.performAccessibilityAction(host,action,args);
    }
   });
   bottom.addView(item,new LinearLayout.LayoutParams(0,-2,1));
  }
  LinearLayout.LayoutParams bottomParams=new LinearLayout.LayoutParams(-1,-2);bottomParams.topMargin=dp(6);root.addView(bottom,bottomParams);render();
 }
 int navSection(int p){
  switch(p){case HOME:case MAP:return 0;case OVERVIEW:case CLIMATE:case FAVORITES:return 4;case DEVICES:return 1;case ENERGY:return 2;case AUTOMATION:case EVENTS:return 4;case CAMERAS:return 5;default:return 4;}
 }
 int primaryPage(int section){
  switch(section){case 0:return admin()?MAP:HOME;case 1:return DEVICES;case 2:return ENERGY;case 5:return CAMERAS;default:return SETTINGS;}
 }
 void additionalSections(){
  String[] names=admin()?new String[]{"Состояние дома","Избранное","Климат","Автоматизация","Журнал событий","Интеграции","Яндекс","Диагностика"}:new String[]{"Состояние дома","Избранное","Климат","Интеграции","Яндекс"};
  int[] pages=admin()?new int[]{OVERVIEW,FAVORITES,CLIMATE,AUTOMATION,EVENTS,INTEGRATIONS,YANDEX,DIAGNOSTICS}:new int[]{OVERVIEW,FAVORITES,CLIMATE,INTEGRATIONS,YANDEX};
  new AlertDialog.Builder(this).setTitle("Дополнительные разделы").setItems(names,(d,i)->selectPage(pages[i])).setNegativeButton("Закрыть",null).show();
 }
 void selectPage(int page){
  if(home.dragging())return;
  if(adminPage(page)&&!admin())return;
  if(tab!=page){if(page==MAP){mapObjectChosen=false;planId=0;}cameraWall.clear();closeCameraDialog();tab=page;mapView=null;home.expanded="";home.clearDetail();catalog=null;extra=null;mapData=null;mapCameras=new JSONArray();optionalError="";dashboard();}
  if(!busy)load();
 }
 interface Task{void run()throws Exception;}
 void request(Task task,Runnable done,boolean command){
  if(busy||token==null)return;busy=true;status.setText(command?"Выполняется запрос…":"Обновление…");
  final int g=generation;
  executor.execute(()->{try{task.run();handler.post(()->{if(g!=generation)return;busy=false;done.run();});}
   catch(Exception e){handler.post(()->{if(g!=generation)return;busy=false;
    if(e instanceof Api.Failure&&((Api.Failure)e).status==401){entryScreen("Сессия истекла. Разблокируйте вход.");return;}
    devices=new JSONArray();energy=null;home.clearDetail();weekUsage=null;weekMeter="";catalog=null;extra=null;mapData=null;mapCameras=new JSONArray();preferences=null;automationCatalog=null;sources=new JSONArray();render();if(tab==CAMERAS)status.setVisibility(View.VISIBLE);status.setText((command?"Результат не подтверждён. Не повторяйте без проверки. ":"")+error(e));});}});
 }
 JSONObject optional(Api a,String t,String path,String[] err)throws Exception{
  try{return a.get(path,t);}catch(Api.Failure e){if(e.status==401)throw e;if(e.status==404||e.status==501){err[0]="Обновите HomeAiServer для поддержки этого раздела.";return null;}throw e;}
 }
 void loadCameraStats(Api client,String auth,int g){
  if(cameraStatsTask!=null&&!cameraStatsTask.isDone())return;
  cameraStatsTask=videoMetadata.submit(()->{
   try{JSONObject stats=client.get("/frigate/status",auth);handler.post(()->{if(generation==g&&tab==CAMERAS&&client==api&&auth.equals(token))catalog=stats;});}
   catch(Exception e){if(e instanceof Api.Failure&&((Api.Failure)e).status==401)handler.post(()->{if(generation==g&&client==api&&auth.equals(token))entryScreen("Сессия истекла. Разблокируйте вход.");});}
  });
 }
 void load(){
  if(home.dragging()||busy||token==null)return;
  final Api a=api;final String t=token;final int selected=tab;
  if(selected==CAMERAS)loadCameraStats(a,t,generation);
  final boolean needEdge=selected==DEVICES&&admin();
  final JSONObject[] out=new JSONObject[12];final String[] err={""};final JSONObject cachedWeek=weekUsage;final String cachedMeter=weekMeter;final long cachedAt=weekLoadedAt;final String[] loadedMeter={""};final boolean[] fetchedWeek={false};
  request(()->{
   if(selected==CAMERAS){out[4]=optional(a,t,"/cameras",err);return;}
   out[0]=a.get("/devices",t);out[1]=a.get("/favorites",t);
   if(needEdge){
    try{out[11]=a.post("/edge/discovery",t,new JSONObject().put("action","all"));}
    catch(Api.Failure e){if(e.status==401)throw e;}
    catch(Exception ignored){} // A failed Edge request must not hide local devices.
   }
   try{out[8]=a.get("/device-order",t);}catch(Api.Failure e){if(e.status==401)throw e;if(e.status!=404&&e.status!=501)throw e;}
   if(selected==ENERGY||selected==OVERVIEW||selected==HOME)out[2]=a.get("/energy/cost",t);
   if(selected==HOME){
    String meter=out[2].isNull("root_id")?"":out[2].optString("root_id","");loadedMeter[0]=meter;
    if(!meter.isEmpty()){
     if(meter.equals(cachedMeter)&&cachedWeek!=null&&android.os.SystemClock.elapsedRealtime()-cachedAt<300000)out[7]=cachedWeek;
     else try{out[7]=a.get("/energy/history?did="+Uri.encode(meter)+"&metric=usage&period=week",t);fetchedWeek[0]=true;}catch(Api.Failure e){if(e.status==401)throw e;}catch(Exception ignored){}
    }
   }
   if(selected==ENERGY){out[3]=a.get("/energy",t);
    String meter=out[2].optString("root_id","");
    if(!meter.isEmpty())try{out[7]=a.get("/energy/history?did="+Uri.encode(meter)+"&metric=usage&period="+energyPeriod,t);}catch(Api.Failure e){if(e.status==401)throw e;}catch(Exception ignored){}
   }
   else if(selected==CLIMATE)out[3]=a.get("/climate",t);
   else if(selected==INTEGRATIONS)out[4]=a.get("/modules",t);
   else if(selected==YANDEX)out[4]=optional(a,t,"/yandex/status",err);
   else if(selected==MAP){out[4]=optional(a,t,"/site-plans",err);
    if(admin()){out[9]=optional(a,t,"/cameras",err);out[10]=optional(a,t,"/frigate/status",err);}
   }
   else if(selected==AUTOMATION)out[4]=optional(a,t,"/automation",err);
   else if(selected==EVENTS)out[4]=optional(a,t,"/events",err);
   else if(selected==DIAGNOSTICS)out[4]=optional(a,t,"/diagnostics",err);
   else if(selected==SETTINGS)out[4]=a.get("/auth/session",t);
   if(selected==OVERVIEW||selected==SETTINGS||selected==ENERGY||selected==DEVICES||selected==FAVORITES||selected==HOME||selected==YANDEX){
    try{out[5]=a.get("/personal-preferences",t);}catch(Api.Failure e){if(e.status!=404&&e.status!=501)throw e;}
   }
   if(selected==AUTOMATION&&out[4]!=null&&out[4].optBoolean("writable"))out[6]=a.get("/automation/catalog",t);
  },()->{
   if(selected==CAMERAS){if(selected!=tab){load();return;}extra=out[4];optionalError=err[0];status.setVisibility(View.GONE);status.setText("●  На связи · "+user);if(!cameraWall.canKeep())render();return;}
   devices=arr(out[0],"devices");sources=arr(out[1],"sources");home.acceptOrder(out[8]);
   if(needEdge&&admin()&&t.equals(token)&&api==a){
    edgeListFailed=out[11]==null||!"saved".equals(out[11].optString("state"))||out[11].optJSONArray("devices")==null;
    edgeSavedRows=edgeListFailed?new JSONArray():out[11].optJSONArray("devices");
   }else if(!admin())clearEdgeList();
   if(selected!=tab){load();return;}
   if(selected==MAP){
    mapCameras=new JSONArray();JSONArray cameras=arr(out[9],"cameras"),stats=arr(out[10],"cameras");
    for(int i=0;i<cameras.length();i++){JSONObject row=cameras.optJSONObject(i);if(row==null||row.optBoolean("archived")||!row.optString("id").matches("cam_[0-9a-f]{32}"))continue;
     String cid=row.optString("id");boolean receiving=false;
     for(int j=0;j<stats.length();j++){JSONObject st=stats.optJSONObject(j);if(st!=null&&cid.equals(st.optString("id")))receiving="receiving".equals(st.optString("state"));}
     try{mapCameras.put(new JSONObject().put("id","camera:"+cid).put("name",row.optString("name")).put("kind","camera").put("enabled",row.optBoolean("enabled")&&!row.optBoolean("pending")&&!row.optBoolean("hidden")).put("has_substream",row.optBoolean("has_substream")).put("online",row.optBoolean("enabled")&&receiving).put("fresh",out[10]!=null));}catch(JSONException ignored){}
    }
    // A newer server revision invalidates the cached plan before rendering.
    if(mapData!=null){boolean current=false;JSONArray plans=arr(out[4],"plans");for(int i=0;i<plans.length();i++){JSONObject p=plans.optJSONObject(i);if(p!=null&&p.optLong("id")==planId&&p.optLong("revision")==mapData.optLong("revision"))current=true;}if(!current)mapData=null;}
   }else mapCameras=new JSONArray();
   boolean sameMapList=selected==MAP&&extra!=null&&out[4]!=null&&extra.toString().equals(out[4].toString());energy=out[2];if(selected==ENERGY)energyGraph=out[7];catalog=out[3];extra=out[4];preferences=out[5];automationCatalog=out[6];optionalError=err[0];
   if(selected==HOME){weekUsage=out[7];weekMeter=loadedMeter[0];if(fetchedWeek[0])weekLoadedAt=android.os.SystemClock.elapsedRealtime();}
   status.setText("●  На связи · "+user);if(sameMapList&&mapData!=null&&mapView!=null&&mapView.isAttachedToWindow()){mapView.updateDevices(mapSources());return;}render();home.ensureDetail();
   if((selected==MAP)&&mapObjectChosen&&extra!=null&&mapData==null&&arr(extra,"plans").length()>0){
    JSONArray plans=arr(extra,"plans");long choice=0;
    for(int i=0;i<plans.length();i++)if(plans.optJSONObject(i).optLong("id")==planId)choice=planId;
    if(choice>0)openPlan(choice);else{mapObjectChosen=false;planId=0;render();}
   }
  },false);
 }
 boolean favorite(String id){for(int i=0;i<sources.length();i++)if(id.equals(sources.optString(i)))return true;return false;}
 LinearLayout card(String title){return cardIn(content,title);}
 LinearLayout cardIn(LinearLayout parent,String title){
  LinearLayout c=vertical();c.setBackground(surface(false));c.setElevation(0);c.setPadding(dp(16),dp(12),dp(16),dp(12));
  LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(-1,-2);p.bottomMargin=dp(10);parent.addView(c,p);
  if(!title.isEmpty()){TextView h=text(title,18,TEXT);h.setTypeface(null,Typeface.BOLD);h.setPadding(0,0,0,dp(6));c.addView(h);}return c;
 }
 String rubles(Object v){return energy!=null&&"RUB".equals(energy.optString("currency"))&&v instanceof Number&&Double.isFinite(((Number)v).doubleValue())?number(v)+" ₽":"—";}
 String number(Object v){return v instanceof Number&&Double.isFinite(((Number)v).doubleValue())?NumberFormat.getNumberInstance(new Locale("ru")).format(v):"—";}
 String val(JSONObject o,String k){return o==null||o.isNull(k)?"—":o.optString(k);}
 void caption(LinearLayout c,String s){TextView t=text(s,13,MUTED);t.setPadding(0,dp(4),0,dp(4));c.addView(t);}
 void metric(LinearLayout c,String label,String value){
  LinearLayout tile=vertical();tile.setBackground(surface(true));tile.setPadding(dp(12),dp(8),dp(12),dp(8));LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(-1,-2);p.topMargin=dp(6);c.addView(tile,p);
  tile.addView(text(label,12,MUTED));TextView v=text(value,22,TEXT);v.setTypeface(null,Typeface.BOLD);tile.addView(v);
 }
 void render(){
  if(content==null||token==null||home.dragging())return;
  cameraWall.resetForRender();
  int y=scroll==null?0:scroll.getScrollY();sectionTitle.setText(PAGES[tab]);sectionTitle.setVisibility(tab==HOME||tab==CAMERAS?View.GONE:View.VISIBLE);content.removeAllViews();
  if(!optionalError.isEmpty())caption(card("Раздел пока недоступен"),optionalError);
  else switch(tab){
   case HOME:home.render();break;
   case YANDEX:renderYandex();break;
   case OVERVIEW:renderOverview();break;
   case DEVICES:case FAVORITES:renderDevices();break;
   case ENERGY:renderEnergy();break;
   case CLIMATE:renderCatalog("climate");break;
   case MAP:renderMap();break;
   case AUTOMATION:renderAutomation();break;
   case INTEGRATIONS:renderModules();break;
   case CAMERAS:renderCameras();break;
   case EVENTS:renderEvents();break;
   case DIAGNOSTICS:renderDiagnostics();break;
   case SETTINGS:renderSettings();break;
  }
  if(scroll!=null)scroll.post(()->scroll.scrollTo(0,y));
 }
 boolean widget(String id){JSONArray a=arr(obj(preferences,"prefs"),"widgets");for(int i=0;i<a.length();i++)if(id.equals(a.optString(i)))return false;return true;}
 void renderOverview(){
  if(widget("obsOverviewMain")){
  LinearLayout c=card("Центр управления");caption(c,"Ваш дом · доступные устройства");
  int on=0;for(int i=0;i<devices.length();i++){JSONObject d=devices.optJSONObject(i);if(d!=null&&d.optBoolean("online")&&d.optBoolean("fresh"))on++;}
  metric(c,"Устройств",String.valueOf(devices.length()));metric(c,"В сети",String.valueOf(on));metric(c,"Нет свежих данных",String.valueOf(devices.length()-on));
  if(energy!=null){String root=energy.optString("root_id");JSONArray meters=arr(energy,"devices");
   for(int i=0;i<meters.length();i++){JSONObject m=meters.optJSONObject(i);if(m!=null&&root.equals(m.optString("id"))){JSONObject today=obj(obj(m,"periods"),"today");LinearLayout e=card("Энергия · основной ввод");metric(e,"Сегодня",number(today.opt("kwh"))+" кВт·ч");metric(e,"Стоимость",rubles(today.opt("estimated_cost")));e.addView(button("Энергомониторинг →",()->selectPage(ENERGY)));break;}}
  }
  }
  if(widget("obsOverviewExtra")){LinearLayout quick=card("Быстрый доступ");quick.addView(button("Устройства →",()->selectPage(DEVICES)));quick.addView(button("Климат →",()->selectPage(CLIMATE)));quick.addView(button("Интеграции →",()->selectPage(INTEGRATIONS)));if(admin()){quick.addView(button("Карта дома →",()->selectPage(MAP)));quick.addView(button("Камеры →",()->selectPage(CAMERAS)));}
  }
  if(widget("favoriteHome")){LinearLayout fav=card("Избранное");boolean any=false;for(int i=0;i<devices.length();i++){JSONObject d=devices.optJSONObject(i);if(d!=null&&favorite(d.optString("id"))){deviceCard(fav,d);any=true;}}
  if(!any)caption(fav,"Добавьте устройства в избранное.");
  }
  if(widget("overviewRoomsSection")){LinearLayout rooms=card("Помещения");Map<String,Integer> counts=new TreeMap<>();for(int i=0;i<devices.length();i++){JSONObject d=devices.optJSONObject(i);if(d==null)continue;String n=d.optString("location");if(n.isEmpty())n="Без помещения";counts.put(n,counts.getOrDefault(n,0)+1);}
  for(Map.Entry<String,Integer> entry:counts.entrySet()){final String name=entry.getKey();rooms.addView(button(name+" · "+entry.getValue(),()->{search="";filter="room:"+name;selectPage(DEVICES);}));}
  if(counts.isEmpty())caption(rooms,"Нет доступных помещений.");}
  if(preferences!=null&&preferences.optBoolean("writable"))content.addView(button("Настроить виджеты",()->editors.preferences()));
 }
 void renderDeviceSettings(){
  if(!admin())return;
  LinearLayout tools=card("Устройства и карточки");
  tools.addView(button("Поиск устройств в сети",()->scanDevices()));
  tools.addView(button("+ Добавить устройство",()->scanDevices()));
  tools.addView(button("Добавить Tuya вручную",()->addDevice(null)));
  tools.addView(button("Найти устройства Zigbee через шлюз",()->refreshZigbee()));
  tools.addView(button("Поиск ESPHome",()->scanEspHome()));
  tools.addView(button("Поиск через Edge",()->edgeRequest("nodes","","","",0)));
  tools.addView(button("+ Добавить ESPHome",()->addEspHome(null)));
  caption(tools,"Tuya Wi-Fi: поиск выполняется сервером в разрешённой сети. Zigbee добавляется через шлюз.");
 }
 JSONArray edgeSavedRows=new JSONArray();
 boolean edgeListFailed;
 void clearEdgeList(){edgeSavedRows=new JSONArray();edgeListFailed=false;if("Edge".equals(filter))filter="";}
 void renderDevices(){
  LinearLayout tools=card("");
  EditText query=new EditText(this);query.setSingleLine(true);query.setTextColor(TEXT);query.setHintTextColor(MUTED);query.setHint("Поиск по имени или помещению");query.setText(search);tools.addView(query);
  Button f=button(filter.isEmpty()?"Все устройства":filter.startsWith("room:")?filter.substring(5):filter,()->{
   String[] labels={"Все устройства","Wi-Fi","Zigbee","Яндекс","ESPHome","В сети","Нет свежих данных"};String[] values={"","wifi","zigbee","yandex","esphome","online","offline"};
   ArrayList<String> ll=new ArrayList<>(Arrays.asList(labels)),vv=new ArrayList<>(Arrays.asList(values));
   if(tab==DEVICES&&admin()){ll.add("Edge");vv.add("Edge");}
   JSONArray groups=arr(obj(preferences,"prefs"),"groups");for(int i=0;i<groups.length();i++){JSONObject g=groups.optJSONObject(i);if(g!=null){ll.add("Группа: "+g.optString("name"));vv.add("group:"+g.optString("id"));}}
   new AlertDialog.Builder(this).setTitle("Фильтр").setItems(ll.toArray(new String[0]),(d,w)->{filter=vv.get(w);render();}).show();
  });tools.addView(f);results=vertical();content.addView(results);
  query.addTextChangedListener(new TextWatcher(){public void beforeTextChanged(CharSequence s,int st,int count,int after){}public void onTextChanged(CharSequence s,int st,int before,int count){search=s.toString();renderDeviceList();}public void afterTextChanged(Editable e){}});
  renderDeviceList();
 }
 void refreshZigbee(){
  if(!admin()||busy||token==null)return;
  ArrayList<String> ids=new ArrayList<>(),names=new ArrayList<>();
  for(int i=0;i<devices.length();i++){
   JSONObject d=devices.optJSONObject(i);if(d==null||!"gateway".equals(d.optString("kind")))continue;
   String source=d.optString("id");if(!source.startsWith("wifi:"))continue;
   ids.add(source.substring(5));names.add(d.optString("name"));
  }
  if(ids.isEmpty()){new AlertDialog.Builder(this).setTitle("Zigbee").setMessage("Нет зарегистрированных шлюзов. Сначала добавьте шлюз.").setPositiveButton("Закрыть",null).show();return;}
  final int g=generation;
  new AlertDialog.Builder(this).setTitle("Обновить список подключённых устройств").setItems(names.toArray(new String[0]),(d,w)->{
   if(g!=generation||!admin()||busy||token==null)return;
   try{
    Api client=api;String t=token;JSONObject body=new JSONObject().put("gateway_id",ids.get(w));JSONObject[] out=new JSONObject[1];
    request(()->out[0]=client.post("/zigbee/refresh",t,body),()->{
     status.setText("Шлюз подтвердил "+out[0].optInt("found")+" устройств. Режим сопряжения не включался.");load();
    },false);
   }catch(JSONException e){status.setText("Некорректный шлюз");}
  }).setNegativeButton("Отмена",null).show();
 }
 String discoveryState(JSONObject d){
  JSONObject r=d.optJSONObject("registry");return r==null?"unknown":r.optString("state","unknown");
 }
 String discoveryStatus(JSONObject d){
  switch(discoveryState(d)){
   case "added":return "Уже добавлено";
   case "address_changed":return "Изменился адрес";
   case "address_conflict":return "Конфликт адресов";
   case "new":return "Новое";
   default:return "Не идентифицировано";
  }
 }
 void pickDiscovery(JSONObject d,boolean esp){
  if(!admin()||!visible)return;
  String s=discoveryState(d);
  if("added".equals(s)||"address_conflict".equals(s)||"address_changed".equals(s)){
   status.setText(discoveryStatus(d)+" · "+d.optString("address"));return;
  }
  if(esp)addEspHome(d);else addDevice(d);
 }
 int edgeSearchGeneration;
 void edgeRequest(String action,String node,String id,String mac,int attempt){
  if(action.equals("nodes")&&attempt==0)edgeSearchGeneration++;
  final int epoch=edgeSearchGeneration;
  if(!admin()||!visible||token==null)return;
  final int g=generation;
  if(busy){
   if(attempt<40)handler.postDelayed(()->{if(g==generation&&epoch==edgeSearchGeneration)edgeRequest(action,node,id,mac,attempt+1);},3000);
   return;
  }
  final Api client=api;final String t=token;final JSONObject[] out=new JSONObject[1];
  request(()->out[0]=client.post("/edge/discovery",t,new JSONObject().put("action",action).put("node",node).put("id",id).put("mac",mac)),()->{
   if(!visible||!admin()||g!=generation||epoch!=edgeSearchGeneration)return;
   JSONObject data=out[0];String state=data.optString("state"),task=data.optString("id");
   if(action.equals("nodes")){
    JSONArray nodes=arr(data,"nodes");ArrayList<String> labels=new ArrayList<>(),ids=new ArrayList<>();
    for(int i=0;i<nodes.length();i++){JSONObject n=nodes.optJSONObject(i);if(n==null||"revoked".equals(n.optString("status")))continue;
     ids.add(n.optString("node"));labels.add(n.optString("site")+" · "+n.optString("node")+("recent".equals(n.optString("status"))?"":" · нет связи"));}
    if(ids.isEmpty()){status.setText("Нет доступных узлов Edge");return;}
    status.setText("Выберите объект");
    new AlertDialog.Builder(this).setTitle("Вспомогательные серверы").setItems(labels.toArray(new String[0]),(d,w)->{
     String n=ids.get(w);new AlertDialog.Builder(this).setTitle(n).setItems(new String[]{"Поиск DHCP и ARP","Добавленные устройства"},(a,i)->{if(g==generation&&epoch==edgeSearchGeneration)edgeRequest(i==0?"start":"saved",n,"","",0);}).show();
    }).setNegativeButton("Закрыть",null).show();return;
   }
   if(state.equals("pending")&&attempt<35){
    status.setText(node+" · ожидание ответа Edge…");
    handler.postDelayed(()->{if(g==generation&&epoch==edgeSearchGeneration)edgeRequest("result",node,task,"",attempt+1);},5000);return;
   }
   if(state.equals("saved")&&!action.equals("saved")){status.setText("Сохранено в реестре Edge");edgeSavedRows=new JSONArray();edgeRequest("result",node,id,"",0);return;}
   if(!state.equals("saved")&&!state.equals("ready")){status.setText(state.equals("offline")?"Нет связи с Edge":"Поиск недоступен. Проверьте Edge и повторите.");return;}
   JSONArray devices=arr(data,"devices");ArrayList<String> names=new ArrayList<>();
   for(int i=0;i<devices.length();i++){
    JSONObject r=devices.optJSONObject(i);String s=r.optString("state");
    JSONObject info=r.optJSONObject("identity");
    String host=r.optString("name"),hint=info==null?"":info.optString("hint");
    String vendor=info==null?"":info.optString("network_vendor");
    String title=hint.isEmpty()?(host.isEmpty()?r.optString("model"):host):hint;
    String details=hint.isEmpty()?"":"\n"+info.optString("source");
    if(!vendor.isEmpty())details+="\nСетевой модуль · "+vendor;
    if(!host.isEmpty()&&!host.equals(title))details+="\nИмя в сети · "+host;
    names.add(("added".equals(s)?"Уже добавлено":"new".equals(s)?"Новое":"address_changed".equals(s)?"Изменился адрес":"Конфликт адресов")+" · "+title+details+"\n"+r.optString("ip")+" · "+r.optString("mac"));
   }
   status.setText(node+" · устройств: "+names.size()+(names.size()>=128?" · лимит снимка":""));
   new AlertDialog.Builder(this).setTitle(node+" · "+names.size()).setItems(names.toArray(new String[0]),(d,w)->{
    JSONObject r=devices.optJSONObject(w);String s=r.optString("state");if(g!=generation||epoch!=edgeSearchGeneration)return;
    if(!s.equals("new")&&!s.equals("address_changed")){
     new AlertDialog.Builder(this).setTitle(s.equals("added")?"Уже добавлено":"Конфликт адресов").setMessage(names.get(w)+"\n"+r.optString("site")+" · "+r.optString("node")+" · "+r.optString("protocol")).setPositiveButton("Закрыть",null).show();return;
    }
    new AlertDialog.Builder(this).setMessage(names.get(w)).setPositiveButton(s.equals("new")?"Добавить в реестр":"Обновить адрес",(a,i)->{if(g==generation&&epoch==edgeSearchGeneration)edgeRequest(s.equals("new")?"add":"update",node,task,r.optString("mac"),0);}).setNegativeButton("Отмена",null).show();
   }).setNegativeButton("Закрыть",null).show();
  },false);
 }
 void scanEspHome(){
  if(!admin()||busy||token==null)return;Api client=api;String t=token;JSONObject[] out=new JSONObject[1];
  request(()->out[0]=client.post("/esphome/discover",t,new JSONObject()),()->{
   if(!visible||!admin())return;
   JSONArray rows=arr(out[0],"devices");ArrayList<JSONObject> devicesFound=new ArrayList<>();ArrayList<String> names=new ArrayList<>();
   for(int i=0;i<rows.length();i++){JSONObject n=rows.optJSONObject(i);if(n!=null&&n.optInt("api_port")>0){devicesFound.add(n);names.add(discoveryStatus(n)+" · "+n.optString("name")+" · "+n.optString("address"));}}
   if(devicesFound.isEmpty()){new AlertDialog.Builder(this).setTitle("ESPHome").setMessage("Не получены объявления Native API. Можно добавить адрес вручную.").setPositiveButton("Вручную",(d,w)->addEspHome(null)).setNegativeButton("Закрыть",null).show();return;}
   new AlertDialog.Builder(this).setTitle("ESPHome · неподтверждённые узлы").setItems(names.toArray(new String[0]),(d,w)->pickDiscovery(devicesFound.get(w),true)).setNegativeButton("Закрыть",null).show();
  },false);
 }
 void addEspHome(JSONObject candidate){
  if(!admin()||busy||token==null)return;final int g=generation;
  LinearLayout fields=vertical();fields.setPadding(dp(20),dp(8),dp(20),dp(12));
  EditText ip=new EditText(this),port=new EditText(this),key=new EditText(this);
  ip.setHint("IPv4");port.setHint("Порт Native API");key.setHint("Ключ шифрования Base64");
  for(EditText e:new EditText[]{ip,port,key}){e.setSingleLine(true);e.setSaveEnabled(false);fields.addView(e);}
  port.setInputType(InputType.TYPE_CLASS_NUMBER);key.setInputType(InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_PASSWORD);
  port.setText(candidate==null?"6053":String.valueOf(candidate.optInt("api_port",6053)));if(candidate!=null)ip.setText(candidate.optString("address"));
  TextView hint=text("Только ESPHome Native API с шифрованием. Регистрация не разрешает переключение реле.",14,MUTED);fields.addView(hint);
  AlertDialog dialog=new AlertDialog.Builder(this).setTitle("Добавить ESPHome").setView(fields).setNegativeButton("Отмена",null).setPositiveButton("Добавить",null).create();
  dialog.setOnDismissListener(d->key.setText(""));
  dialog.setOnShowListener(d->dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener(v->{
   if(g!=generation||!admin()||token==null||busy)return;
   try{
    String address=ip.getText().toString().trim(),secret=key.getText().toString().trim();int p=Integer.parseInt(port.getText().toString());
    if(!address.matches("[0-9]{1,3}(\\.[0-9]{1,3}){3}")||p<1||p>65535||!secret.matches("[A-Za-z0-9+/]{43}=")||android.util.Base64.decode(secret,android.util.Base64.DEFAULT).length!=32)throw new IllegalArgumentException();
    JSONObject body=new JSONObject().put("address",address).put("port",p).put("key",secret);Api client=api;String t=token;key.setText("");dialog.dismiss();
    request(()->client.post("/esphome/add",t,body),()->{status.setText("ESPHome зарегистрирован · только чтение");load();},false);
   }catch(Exception ex){hint.setText("Проверьте IPv4, порт и ключ Base64 (32 байта).");}
  }));dialog.show();
 }
 void scanDevices(){
  if(!admin()||busy||token==null)return;
  final Api client=api;final String t=token;final JSONObject[] out=new JSONObject[1];
  final int g=generation;busy=true;status.setText("Поиск устройств в сети…");
  executor.execute(()->{try{out[0]=client.post("/devices/scan",t,new JSONObject());handler.post(()->{
   if(g!=generation)return;busy=false;
   if(!visible||!admin())return;status.setText("Поиск завершён");
   JSONArray rows=arr(out[0],"devices");ArrayList<JSONObject> found=new ArrayList<>();ArrayList<String> labels=new ArrayList<>();
   for(int i=0;i<rows.length();i++){JSONObject d=rows.optJSONObject(i);if(d==null)continue;
    JSONObject hint=d.optJSONObject("driver_hint");found.add(d);labels.add(discoveryStatus(d)+" · "+d.optString("id")+" · "+d.optString("address")+" · Tuya "+d.optString("version")+(hint!=null&&!hint.isNull("id")?"\nВозможный драйвер: "+hint.optString("title"):""));
   }
   if(found.isEmpty()){new AlertDialog.Builder(this).setTitle("Поиск устройств").setMessage("За 8 секунд не получено объявлений Tuya 3.4/3.5. Устройство может быть в другой сети или не передавать объявления.").setPositiveButton("Добавить вручную",(d,w)->addDevice(null)).setNegativeButton("Закрыть",null).show();return;}
   new AlertDialog.Builder(this).setTitle("Найдено: "+found.size()+" · неподтверждённые устройства").setItems(labels.toArray(new String[0]),(d,w)->pickDiscovery(found.get(w),false)).setNeutralButton("Добавить вручную",(d,w)->addDevice(null)).setNegativeButton("Закрыть",null).show();
  });}catch(Exception e){handler.post(()->{if(g!=generation)return;busy=false;
    if(e instanceof Api.Failure&&((Api.Failure)e).status==401){entryScreen("Сессия истекла. Войдите заново.");return;}
    String message=e instanceof Api.Failure&&((Api.Failure)e).status==404?"Обновите сервер до Core 1.1.27 для поиска устройств.":e instanceof Api.Failure&&((Api.Failure)e).status==409?"Пассивный поиск занят. Повторите позже.":error(e);
    status.setText(message);
   });}});
 }
 void addDevice(JSONObject candidate){
  if(!admin()||busy||token==null)return;
  final int g=generation;
  LinearLayout form=vertical();form.setPadding(dp(20),dp(8),dp(20),dp(12));
  EditText id=new EditText(this),name=new EditText(this),address=new EditText(this),key=new EditText(this);
  EditText[] fields={id,name,address,key};String[] hints={"ID устройства Tuya","Название устройства","IPv4-адрес","Локальный ключ (16 байт, необязательно)"};
  for(int i=0;i<fields.length;i++){EditText e=fields[i];e.setSingleLine(true);e.setSaveEnabled(false);e.setHint(hints[i]);form.addView(e);}
  key.setInputType(InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_PASSWORD);
  if(candidate!=null){id.setText(candidate.optString("id"));name.setText(candidate.optString("name",candidate.optString("id")));address.setText(candidate.optString("address"));if(candidate.optBoolean("edge_route")){id.setEnabled(false);address.setEnabled(false);}}
  Spinner version=new Spinner(this);ArrayAdapter<String> versions=new ArrayAdapter<>(this,android.R.layout.simple_spinner_dropdown_item,new String[]{"3.4","3.5"});version.setAdapter(versions);version.setSelection(candidate!=null&&candidate.optString("version").equals("3.5")?1:0);form.addView(version);
  TextView hint=text("Регистрация не подтверждает связь или профиль и не даёт разрешения на управление. Уже существующие ID и адреса не заменяются.",14,MUTED);form.addView(hint);
  ScrollView wrap=new ScrollView(this);wrap.addView(form);
  AlertDialog dialog=new AlertDialog.Builder(this).setTitle("Добавить Tuya Wi-Fi").setView(wrap).setNegativeButton("Отмена",null).setPositiveButton("Добавить",null).create();
  dialog.setOnDismissListener(d->key.setText(""));
  dialog.setOnShowListener(d->dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener(v->{
   if(g!=generation||busy||!admin()||token==null)return;
   String did=id.getText().toString().trim(),label=name.getText().toString().trim(),ip=address.getText().toString().trim(),secret=key.getText().toString();
   if(!did.matches("[A-Za-z0-9_-]{1,128}")||label.isEmpty()||label.length()>100||!ip.matches("[0-9]{1,3}(\\.[0-9]{1,3}){3}")||!secret.isEmpty()&&secret.getBytes(java.nio.charset.StandardCharsets.UTF_8).length!=16){hint.setText("Проверьте ID, название, IPv4 и длину ключа (16 байт).");return;}
   try{
    JSONObject body=new JSONObject().put("id",did).put("name",label).put("address",ip).put("version",version.getSelectedItem().toString()).put("local_key",secret);
    final Api client=api;final String t=token;key.setText("");dialog.dismiss();
    request(()->client.post("/devices/add",t,body),()->{status.setText("Устройство зарегистрировано. Связь ещё не подтверждена.");load();},false);
   }catch(JSONException ex){hint.setText("Некорректные данные.");}
  }));dialog.show();
 }
 void renderDeviceList(){
  if(results==null||home.dragging())return;results.removeAllViews();ArrayList<JSONObject> visibleDevices=new ArrayList<>();String q=search.toLowerCase(Locale.ROOT).trim();
  java.util.HashSet<String> edgeNative=new java.util.HashSet<>();java.util.HashMap<String,String> edgeSearchHints=new java.util.HashMap<>();
  if(admin())for(int i=0;i<edgeSavedRows.length();i++){JSONObject r=edgeSavedRows.optJSONObject(i);if(r!=null&&r.optBoolean("route_approved")&&r.optString("native_device_id").matches("[A-Za-z0-9_-]{1,128}")){String source="wifi:"+r.optString("native_device_id");edgeNative.add(source);edgeSearchHints.put(source," Edge "+r.optString("ip")+" "+r.optString("mac")+" "+r.optString("site"));}}
  java.util.HashSet<String> nativeIds=new java.util.HashSet<>();
  for(int i=0;i<devices.length();i++){JSONObject d=devices.optJSONObject(i);if(d==null)continue;
   String id=d.optString("id"),name=d.optString("name"),room=d.optString("location"),transport=d.optString("transport");nativeIds.add(id);if(room.isEmpty())room="Без помещения";
   boolean online=d.optBoolean("fresh")&&d.optBoolean("online");
   if(tab==FAVORITES&&!favorite(id))continue;
   if(!q.isEmpty()&&!(name+" "+room+" "+transport+edgeSearchHints.getOrDefault(id,"")).toLowerCase(Locale.ROOT).contains(q))continue;
   if(!filter.isEmpty()&&!(filter.equals(transport)||filter.equals("Edge")&&edgeNative.contains(id)||filter.equals("room:"+room)||filter.equals(online?"online":"offline")||filter.startsWith("group:")&&editors.inGroup(filter.substring(6),id)))continue;
   visibleDevices.add(d);
  }
  // Registry entries do not participate in the control, ordering or favorites paths.
  boolean showEdge=tab==DEVICES&&admin()&&token!=null&&(filter.isEmpty()||"Edge".equals(filter));
  if(!visibleDevices.isEmpty()||!showEdge)home.grid(results,visibleDevices,"Нет устройств по выбранному фильтру.");
  if(!showEdge)return;
  if(edgeListFailed){caption(results,"Реестр Edge недоступен. Обновите список.");return;}
  int count=0;
  for(int i=0;i<edgeSavedRows.length();i++){
   JSONObject row=edgeSavedRows.optJSONObject(i);if(row==null)continue;
   JSONObject info=row.optJSONObject("identity");
   String hint=info==null?"":info.optString("hint"),vendor=info==null?"":info.optString("network_vendor");
   String name=row.optString("name"),model=row.optString("model"),mac=row.optString("mac"),ip=row.optString("ip");
   String site=row.optString("site"),node=row.optString("node"),protocol=row.optString("protocol");
   String did=row.optString("native_device_id");boolean approved=row.optBoolean("route_approved")&&did.matches("[A-Za-z0-9_-]{1,128}");
   if(approved&&nativeIds.contains("wifi:"+did))continue;
   String title=!hint.isEmpty()?hint:!name.isEmpty()?name:!model.isEmpty()?model:mac;
   if(!q.isEmpty()&&!("Edge "+name+" "+model+" "+hint+" "+vendor+" "+mac+" "+ip+" "+site+" "+node+" "+protocol).toLowerCase(Locale.ROOT).contains(q))continue;
   if(count++==0)caption(results,"Edge · обнаруженные устройства");
   LinearLayout c=cardIn(results,title);
   caption(c,site+" · "+node+" · "+protocol.toUpperCase(Locale.ROOT));
   caption(c,ip+" · "+mac);
   if(!name.isEmpty()&&!title.equals(name))caption(c,"Имя в сети · "+name);
   if(!vendor.isEmpty())caption(c,"Сетевой модуль · "+vendor);
   if(!hint.isEmpty()&&!info.optString("source").isEmpty())caption(c,info.optString("source"));
   if(approved){
    caption(c,"Адресный маршрут Tuya разрешён. Требуется подтверждение ID, ключа и протокола.");
    final int g=generation;
    c.addView(button("Подключить Tuya Wi-Fi",()->{if(g!=generation||!admin()||token==null||busy)return;try{addDevice(new JSONObject().put("id",did).put("name",title).put("address",ip).put("edge_route",true));}catch(JSONException e){status.setText("Некорректная привязка");}}));
   }else caption(c,"DHCP/ARP: протокол не подтверждён, управление пока недоступно.");
  }
  if(count==0&&visibleDevices.isEmpty())caption(results,"Нет устройств по выбранному фильтру.");
 }
 void deviceArt(LinearLayout c,JSONObject d){deviceArt(c,DeviceArtwork.type(d));}
 void deviceArt(LinearLayout c,String type){
  ImageView image=new ImageView(this);image.setImageResource(DeviceArtwork.resource(this,type));image.setScaleType(ImageView.ScaleType.FIT_CENTER);image.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
  c.addView(image,0,new LinearLayout.LayoutParams(dp(56),dp(56)));
 }
 void deviceCard(LinearLayout parent,JSONObject d){
  String id=d.optString("id");LinearLayout c=cardIn(parent,d.optString("name","Устройство"));boolean fresh=d.optBoolean("fresh"),online=d.optBoolean("online")&&fresh;
  deviceArt(c,d);
  TextView state=text((online?"●  В сети":"●  Нет свежих данных")+" · "+d.optString("transport"),13,online?0xff8ee3b5:MUTED);c.addView(state);
  String loc=d.optString("location");if(!loc.isEmpty())caption(c,loc);
  JSONArray metrics=arr(d,"metrics");if(fresh)for(int k=0;k<metrics.length();k++){JSONObject m=metrics.optJSONObject(k);if(m!=null)metric(c,m.optString("label"),number(m.opt("value"))+" "+m.optString("unit"));}
  Object relay=d.opt("relay");JSONObject actions=d.optJSONObject("actions");
  if(relay instanceof Boolean){boolean current=(Boolean)relay;caption(c,fresh?(current?"Реле включено":"Реле выключено"):"Состояние реле устарело");if(fresh&&online&&actions!=null&&actions.optBoolean("switch"))c.addView(button(current?"Выключить…":"Включить…",()->confirmSwitch(id,d.optString("name"),current)));else caption(c,!mobileControl?"Мобильное управление отключено или нет прав":!online?"Устройство недоступно или показания устарели":"Управление не разрешено для этого устройства");}
  LinearLayout row=new LinearLayout(this);
  if(!id.startsWith("esphome:"))row.addView(button(favorite(id)?"★":"☆",()->changeFavorite(id)),new LinearLayout.LayoutParams(dp(58),dp(48)));
  if(admin()&&(id.startsWith("wifi:")||id.startsWith("zigbee:")||id.startsWith("yandex:"))&&preferences!=null&&preferences.optBoolean("writable"))row.addView(button("✎",()->editors.label(d)),new LinearLayout.LayoutParams(dp(48),dp(48)));
  row.addView(button("Подробнее",()->showDevice(d)),new LinearLayout.LayoutParams(0,dp(48),1));c.addView(row);
 }
 void openDeviceHistory(JSONObject d){
  if(busy||token==null)return;String id=d.optString("id");String domain=id.startsWith("wifi:")?"energy":"climate";
  String wanted=id.startsWith("wifi:")?id.substring(5):id;
  Api server=api;String t=token;JSONObject[] reply=new JSONObject[1];
  request(()->reply[0]=server.get("/"+domain,t),()->{
   JSONArray found=arr(reply[0],"devices");JSONObject match=null;
   for(int i=0;i<found.length();i++){JSONObject item=found.optJSONObject(i);if(item!=null&&wanted.equals(item.optString("id"))){match=item;break;}}
   if(match==null){status.setText("История для устройства недоступна");return;}
   final JSONObject selected=match;ArrayList<JSONObject> metrics=new ArrayList<>();ArrayList<String> labels=new ArrayList<>();
   JSONArray m=arr(match,"metrics");for(int i=0;i<m.length();i++){JSONObject item=m.optJSONObject(i);if(item!=null&&item.optBoolean("has_data")){metrics.add(item);labels.add(item.optString("label"));}}
   status.setText("● На связи · "+user);
   if(metrics.isEmpty()){new AlertDialog.Builder(this).setMessage("История пока не накоплена.").setPositiveButton("Закрыть",null).show();return;}
   new AlertDialog.Builder(this).setTitle("История · "+selected.optString("name")).setItems(labels.toArray(new String[0]),(x,w)->choosePeriod(domain,selected,metrics.get(w))).show();
  },false);
 }
 void showDevice(JSONObject d){
  String id=d.optString("id");StringBuilder b=new StringBuilder(d.optString("transport")+" · "+(d.optBoolean("fresh")?"Свежие данные":"Нет свежих данных"));
  b.append("\n").append(d.optString("location"));b.append("\nТип: ").append(d.optString("kind"));
  if(d.optBoolean("fresh")){JSONArray m=arr(d,"metrics");for(int i=0;i<m.length();i++){JSONObject x=m.optJSONObject(i);if(x!=null)b.append("\n").append(x.optString("label")).append(": ").append(number(x.opt("value"))).append(" ").append(x.optString("unit"));}}
  AlertDialog.Builder dialog=new AlertDialog.Builder(this).setTitle(d.optString("name")).setIcon(DeviceArtwork.resource(this,DeviceArtwork.type(d))).setMessage(b.toString()).setPositiveButton("Закрыть",null);
  if("climate".equals(d.optString("kind")))dialog.setNeutralButton("История",(a,w)->openDeviceHistory(d));
  else if(Arrays.asList("metering_breaker","smart_meter","three_phase_meter").contains(d.optString("kind")))dialog.setNeutralButton("История",(a,w)->openDeviceHistory(d));
  else if(owner&&id.startsWith("yandex:")&&d.optString("kind").startsWith("devices.types.smart_speaker.yandex.station"))dialog.setNeutralButton("Управление",(a,w)->yandexDeviceControl(id.substring(7),d.optString("name")));
  dialog.show();
 }
 void setEnergyPeriod(String period){
  if(busy||token==null||energy==null)return;
  String id=energy.optString("root_id","");if(id.isEmpty())return;
  final JSONObject[] out=new JSONObject[1];Api a=api;String t=token;
  request(()->out[0]=a.get("/energy/history?did="+Uri.encode(id)+"&metric=usage&period="+period,t),()->{
   energyPeriod=period;energyGraph=out[0];render();
  },false);
 }
 void renderEnergy(){
  if(energy==null){caption(content,"Обновите данные энергомониторинга.");return;}
  LinearLayout summary=card("Энергомонитор");
  JSONObject tariff=obj(obj(preferences,"prefs"),"tariff"),dual=obj(tariff,"dual");
  String mode=tariff.optString("mode","single");
  metric(summary,"Режим тарифа","dual".equals(mode)?"Двухтарифный":"Однотарифный");
  JSONArray meters=arr(energy,"devices");JSONObject root=null;
  String rootId=energy.optString("root_id","");
  for(int i=0;i<meters.length();i++){JSONObject d=meters.optJSONObject(i);if(d!=null&&rootId.equals(d.optString("id")))root=d;}
  if(root==null&&meters.length()==1)root=meters.optJSONObject(0);
  JSONObject costs=root==null?new JSONObject():obj(root,"periods");
  String[] costKeys={"today","week","month","year"},costLabels={"За сутки","За неделю","За месяц","За год"};
  for(int i=0;i<costKeys.length;i++){
   JSONObject period=costs.optJSONObject(costKeys[i]);
   Object value=period==null?null:period.opt("estimated_cost");
   metric(summary,costLabels[i],value instanceof Number?rubles(value):"Нет данных");
  }
  if(admin())summary.addView(button("Настроить тарифы и энергомонитор",()->editors.preferences()));
  LinearLayout graph=card("График потребления");
  LinearLayout periodsBar=new LinearLayout(this);String[] labels={"Сутки","Неделя","Месяц","Год"},keys={"day","week","month","year"};
  for(int i=0;i<keys.length;i++){final String period=keys[i];Button b=button(labels[i],()->setEnergyPeriod(period));b.setTextSize(12);b.setMinHeight(dp(44));b.setMinimumHeight(dp(44));b.setPadding(dp(3),0,dp(3),0);if(period.equals(energyPeriod))b.setTextColor(GOLD);LinearLayout.LayoutParams lp=new LinearLayout.LayoutParams(0,dp(44),1);lp.leftMargin=dp(4);lp.rightMargin=dp(4);periodsBar.addView(b,lp);}LinearLayout.LayoutParams periodsParams=new LinearLayout.LayoutParams(-1,-2);periodsParams.bottomMargin=dp(12);graph.addView(periodsBar,periodsParams);
  if(energyGraph!=null)graph.addView(new HistoryPlot(this,energyGraph,"кВт·ч"),new LinearLayout.LayoutParams(-1,dp(250)));
  else caption(graph,"История потребления пока недоступна.");
  if(root!=null){
   LinearLayout meter=card("Вводной счётчик");
   deviceArt(meter,root);
   JSONObject periods=obj(root,"periods");
   String[] meterKeys={"today","month","year"},meterLabels={"Сегодня","Месяц","Год"};
   for(int i=0;i<meterKeys.length;i++){JSONObject p=periods.optJSONObject(meterKeys[i]);if(p!=null)metric(meter,meterLabels[i],number(p.opt("kwh"))+" кВт·ч");}
  }
 }
 void renderCatalog(String domain){
  JSONArray a=arr(catalog,"devices");
  if(a.length()==0){caption(content,catalog==null?"Обновите данные.":"Нет доступных датчиков.");return;}
  for(int i=0;i<a.length();i++){JSONObject d=a.optJSONObject(i);if(d==null)continue;LinearLayout c=card(d.optString("name"));if("climate".equals(domain))deviceArt(c,"climate");else deviceArt(c,d);JSONArray ms=arr(d,"metrics");
   for(int j=0;j<ms.length();j++){JSONObject m=ms.optJSONObject(j);if(m==null)continue;
    if(!m.isNull("current"))metric(c,m.optString("label"),number(m.opt("current"))+" "+m.optString("unit"));
    if(m.optBoolean("has_data"))c.addView(button(m.optString("label")+" · График →",()->choosePeriod(domain,d,m)));else caption(c,m.optString("label")+" · пока нет истории");
   }
  }
 }
 void choosePeriod(String domain,JSONObject d,JSONObject metric){
  if(busy)return;String[] labels={"24 часа","7 дней","30 дней","365 дней"},periods={"day","week","month","year"};
  new AlertDialog.Builder(this).setTitle(metric.optString("label")).setItems(labels,(a,w)->{
   final JSONObject[] out=new JSONObject[1];Api server=api;String t=token;
   String path="/"+domain+"/history?did="+Uri.encode(d.optString("id"))+"&metric="+Uri.encode(metric.optString("id"))+"&period="+periods[w];
   request(()->out[0]=server.get(path,t),()->{
    status.setText("●  На связи · "+user);JSONObject data=out[0];LinearLayout panel=vertical();panel.setPadding(dp(16),dp(8),dp(16),dp(8));
    JSONObject sum=obj(data,"summary");caption(panel,"Измерений: "+sum.optInt("count")+" · "+labels[w]);caption(panel,"Мин. "+number(sum.opt("min"))+" · макс. "+number(sum.opt("max"))+" · среднее "+number(sum.opt("average"))+" "+metric.optString("unit"));
    panel.addView(new HistoryPlot(this,data,metric.optString("unit")),new LinearLayout.LayoutParams(-1,dp(250)));
    new AlertDialog.Builder(this).setTitle(d.optString("name")+" · "+metric.optString("label")).setView(panel).setPositiveButton("Закрыть",null).show();
   },false);
  }).show();
 }
 JSONArray mapSources(){JSONArray rows=new JSONArray();for(int i=0;i<devices.length();i++)rows.put(devices.optJSONObject(i));if(admin())for(int i=0;i<mapCameras.length();i++)rows.put(mapCameras.optJSONObject(i));return rows;}
 // Poll the small revision list independently of the slower telemetry cycle.
 boolean checkingPlans;
 final Runnable planPoll=new Runnable(){public void run(){
  if(!visible)return;
  handler.postDelayed(this,5000);
  if(tab!=MAP||!admin()||token==null||busy||checkingPlans||cameraDialog!=null||mapPopupVisible||extra==null)return;
  final int g=generation;final Api client=api;final String auth=token;
  final JSONObject before=extra,plan=mapData;
  checkingPlans=true;
  executor.execute(()->{
   try{
    JSONObject list=client.get("/site-plans",auth);
    handler.post(()->{
     checkingPlans=false;
     if(g!=generation||!visible||tab!=MAP||busy||extra!=before||mapData!=plan||cameraDialog!=null||mapPopupVisible)return;
     if(mapView!=null&&mapView.draggingMarker())return;
     if(!before.toString().equals(list.toString()))load();
    });
   }catch(Exception e){
    handler.post(()->{
     checkingPlans=false;
     if(g!=generation||tab!=MAP||!visible||busy)return;
     if(e instanceof Api.Failure&&((Api.Failure)e).status==401){entryScreen("Сессия истекла. Разблокируйте вход.");return;}
     if(e instanceof Api.Failure&&((Api.Failure)e).status==403){extra=null;mapData=null;render();}
     status.setText("Не удалось обновить планы. "+error(e));
    });
   }
  });
 }};
 boolean canMoveMarker(){
  return tab==MAP&&admin()&&token!=null&&extra!=null&&extra.optBoolean("writable")&&extra.optBoolean("marker_move")
    &&mapObjectChosen&&mapData!=null&&planId>0&&mapData.optLong("id")==planId&&mapData.optLong("revision")>0;
 }
 void moveMarker(MapCanvas view,String marker,float x,float y){
  if(!visible||view!=mapView||!canMoveMarker()||marker.isEmpty())return;
  if(busy){Toast.makeText(this,"Идёт обновление. Повторите перемещение.",Toast.LENGTH_SHORT).show();return;}
  final Api client=api;final String auth=token;final long id=planId,revision=mapData.optLong("revision");
  final String[] message={null};
  request(()->{
   JSONObject body=new JSONObject().put("id",id).put("revision",revision).put("marker",marker).put("x",x).put("y",y);
   try{
    JSONObject saved=client.post("/site-plans/move",auth,body);
    if(saved.optLong("id")!=id||saved.optLong("revision")<revision)message[0]="Сохранение не подтверждено";
   }catch(Exception e){
    if(e instanceof Api.Failure&&((Api.Failure)e).status==401)throw e;
    message[0]=e instanceof Api.Failure&&((Api.Failure)e).status==409?
      "План изменился. Проверьте положение метки после обновления.":"Перемещение не подтверждено. "+error(e);
   }
  },()->{
   if(message[0]!=null)Toast.makeText(this,message[0],Toast.LENGTH_LONG).show();
   if(tab==MAP&&planId==id)mapData=null;
   load();
  },true);
 }
 void renderMap(){
  mapView=null;
  JSONArray plans=arr(extra,"plans");
  if(plans.length()==0){caption(card("План дома"),extra==null?"Загрузка…":"Нет сохранённого плана. Настройте его в веб-интерфейсе.");return;}
  if(!mapObjectChosen){
   addSpacedButton(card("Планы"),"Выбрать объект",()->chooseMapPopup(arr(extra,"plans")));
   chooseMapPopup(plans);
   return;
  }
  LinearLayout map=card("");
  addSpacedButton(map,"← Квартира / Участок",()->{if(!busy)chooseMapPopup(arr(extra,"plans"));});
  addSpacedButton(map,"Выбрать постройку / этаж",()->chooseMapObject(arr(extra,"plans"),mapSpace));
  if(mapData==null){caption(map,"Загрузка плана…");return;}
  MapCanvas view=new MapCanvas(this,arr(mapData,"objects"),mapSources(),d->showDevice(d),this::openMapCameraMarker);
  mapView=view;
  caption(map,mapData.optString("name"));
  if(canMoveMarker()){
   CheckBox edit=new CheckBox(this);edit.setText("Перемещать метки перетаскиванием");edit.setTextColor(TEXT);
   edit.setOnCheckedChangeListener((button,checked)->{
    if(checked)view.setMover((marker,x,y)->moveMarker(view,marker,x,y));
    else view.setMover(null);
   });
   map.addView(edit);
  }
  int height=Math.max(320,Math.min(580,getResources().getConfiguration().screenHeightDp-250));
  map.addView(view,new LinearLayout.LayoutParams(-1,dp(height)));
  map.addView(button("Вписать",()->view.post(()->{view.fit();view.invalidate();})));
 }
 // A plan camera is map metadata. A tap never guesses a physical camera from its label.
 void openMapCameraMarker(JSONObject marker){
  if(tab!=MAP||!admin()||token==null||!visible||mapView==null||!mapView.isAttachedToWindow()||!"camera".equals(marker.optString("kind")))return;
  String source=marker.optString("device");
  if(!source.isEmpty()){
   if(source.matches("camera:cam_[0-9a-f]{32}")){
    for(int i=0;i<mapCameras.length();i++){
     JSONObject row=mapCameras.optJSONObject(i);
     if(row!=null&&source.equals(row.optString("id"))&&row.optBoolean("enabled")){
      openCameraVideo(source.substring(7),row.optString("name","Камера"),true,false);return;
     }
    }
   }
   Toast.makeText(this,"Привязанная камера недоступна. Проверьте её в разделе «Камеры» и обновите план.",Toast.LENGTH_LONG).show();
   return;
  }
  JSONArray rows=videoRows();
  if(rows.length()==0){Toast.makeText(this,"Метка не привязана. Нет доступных камер для просмотра.",Toast.LENGTH_LONG).show();return;}
  // Temporary choice opens an authorized stream; persistent bindings are still edited in Web.
  final int g=generation;final String auth=token;final long plan=planId;
  LinearLayout choices=vertical();choices.setPadding(dp(16),dp(8),dp(16),dp(8));
  caption(choices,"Значок не привязан к камере. Выберите трансляцию для просмотра. Для постоянной привязки используйте редактор плана в Web.");
  ScrollView list=new ScrollView(this);list.addView(choices);
  AlertDialog dialog=new AlertDialog.Builder(this).setTitle("Выбор камеры").setView(list).setNegativeButton("Закрыть",null).create();
  closeCameraDialog();cameraDialog=dialog;
  for(int i=0;i<rows.length();i++){
   JSONObject row=rows.optJSONObject(i);if(row==null)continue;
   final String id=row.optString("id"),name=row.optString("name","Камера");
   addSpacedButton(choices,name+" · Онлайн",()->{
    if(cameraDialog!=dialog||g!=generation||tab!=MAP||planId!=plan||!visible||!admin()||!auth.equals(token)||!canViewVideo(id))return;
    dialog.dismiss();openCameraVideo(id,name,true,false);
   });
  }
  dialog.setOnDismissListener(ignored->{if(cameraDialog==dialog)cameraDialog=null;});dialog.show();
 }
 boolean mapPopupVisible=false;
 void chooseMapPopup(JSONArray plans){
  if(mapPopupVisible)return;mapPopupVisible=true;
  LinearLayout choices=vertical();choices.setPadding(dp(8),dp(8),dp(8),dp(8));
  android.widget.PopupWindow popup=new android.widget.PopupWindow(choices,dp(200),-2,true);
  choices.setBackground(surface(false));popup.setBackgroundDrawable(surface(false));popup.setOutsideTouchable(true);popup.setElevation(dp(8));
  addSpacedButton(choices,"Квартира",()->{popup.dismiss();chooseMapObject(plans,"Квартира");});
  addSpacedButton(choices,"Участок",()->{popup.dismiss();chooseMapObject(plans,"Участок");});
  popup.setOnDismissListener(()->mapPopupVisible=false);
  View anchor=bottomNav!=null?bottomNav:root;
  anchor.post(()->{if(tab==MAP&&mapPopupVisible&&anchor.getWindowToken()!=null)popup.showAtLocation(anchor,Gravity.BOTTOM|Gravity.LEFT,dp(12),dp(78));else mapPopupVisible=false;});
 }
 void chooseMapObject(JSONArray plans,String space){
  ArrayList<Long> ids=new ArrayList<>();ArrayList<String> names=new ArrayList<>();
  for(int i=0;i<plans.length();i++){
   JSONObject p=plans.optJSONObject(i);if(p==null||p.optLong("id")<=0)continue;
   String name=p.optString("name","");String lower=name.toLowerCase(java.util.Locale.ROOT);
   boolean apartment=lower.contains("квартир")||lower.contains("apartment");
   if(apartment=="Квартира".equals(space)){ids.add(p.optLong("id"));names.add(name);}
  }
  if(ids.isEmpty()){new AlertDialog.Builder(this).setTitle(space).setMessage("Для этого объекта пока нет планов. Добавьте план в веб-интерфейсе.").setPositiveButton("OK",null).show();return;}
  // Always allow explicit selection of the available building or floor, even if there is only one plan.
  if(ids.size()==1){mapSpace=space;mapObjectChosen=true;openPlan(ids.get(0));return;}
  new AlertDialog.Builder(this).setTitle(space+" · планы и этажи")
   .setItems(names.toArray(new String[0]),(d,i)->{mapSpace=space;mapObjectChosen=true;openPlan(ids.get(i));})
   .setNegativeButton("Назад",null).show();
 }
 void chooseMapSpace(JSONArray plans){
  // Existing plan IDs remain authoritative; grouping never renames or migrates saved plans.
  ArrayList<String> spaces=new ArrayList<>();ArrayList<ArrayList<Long>> ids=new ArrayList<>();
  ArrayList<ArrayList<String>> names=new ArrayList<>();
  for(int i=0;i<plans.length();i++){
   JSONObject p=plans.optJSONObject(i);if(p==null||p.optLong("id")<=0)continue;
   String name=p.optString("name","");String lower=name.toLowerCase(java.util.Locale.ROOT);
   String space=(lower.contains("квартир")||lower.contains("apartment"))?"Квартира":"Дача";
   int at=spaces.indexOf(space);
   if(at<0){at=spaces.size();spaces.add(space);ids.add(new ArrayList<Long>());names.add(new ArrayList<String>());}
   ids.get(at).add(p.optLong("id"));names.get(at).add(name);
  }
  if(spaces.isEmpty())return;
  new AlertDialog.Builder(this).setTitle("Мои объекты").setItems(spaces.toArray(new String[0]),(dialog,selected)->{
   ArrayList<Long> selectedIds=ids.get(selected);ArrayList<String> selectedNames=names.get(selected);
   new AlertDialog.Builder(this).setTitle(spaces.get(selected)+" · планы и этажи")
    .setItems(selectedNames.toArray(new String[0]),(d,i)->openPlan(selectedIds.get(i)))
    .setNegativeButton("Назад",(d,i)->chooseMapSpace(plans)).show();
  }).show();
 }
 void openPlan(long id){
  if(busy||(tab!=MAP)||id<=0)return;Api a=api;String t=token;JSONObject[] out=new JSONObject[1];
  request(()->out[0]=a.get("/site-plans/"+id,t),()->{if(tab!=MAP){load();return;}planId=id;mapData=out[0];status.setText("●  На связи · "+user);render();},false);
 }
 void renderAutomation(){
  if(extra==null){caption(content,"Загрузка автоматизаций…");return;}
  caption(card("Автоматизация"),"Уведомления, сценарии и расписания. Исполнительные расписания защищены.");
  editors.rules("Уведомления","alerts",arr(obj(extra,"alerts"),"rules"));
  editors.rules("Составные правила","compound-alerts",arr(obj(extra,"compound"),"rules"));
  editors.rules("Сценарии (симуляция)","scenario-preview",arr(obj(extra,"scenarios"),"scenarios"));
  if("admin".equals(user))editors.rules("Расписания","action-schedules",arr(obj(extra,"schedules"),"rules"));
  if(extra.optBoolean("writable")&&obj(extra,"alerts").optInt("unread")>0)content.addView(button("Отметить все уведомления прочитанными",()->editors.ack()));
  showRules("Последние уведомления",arr(obj(extra,"alerts"),"events"));
  showRules("Журнал составных правил",arr(obj(extra,"compound"),"events"));
  showRules("Выполнение расписаний",arr(obj(extra,"schedules"),"runs"));
 }
 void showRules(String title,JSONArray a){
  LinearLayout c=card(title);if(a.length()==0){caption(c,"Нет записей");return;}
  for(int i=0;i<a.length();i++){JSONObject r=a.optJSONObject(i);if(r==null)continue;LinearLayout row=cardIn(c,r.optString("name","Событие"));if(r.has("enabled"))caption(row,r.optInt("enabled")==1||r.optBoolean("enabled")?"Включено":"Выключено");
   for(String key:new String[]{"time","state","status","message","kind","logic"})if(!r.isNull(key))caption(row,r.optString(key));
   if(r.has("physical"))caption(row,r.optBoolean("physical")?"Режим: исполнительное расписание":"Режим: симуляция");
  }
 }
 void renderModules(){
  card("Яндекс").addView(button("Открыть интеграцию →",()->selectPage(YANDEX)));
  JSONArray a=arr(extra,"modules");if(a.length()==0){caption(content,"Загрузка интеграций…");return;}
  for(int i=0;i<a.length();i++){JSONObject m=a.optJSONObject(i);if(m==null)continue;LinearLayout c=card(m.optString("name"));caption(c,"builtin".equals(m.optString("mode"))?"Встроен":"Ограниченные возможности");JSONArray caps=arr(m,"capabilities");
   for(int j=0;j<caps.length();j++)caption(c,capability(caps.optString(j)));
   if("frigate".equals(m.optString("id"))){caption(c,"Внешний видеомодуль");if(admin())c.addView(button("Открыть камеры →",()->selectPage(CAMERAS)));c.addView(button("Камеры · проверить связь",()->frigateCheck()));c.addView(button("Найти камеры в локальной сети",()->onvifDiscover()));c.addView(button("Проверить зарегистрированные камеры",()->cameraVerifyRegistry()));c.addView(button("Проверить новую камеру",()->cameraVerifyDraft()));}else c.addView(button("Устройства →",()->{filter="";search="";selectPage(DEVICES);}));
  }
 }
 boolean cameraPage(){return tab==CAMERAS||tab==INTEGRATIONS;}
 final CameraWall cameraWall=new CameraWall(this);
 void renderCameras(){cameraWall.render();}
 void cameraPtzFromLive(JSONObject row){cameraPtz(row,true);}
 void cameraPtz(JSONObject row){cameraPtz(row,false);}
 void cameraPtz(JSONObject row,boolean overlay){
  if(!admin()||token==null||!visible||busy||!cameraPage()||extra==null||!extra.optBoolean("ptz_control_enabled"))return;
  if(!overlay)closeCameraDialog();final AlertDialog parent=overlay?cameraDialog:null;final int g=generation;final Api client=api;final String auth=token,id=row.optString("id");
  LinearLayout panel=vertical();panel.setPadding(dp(16),dp(10),dp(16),dp(10));
  EditText port=new EditText(this),login=new EditText(this),password=new EditText(this);port.setInputType(android.text.InputType.TYPE_CLASS_NUMBER);port.setText("80");port.setHint("Порт ONVIF");login.setSingleLine(true);login.setHint("Логин ONVIF");password.setSingleLine(true);password.setInputType(android.text.InputType.TYPE_CLASS_TEXT|android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD);password.setHint("Пароль ONVIF");
  final boolean hik="hcnetsdk".equals(row.optString("ptz_protocol"));
  if(!hik){panel.addView(port);panel.addView(login);panel.addView(password);}TextView info=text(hik?"Hikvision · удерживайте кнопку для движения.":"Каждая команда — один подтверждённый шаг. Проверьте положение после ответа.",14,MUTED);panel.addView(info);
  AlertDialog dialog=new AlertDialog.Builder(this).setTitle("PTZ · "+row.optString("name","Камера")).setView(panel).setNegativeButton("Закрыть",null).create();
  final PtzHold hold=hik?new PtzHold(this,row,()->dialog.isShowing()&&visible&&admin()&&generation==g&&auth.equals(token)):null;
  java.util.ArrayList<Button> buttons=new java.util.ArrayList<>();boolean[] running={false};AlertDialog[] confirmation={null};
  String[] directions={"left","right","up","down","zoom_in","zoom_out"},labels={"←","→","↑","↓","Зум +","Зум −"};
  for(int i=0;i<directions.length;i++){
   final String direction=directions[i],label=labels[i];
   Button b=button(label,()->{
    if(running[0]||confirmation[0]!=null||cameraDialog!=(overlay?parent:dialog)||!visible||!admin()||generation!=g||!auth.equals(token))return;
    final int pn;try{pn=Integer.parseInt(port.getText().toString());if(pn<1||pn>65535||(!hik&&(login.length()==0||password.length()==0)))throw new Exception();}catch(Exception e){info.setText("Укажите порт и действующие данные ONVIF.");return;}
    AlertDialog ask=new AlertDialog.Builder(this).setTitle("Подтверждение PTZ").setMessage("Выполнить один шаг "+label+"?").setNegativeButton("Отмена",null).setPositiveButton("Выполнить",(ignored,w)->{
     if(running[0]||cameraDialog!=(overlay?parent:dialog)||!visible||!admin()||generation!=g||!auth.equals(token))return;
     final JSONObject body;try{body=new JSONObject().put("id",id).put("revision",row.optLong("revision")).put("onvif_port",pn).put("username",login.getText().toString()).put("password",password.getText().toString()).put("direction",direction).put("confirmed",true);}catch(JSONException e){return;}
     password.setText("");running[0]=true;for(Button x:buttons)x.setEnabled(false);info.setText(hik?"Hikvision · выполнение…":"Проверка профиля и команда…");
     executor.execute(()->{String message;try{JSONObject r=client.post("/cameras/ptz",auth,body);message=r.optBoolean("acknowledged")?"Запрос подтверждён. Проверьте положение камеры.":"Результат неизвестен — проверьте камеру.";}catch(Exception e){message="Команда не подтверждена. Проверьте положение перед повтором.";}finally{body.remove("password");}
      final String result=message;handler.post(()->{if(cameraDialog==(overlay?parent:dialog)&&visible&&admin()&&generation==g&&auth.equals(token)){running[0]=false;for(Button x:buttons)x.setEnabled(true);info.setText(result);}});
     });
    }).create();
    confirmation[0]=ask;ask.setOnDismissListener(ignored->{if(confirmation[0]==ask)confirmation[0]=null;});ask.show();
   });if(hold!=null)hold.bind(b,direction);buttons.add(b);panel.addView(b);
  }
  dialog.setOnDismissListener(ignored->{if(hold!=null)hold.close();if(confirmation[0]!=null)confirmation[0].dismiss();login.setText("");password.setText("");if(!overlay&&cameraDialog==dialog)cameraDialog=null;});
  if(!overlay)cameraDialog=dialog;else if(parent!=null)parent.setOnDismissListener(ignored->{dialog.dismiss();if(livePreview!=null)livePreview.close();});dialog.show();
 }
 AlertDialog cameraDialog;
 void closeCameraDialog(){if(livePreview!=null)livePreview.close();if(videoPreview!=null)videoPreview.close();if(snapshotPreview!=null)snapshotPreview.close();if(cameraDialog!=null){AlertDialog old=cameraDialog;cameraDialog=null;old.dismiss();}}
 String cameraDiscoveryLabel(JSONObject item){
  ArrayList<String> ways=new ArrayList<>();String protocol=item.optString("protocol");
  if(item.optBoolean("sadp")||"sadp".equals(protocol)){String kind=item.optString("device_kind");ways.add("SADP "+item.optString("model")+" · "+("ipc".equals(kind)?"IP-камера":"recorder".equals(kind)?"Регистратор":"intercom_or_access".equals(kind)?"Домофон / СКУД":"Тип не определён"));if(item.optInt("sdk_port")>0)ways.add("SDK "+item.optInt("sdk_port"));}
  if(!item.optString("mac").isEmpty())ways.add("MAC "+item.optString("mac"));
  if("onvif".equals(protocol))ways.add("ONVIF "+item.optInt("onvif_port",80));
  if("ssdp".equals(protocol)||item.optBoolean("ssdp"))ways.add("SSDP");
  if("mdns".equals(protocol)||item.optBoolean("mdns"))ways.add("mDNS RTSP");
  String[] keys={"rtsp_ports","rtsp_open_ports","mjpeg_ports","http_camera_ports","rtmp_open_ports","vendor_open_ports"};
  String[] labels={"Ответ RTSP","Открытый RTSP-порт","HTTP multipart (возможный MJPEG)","HTTP-признаки камеры","Открытый RTMP-порт","Фирменные порты"};
  for(int i=0;i<keys.length;i++){JSONArray ports=item.optJSONArray(keys[i]);if(ports==null)continue;ArrayList<String> valid=new ArrayList<>();for(int j=0;j<ports.length()&&j<16;j++){int port=ports.optInt(j);if(port>0&&port<=65535)valid.add(String.valueOf(port));}if(!valid.isEmpty())ways.add(labels[i]+" "+android.text.TextUtils.join(", ",valid));}
  return ways.isEmpty()?"Способ обнаружения неизвестен":android.text.TextUtils.join(" · ",ways);
 }
 String cameraRegistryLabel(JSONObject item){
  String state=item.optString("registry_status");JSONArray rows=arr(item,"registered_cameras");
  String label="added".equals(state)?"✓ Уже добавлено":"archived".equals(state)?"В архиве":"new".equals(state)?"Новое устройство":"Статус реестра неизвестен";
  for(int i=0;i<rows.length();i++){JSONObject c=rows.optJSONObject(i);if(c!=null)label+=" · "+c.optString("name")+":"+c.optInt("port")+(c.optBoolean("archived")?" (архив)":c.optBoolean("enabled")?"":" (отключена)");}
  return label;
 }
 void renderDiscoveryGroup(LinearLayout panel,ArrayList<JSONObject> rows){
  panel.removeAllViews();if(rows.isEmpty())caption(panel,"Нет устройств в этой категории.");
  for(JSONObject item:rows){String label="arp_cache".equals(item.optString("source"))?"MAC "+item.optString("mac")+" · тип и связь не подтверждены":cameraDiscoveryLabel(item);panel.addView(text(item.optString("address")+" · "+label,14,MUTED));if("added".equals(item.optString("registry_status")))panel.addView(text(cameraRegistryLabel(item),14,0xff21844a));else if(!"arp_cache".equals(item.optString("source"))&&item.optString("address").matches("[0-9]{1,3}(\\.[0-9]{1,3}){3}"))panel.addView(button("Добавить камеру · "+item.optString("address"),()->cameraAddDiscovered(item)));else panel.addView(text(cameraRegistryLabel(item),14,TEXT));}
 }
 void cameraAddDiscovered(JSONObject item){
  if(busy||!admin()||token==null||!visible||!cameraPage())return;
  String ip=item.optString("address");if(!ip.matches("[0-9]{1,3}(\\.[0-9]{1,3}){3}"))return;
  closeCameraDialog();LinearLayout panel=vertical();panel.setPadding(dp(20),dp(14),dp(20),dp(14));
  caption(panel,"Адрес: "+ip+" · Укажите путь RTSP камеры. Для Hikvision часто /Streaming/Channels/101.");
  EditText name=new EditText(this);name.setSingleLine(true);name.setHint("Название");name.setText(item.optString("model","Камера "+ip));panel.addView(name);
  EditText port=new EditText(this);port.setSingleLine(true);port.setInputType(android.text.InputType.TYPE_CLASS_NUMBER);port.setHint("RTSP-порт");port.setText("554");panel.addView(port);
  EditText path=new EditText(this);path.setSingleLine(true);path.setHint("Основной RTSP-путь");path.setText("/Streaming/Channels/101");panel.addView(path);
  EditText sub=new EditText(this);sub.setSingleLine(true);sub.setHint("Дополнительный путь (необязательно)");panel.addView(sub);
  EditText login=new EditText(this);login.setSingleLine(true);login.setHint("Логин камеры");login.setSaveEnabled(false);panel.addView(login);
  EditText password=new EditText(this);password.setSingleLine(true);password.setInputType(android.text.InputType.TYPE_CLASS_TEXT|android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD);password.setHint("Пароль камеры");password.setSaveEnabled(false);panel.addView(password);
  TextView info=text("При сохранении HomeAiServer передаст настройки в Frigate и запросит его перезапуск. Просмотр и запись всех камер кратковременно прервутся.",14,MUTED);panel.addView(info);
  ScrollView scroll=new ScrollView(this);scroll.addView(panel);
  AlertDialog dialog=new AlertDialog.Builder(this).setTitle("Добавить камеру").setView(scroll).setNegativeButton("Отмена",null).setPositiveButton("Сохранить",null).create();
  cameraDialog=dialog;final int g=generation;final boolean[] refreshOnClose={false};
  dialog.setOnDismissListener(x->{password.setText("");login.setText("");if(cameraDialog==dialog){cameraDialog=null;if(refreshOnClose[0]&&g==generation&&visible&&admin()&&cameraPage())load();}});
  dialog.setOnShowListener(x->dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener(v->{
   if(busy||cameraDialog!=dialog||g!=generation||!visible||!admin()||token==null)return;
   String title=name.getText().toString().trim(),main=path.getText().toString().trim(),extra=sub.getText().toString().trim();
   int n;try{n=Integer.parseInt(port.getText().toString().trim());}catch(Exception e){n=0;}
   if(title.isEmpty()||n<1||n>65535||!main.startsWith("/")||main.startsWith("//")||(!extra.isEmpty()&&(!extra.startsWith("/")||extra.startsWith("//")))){info.setText("Проверьте название, порт и RTSP-пути.");return;}
   JSONObject body=new JSONObject();try{body.put("id","");body.put("revision",0);body.put("name",title);body.put("address",ip);body.put("port",n);body.put("main_path",main);body.put("sub_path",extra);body.put("username",login.getText().toString());body.put("password",password.getText().toString());body.put("enabled",true);body.put("mode","off");body.put("days",7);body.put("transport","rtsp_tcp");}catch(Exception e){info.setText("Не удалось подготовить параметры.");return;}
   final Api client=api;final String auth=token;busy=true;info.setText("Сохранение и синхронизация…");
   dialog.getButton(AlertDialog.BUTTON_POSITIVE).setEnabled(false);dialog.getButton(AlertDialog.BUTTON_NEGATIVE).setEnabled(false);dialog.setCancelable(false);
   executor.execute(()->{String message;JSONObject saved=null;boolean uncertain=false;try{
    JSONObject result=client.post("/cameras",auth,body);
    if(CameraSyncStatus.validTarget(result.optString("id"),result.optLong("revision",-1))){saved=result;message="Камера сохранена. "+cameraSyncState(result).message;}
    else{uncertain=true;message="Сохранение не подтверждено. Проверьте реестр перед повторным добавлением.";}
   }catch(Api.Failure e){
    uncertain=e.status!=400;
    message=uncertain?"Сохранение не подтверждено. Проверьте реестр перед повторным добавлением.":"Сервер отклонил параметры камеры. Проверьте введённые данные.";
   }catch(Exception e){uncertain=true;message="Ответ не получен. Проверьте реестр перед повторным добавлением.";}
   finally{body.remove("password");body.remove("username");}
    final JSONObject accepted=saved;final boolean inspect=uncertain||accepted!=null;final String result=message;
    handler.post(()->{
     if(g!=generation||client!=api||!auth.equals(token))return;busy=false;
     if(cameraDialog!=dialog||!visible){if(inspect&&visible&&cameraPage()&&admin())load();return;}
     info.setText(result);dialog.setCancelable(true);
     Button positive=dialog.getButton(AlertDialog.BUTTON_POSITIVE),negative=dialog.getButton(AlertDialog.BUTTON_NEGATIVE);
     positive.setEnabled(true);negative.setEnabled(true);
     if(inspect){
      refreshOnClose[0]=true;password.setText("");login.setText("");
      for(EditText field:new EditText[]{name,port,path,sub,login,password})field.setEnabled(false);
      if(accepted!=null&&cameraSyncRetryable(accepted)){
       positive.setText("Повторить синхронизацию");positive.setOnClickListener(click->cameraRetrySync(accepted));negative.setText("Закрыть");
      }else{positive.setText("Закрыть");positive.setOnClickListener(click->dialog.dismiss());negative.setVisibility(View.GONE);}
     }
    });});
  }));
  dialog.show();
 }
 private static Boolean cameraSyncFlag(JSONObject row,String key){Object value=row.opt(key);return value instanceof Boolean?(Boolean)value:null;}
 static CameraSyncStatus.State cameraSyncState(JSONObject row){return CameraSyncStatus.from(cameraSyncFlag(row,"pending"),cameraSyncFlag(row,"restart_required"),cameraSyncFlag(row,"restart_requested"));}
 static boolean cameraSyncIncomplete(JSONObject row){return Boolean.TRUE.equals(cameraSyncFlag(row,"pending"))||Boolean.TRUE.equals(cameraSyncFlag(row,"restart_required"));}
 static boolean cameraSyncRetryable(JSONObject row){return CameraSyncStatus.retryable(row.optString("id"),row.optLong("revision",-1),cameraSyncFlag(row,"pending"),cameraSyncFlag(row,"restart_required"));}
 void cameraRetrySync(JSONObject row){
  if(busy||!admin()||token==null||!visible||!cameraPage()||!cameraSyncRetryable(row))return;
  final Api client=api;final String auth=token,id=row.optString("id");final long revision=row.optLong("revision",-1);final int g=generation;
  final JSONObject body;try{body=new JSONObject().put("id",id).put("revision",revision);}catch(JSONException e){return;}
  closeCameraDialog();final boolean[] refreshOnClose={false};
  AlertDialog dialog=new AlertDialog.Builder(this).setTitle("Синхронизация камеры · "+row.optString("name","Камера"))
   .setMessage(cameraSyncState(row).message+"\n\nПовторить синхронизацию сохранённых параметров? Если потребуется перезапуск Frigate, просмотр и запись всех камер кратковременно прервутся.")
   .setNegativeButton("Отмена",null).setPositiveButton("Повторить",null).create();
  cameraDialog=dialog;dialog.setOnDismissListener(x->{if(cameraDialog==dialog){cameraDialog=null;if(refreshOnClose[0]&&g==generation&&visible&&admin()&&cameraPage())load();}});
  dialog.setOnShowListener(x->dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener(v->{
   if(busy||cameraDialog!=dialog||g!=generation||client!=api||!auth.equals(token)||!visible||!admin())return;
   busy=true;refreshOnClose[0]=true;dialog.setCancelable(false);dialog.setMessage("Синхронизация…");
   dialog.getButton(AlertDialog.BUTTON_POSITIVE).setEnabled(false);dialog.getButton(AlertDialog.BUTTON_NEGATIVE).setEnabled(false);
   executor.execute(()->{String message;
    try{JSONObject result=client.post("/cameras/apply",auth,body);message=id.equals(result.optString("id"))&&revision==result.optLong("revision",-1)?cameraSyncState(result).message:"Ответ о синхронизации не подтверждён. Обновите список камер.";}
    catch(Exception e){message="Синхронизация не подтверждена. Обновите список камер перед повтором.";}
    final String result=message;handler.post(()->{
     if(g!=generation||client!=api||!auth.equals(token))return;busy=false;
     if(cameraDialog!=dialog||!visible){if(visible&&cameraPage()&&admin())load();return;}
     dialog.setMessage(result);dialog.setCancelable(true);Button positive=dialog.getButton(AlertDialog.BUTTON_POSITIVE);
     positive.setEnabled(true);positive.setText("Закрыть");positive.setOnClickListener(click->dialog.dismiss());dialog.getButton(AlertDialog.BUTTON_NEGATIVE).setVisibility(View.GONE);
    });
   });
  }));dialog.show();
 }
 void onvifDiscover(){
  if(busy||!admin()||token==null)return;Api client=api;String auth=token;JSONObject[] result={null};int g=generation;
  request(()->result[0]=client.post("/cameras/discover",auth,new JSONObject()),()->{
   if(!cameraPage()||result[0]==null||g!=generation||!visible||!admin())return;
   JSONArray rows=arr(result[0],"devices");closeCameraDialog();LinearLayout panel=vertical();panel.setPadding(dp(20),dp(14),dp(20),dp(14));
   ArrayList<JSONObject> cameras=new ArrayList<>(),possible=new ArrayList<>(),other=new ArrayList<>();
   JSONArray streams=arr(result[0],"stream_candidates"),neighbors=arr(result[0],"other_hosts");
   for(int i=0;i<streams.length();i++){JSONObject item=streams.optJSONObject(i);if(item!=null)possible.add(item);}
   for(int i=0;i<neighbors.length();i++){JSONObject item=neighbors.optJSONObject(i);if(item!=null)other.add(item);}
   for(int i=0;i<rows.length();i++){JSONObject item=rows.optJSONObject(i);if(item==null)continue;String cls=item.optString("classification"),proto=item.optString("protocol");if("other".equals(cls)||"lan_hint".equals(proto)||"intercom_or_access".equals(item.optString("device_kind")))other.add(item);else if("stream_candidate".equals(cls)||(cls.isEmpty()&&Arrays.asList("rtsp","mjpeg","http_camera","mdns").contains(proto)))possible.add(item);else cameras.add(item);}
   JSONObject scan=result[0].optJSONObject("lan_scan");
   panel.addView(text("Видео не проверено"+(scan!=null&&scan.optBoolean("partial")?" · поиск неполный":""),16,TEXT));
   LinearLayout results=vertical();
   panel.addView(button("Камеры и регистраторы ("+cameras.size()+")",()->renderDiscoveryGroup(results,cameras)));
   panel.addView(button("Возможные видеопотоки ("+possible.size()+")",()->renderDiscoveryGroup(results,possible)));
   panel.addView(button("Другие устройства ("+other.size()+")",()->renderDiscoveryGroup(results,other)));
   panel.addView(results);renderDiscoveryGroup(results,cameras);
   ScrollView scroll=new ScrollView(this);scroll.addView(panel);AlertDialog dialog=new AlertDialog.Builder(this).setTitle("Поиск камер").setView(scroll).setNegativeButton("Закрыть",null).create();
   cameraDialog=dialog;dialog.setOnDismissListener(x->{if(cameraDialog==dialog)cameraDialog=null;});dialog.show();
  },false);
 }
 void cameraVerifyRegistry(){
  if(busy||!admin()||token==null||!visible)return;
  Api client=api;String auth=token;int g=generation;JSONObject[] data={null};
  request(()->data[0]=client.get("/cameras",auth),()->{
   if(g!=generation||!visible||!admin()||!cameraPage()||data[0]==null)return;
   closeCameraDialog();LinearLayout panel=vertical();panel.setPadding(dp(20),dp(14),dp(20),dp(14));
   caption(panel,"Проверка видеопотока использует сохранённые параметры и не меняет настройки. Если автоматическая синхронизация не завершилась, её можно повторить отдельно.");
   JSONArray rows=arr(data[0],"cameras");
   for(int i=0;i<rows.length();i++){
    JSONObject row=rows.optJSONObject(i);if(row==null||!row.optString("id").matches("cam_[0-9a-f]{32}"))continue;
    panel.addView(button(row.optString("name")+" · "+row.optString("address")+":"+row.optInt("port"),()->cameraVerifySaved(row)));
    if(cameraSyncIncomplete(row))caption(panel,cameraSyncState(row).message);
    if(cameraSyncRetryable(row))panel.addView(button("Повторить синхронизацию · "+row.optString("name","Камера"),()->cameraRetrySync(row)));
   }
   if(rows.length()==0)caption(panel,"Камеры не зарегистрированы.");
   ScrollView scroll=new ScrollView(this);scroll.addView(panel);AlertDialog dialog=new AlertDialog.Builder(this).setTitle("Проверка видеопотоков").setView(scroll).setNegativeButton("Закрыть",null).create();
   cameraDialog=dialog;dialog.setOnDismissListener(x->{if(cameraDialog==dialog)cameraDialog=null;});dialog.show();
  },false);
 }
 void cameraVerifySaved(JSONObject row){
  if(busy||!admin()||token==null||!visible||!cameraPage())return;
  final Api client=api;final String auth=token;final int g=generation;final JSONObject body=new JSONObject();
  try{for(String k:new String[]{"id","revision","address","port","transport","main_path","sub_path"})body.put(k,row.get(k));}catch(JSONException e){return;}
  cameraVerifyRequest(row.optString("name"),body,client,auth,g);
 }
 void cameraVerifyDraft(){
  if(busy||!admin()||token==null||!visible||!cameraPage())return;
  closeCameraDialog();LinearLayout panel=vertical();panel.setPadding(dp(20),dp(14),dp(20),dp(14));
  caption(panel,"Введите параметры камеры. Проверка не создаёт запись и не изменяет Frigate.");
  EditText address=new EditText(this);address.setSingleLine(true);address.setHint("IPv4 камеры");address.setInputType(android.text.InputType.TYPE_CLASS_PHONE);panel.addView(address);
  EditText port=new EditText(this);port.setSingleLine(true);port.setHint("Порт");port.setInputType(android.text.InputType.TYPE_CLASS_NUMBER);port.setText("554");panel.addView(port);
  String[] transports={"rtsp_tcp","rtsp_udp","rtmp","http_flv","http_mjpeg"};
  Spinner transport=new Spinner(this);ArrayAdapter<String> choices=new ArrayAdapter<>(this,android.R.layout.simple_spinner_item,new String[]{"RTSP TCP","RTSP UDP","RTMP","HTTP FLV","HTTP MJPEG"});choices.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);transport.setAdapter(choices);panel.addView(transport);
  EditText main=new EditText(this);main.setSingleLine(true);main.setHint("Основной путь /…");panel.addView(main);
  EditText sub=new EditText(this);sub.setSingleLine(true);sub.setHint("Дополнительный путь (необязательно)");panel.addView(sub);
  EditText user=new EditText(this);user.setSingleLine(true);user.setHint("Логин камеры");user.setSaveEnabled(false);panel.addView(user);
  EditText password=new EditText(this);password.setSingleLine(true);password.setInputType(android.text.InputType.TYPE_CLASS_TEXT|android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD);password.setHint("Пароль камеры");password.setSaveEnabled(false);panel.addView(password);
  TextView info=text("",14,MUTED);panel.addView(info);
  ScrollView scroll=new ScrollView(this);scroll.addView(panel);AlertDialog dialog=new AlertDialog.Builder(this).setTitle("Проверить новую камеру").setView(scroll).setNegativeButton("Закрыть",null).create();
  final int g=generation;cameraDialog=dialog;
  panel.addView(button("Проверить видеопотоки",()->{
   if(cameraDialog!=dialog||g!=generation||busy||!visible||!admin()||token==null||!cameraPage())return;
   try{
    int p=Integer.parseInt(port.getText().toString().trim());String ip=address.getText().toString().trim(),a=main.getText().toString(),b=sub.getText().toString();
    if(p<1||p>65535||!ip.matches("[0-9]{1,3}(\\.[0-9]{1,3}){3}")||!a.startsWith("/")||a.startsWith("//")||a.length()>512||(!b.isEmpty()&&(!b.startsWith("/")||b.startsWith("//")||b.length()>512)))throw new IllegalArgumentException();
    JSONObject body=new JSONObject().put("id","").put("revision",0).put("address",ip).put("port",p).put("transport",transports[transport.getSelectedItemPosition()]).put("main_path",a).put("sub_path",b).put("username",user.getText().toString()).put("password",password.getText().toString());
    password.setText("");user.setText("");cameraVerifyRequest("Новая камера",body,api,token,g);
   }catch(Exception e){info.setText("Проверьте IPv4, порт и пути потоков.");}
  }));
  dialog.setOnDismissListener(x->{password.setText("");user.setText("");if(cameraDialog==dialog)cameraDialog=null;});dialog.show();
 }
 void cameraVerifyRequest(String name,JSONObject body,Api client,String auth,int g){
  closeCameraDialog();LinearLayout panel=vertical();panel.setPadding(dp(20),dp(14),dp(20),dp(14));TextView info=text("Основной и дополнительный потоки: проверка…",15,TEXT);panel.addView(info);
  AlertDialog dialog=new AlertDialog.Builder(this).setTitle(name).setView(panel).setNegativeButton("Закрыть",null).create();cameraDialog=dialog;dialog.setOnDismissListener(x->{if(cameraDialog==dialog)cameraDialog=null;});dialog.show();
  busy=true;
  executor.execute(()->{
   String result;int code=0;
   try{
    JSONObject d=client.post("/cameras/verify-streams",auth,body);
    if(!d.optBoolean("read_only")||!d.has("saved")||d.optBoolean("saved",true)||!body.optString("transport").equals(d.optString("transport")))throw new java.io.IOException("Invalid verification");
    result=cameraVerifySummary("Основной",d.optJSONObject("main"))+"\n\n"+cameraVerifySummary("Дополнительный",d.optJSONObject("sub"))+"\n\nНастройки не изменены.";
   }catch(Api.Failure e){code=e.status;result=code==404?"Требуется Core 1.1.38 или новее.":code==429?"Проверка занята. Повторите позже.":code==409?"Камера изменилась. Откройте список заново.":"Проверка не подтверждена. Код "+code;}
   catch(Exception e){result="Проверка не подтверждена. Проверьте связь с сервером.";}
   finally{body.remove("username");body.remove("password");body.remove("main_path");body.remove("sub_path");}
   final String message=result;final int errorCode=code;
   handler.post(()->{if(g!=generation)return;busy=false;if(errorCode==401){closeCameraDialog();entryScreen("Сессия истекла. Разблокируйте вход.");return;}if(cameraDialog==dialog&&visible&&admin()&&cameraPage())info.setText(message);});
  });
 }
 String cameraVerifySummary(String title,JSONObject row){
  if(row==null)return title+": нет подтверждения";
  String state=row.optString("state");
  if("not_configured".equals(state))return title+": не задан";
  int w=row.optInt("width"),h=row.optInt("height");
  if("verified".equals(state)&&row.optBoolean("verified_stream")&&row.optBoolean("reachable")&&row.optInt("frames")==2&&w>0&&w<=4096&&h>0&&h<=4096&&(long)w*h<=8388608){
   String codec=row.optString("codec");if(!Arrays.asList("H264","H265","MJPEG","MPEG4","MPEG2","VP8","VP9","AV1").contains(codec))codec="кодек не определён";
   double fps=row.optDouble("sample_fps",Double.NaN),nominal=row.optDouble("nominal_fps",Double.NaN);
   String rate=fps>=.1&&fps<=250?" · "+fps+" FPS по двум кадрам":nominal>=.1&&nominal<=250?" · "+nominal+" FPS (заявлено)":" · FPS неизвестен";
   return title+": ✓ "+w+"×"+h+" · "+codec+rate+" · доступ к видео подтверждён";
  }
  String reason;
  switch(state){case "auth_error":reason="отказ в авторизации";break;case "path_not_found":reason="путь не найден";break;case "unreachable":reason="порт недоступен";break;case "timeout":reason="тайм-аут";break;case "transport_rejected":reason="транспорт отклонён";break;case "sandbox_unavailable":reason="изолированный декодер недоступен";break;case "limit":reason="превышен лимит проверки";break;case "unsupported":reason="транспорт не поддерживается";break;default:reason="два декодируемых кадра не получены";}
  return title+": "+reason;
 }
 void frigateCheck(){
  if(busy||!admin()||token==null)return;Api client=api;String auth=token;JSONObject[] data={null};int g=generation;
  request(()->data[0]=client.get("/frigate/status",auth),()->{if(!cameraPage()||data[0]==null||g!=generation||!visible||!admin())return;JSONObject d=data[0];String state=d.optString("state"),msg;
   switch(state){case "available":msg="Frigate отвечает";break;case "not_configured":msg="Не подключён";break;case "stats_unavailable":msg="Статистика недоступна";break;case "busy":msg="Проверка уже выполняется";break;case "preview_disabled":msg="Отключено в тестовом режиме";break;case "config_invalid":msg="Ошибка настройки";break;default:msg="Frigate не отвечает";}
   closeCameraDialog();LinearLayout panel=vertical();panel.setPadding(dp(20),dp(14),dp(20),dp(14));panel.addView(text(msg+(d.isNull("version")?"":" · "+d.optString("version")),16,TEXT));
   JSONArray cameras=arr(d,"cameras");for(int i=0;i<cameras.length();i++){JSONObject c=cameras.optJSONObject(i);if(c==null)continue;String id=c.optString("id");if(!id.matches("[a-zA-Z0-9_-]{1,128}"))continue;LinearLayout camera=cardIn(panel,"");deviceArt(camera,"camera");camera.addView(text(id+" · "+(c.isNull("fps")?"Нет данных":c.optString("fps")+" FPS"),14,MUTED));camera.addView(button("Посмотреть кадр",()->{closeCameraDialog();cameraFrame(id);}));}
   if(cameras.length()==0&&state.equals("available"))panel.addView(text("Нет настроенных камер",14,MUTED));
   ScrollView scroll=new ScrollView(this);scroll.addView(panel);AlertDialog dialog=new AlertDialog.Builder(this).setTitle("Камеры").setView(scroll).setNegativeButton("Закрыть",null).create();cameraDialog=dialog;dialog.setOnDismissListener(x->{if(cameraDialog==dialog)cameraDialog=null;});dialog.show();
  },false);
 }
 void cameraFrame(String id){cameraFrame(id,"Камера");}
 void cameraFrame(String id,String name){
  if(!admin()||token==null||!visible||!(cameraPage()||tab==MAP)||!id.matches("[a-zA-Z0-9_-]{1,128}"))return;
  closeCameraDialog();
  snapshotPreview=new CameraPreview(this,id,name);
  snapshotPreview.show();
 }
 CameraPreview snapshotPreview;
 CameraVideo videoPreview;
 LiveCameraDialog livePreview;
 // Map playback is limited to the current admin catalogue. Do not widen
 // cameraPage(), which also protects registry mutations and configuration.
 JSONArray videoRows(){
  if(tab!=MAP)return arr(extra,"cameras");
  JSONArray rows=new JSONArray();
  if(admin())for(int i=0;i<mapCameras.length();i++){
   JSONObject row=mapCameras.optJSONObject(i);
   if(row==null||!row.optBoolean("enabled")||!row.optString("id").matches("camera:cam_[0-9a-f]{32}"))continue;
   try{rows.put(new JSONObject().put("id",row.optString("id").substring(7)).put("name",row.optString("name")).put("enabled",true).put("has_substream",row.optBoolean("has_substream")));}catch(JSONException ignored){}
  }
  return rows;
 }
 boolean canViewVideo(String id){
  if(cameraPage())return true;
  if(tab!=MAP||!admin())return false;
  JSONArray rows=videoRows();
  for(int i=0;i<rows.length();i++)if(id.equals(rows.optJSONObject(i).optString("id")))return true;
  return false;
 }
 void openCameraVideo(String id,String name,boolean live,boolean sub){
  if(token==null||!visible||!canViewVideo(id)||!id.matches("cam_[0-9a-f]{32}"))return;
  android.graphics.Bitmap seed=live?cameraWall.copyFrame(id):null;
  cameraWall.suspend();closeCameraDialog();
  if(live){boolean hasSub=false;JSONArray rows=videoRows();for(int i=0;i<rows.length();i++){JSONObject row=rows.optJSONObject(i);if(row!=null&&id.equals(row.optString("id")))hasSub=row.optBoolean("has_substream");}
   livePreview=new LiveCameraDialog(this,id,name,sub,hasSub,seed);livePreview.show();
  }else{videoPreview=new CameraVideo(this,id,name,false,false);videoPreview.show();}
 }
 void openCameraEvents(String id,String name){
  if(token==null||!visible||!cameraPage()||!id.matches("cam_[0-9a-f]{32}"))return;
  cameraWall.suspend();closeCameraDialog();videoPreview=new CameraVideo(this,id,name,false,false);videoPreview.eventsOnOpen=true;videoPreview.show();
 }
 String capability(String s){switch(s){case "frigate_status":return "Проверка связи";case "camera_inventory":return "Камеры";case "camera_fps":return "Частота кадров";case "camera_frame":return "Просмотр кадра";case "read":return "Чтение данных";case "history":return "История";case "discovery":return "Поиск";case "profile_guarded_control":return "Управление по профилю";case "encrypted_native":return "Шифрование";case "alerts":return "Уведомления";case "map":return "Карта";case "cost_estimate":return "Оценка стоимости";case "scenario_simulation":return "Симуляция сценариев";default:return s.replace('_',' ');}}
 void renderYandex(){
  LinearLayout c=card("Дом с Алисой");
  if(extra==null){caption(c,"Обновите данные. Требуется сервер 1.1.6 или новее.");return;}
  JSONObject sync=obj(extra,"sync"),account=extra.optJSONObject("account");
  String state=sync.optString("result","disabled");
  metric(c,"Синхронизация",state.equals("ok")?"Работает":state.equals("syncing")?"Обновление":state.equals("error")?"Ошибка":state.equals("waiting")?"Ожидание":"Отключена");
  if(!sync.isNull("error"))caption(c,sync.optString("error"));
  if(account!=null){caption(c,"Последнее получение: "+val(account,"checked_at"));caption(c,account.optBoolean("cache_fresh")?"Облачный кэш актуален; возраст измерений может отличаться.":"Облачный кэш устарел");}
  caption(c,extra.optBoolean("control")?"Разрешения OAuth: чтение и управление. Для устройства требуется отдельный допуск.":"Разрешение: чтение. Для управления подтвердите новый доступ.");
  if(owner&&!"disabled".equals(state)){c.addView(button("Получить код авторизации Яндекса",()->yandexAuth(false)));c.addView(button("Завершить авторизацию",()->yandexAuth(true)));}
  if(admin()&&!"disabled".equals(state))c.addView(button("Синхронизировать",()->yandexRequest("/yandex/sync",false)));
  if(admin()){
   JSONObject station=obj(extra,"station");LinearLayout sc=card("Локальная диагностика · один адрес");
   caption(sc,station.optBoolean("configured")?"Локальная конфигурация найдена":"Станция не настроена");
   caption(sc,"Проверка сети не означает авторизованное управление колонкой.");
   if(station.optBoolean("configured"))sc.addView(button("Проверить доступность",()->yandexRequest("/yandex/station-check",true)));
  }
  JSONArray rows=arr(account,"devices");ArrayList<JSONObject> visible=new ArrayList<>();
  LinearLayout stations=card("Яндекс Станции");int stationCount=0;
  for(int i=0;i<rows.length();i++){JSONObject d=rows.optJSONObject(i);if(d==null||!(d.optBoolean("station")||d.optString("type").equals("devices.types.smart_speaker.yandex.station")||d.optString("type").startsWith("devices.types.smart_speaker.yandex.station.")))continue;
   stationCount++;String name=d.optString("display_name",d.optString("name","Станция")),id=d.optString("id"),online=d.optString("state");
   LinearLayout stationCard=card(name);stationCard.addView(DeviceArtwork.view(this,yjson("kind",d.optString("type"),"name",name)),new LinearLayout.LayoutParams(dp(48),dp(48)));
   caption(stationCard,online.equals("online")?"В сети по данным Яндекса":online.equals("offline")?"Не в сети по данным Яндекса":"Статус не подтверждён");
   caption(stationCard,d.optBoolean("visible")?"В общем списке":"Для добавления на план выберите станцию в веб-панели.");
   JSONArray fs=arr(d,"functions");for(int j=0;j<fs.length();j++){JSONObject f=fs.optJSONObject(j);if(f!=null)caption(stationCard,stationFunctionLabel(obj(f,"parameters").optString("instance"))+" · "+(f.optBoolean("retrievable")?"Доступно чтение":"Объявлено API"));}
   if(owner&&d.optBoolean("visible"))stationCard.addView(button("Проверить управление",()->yandexDeviceControl(id,name)));
  }
  caption(stations,"В аккаунте доступно станций: "+stationCount+". Музыка и голос требуют отдельного локального канала.");
  for(int i=0;i<devices.length();i++){JSONObject d=devices.optJSONObject(i);if(d!=null&&"yandex".equals(d.optString("transport")))visible.add(d);}
  caption(card("Устройства Яндекса"),"В списке учётной записи: "+rows.length()+" · отображаются в доме: "+visible.size());
  home.grid(content,visible,"Нет выбранных устройств. Выберите их в веб-панели.");
 }
 String stationFunctionLabel(String k){switch(k){case "assistant_response_style":return "Стиль ответа Алисы";case "color_setting":return "Подсветка";case "kids_pro":return "Детский режим";case "screen_brightness":return "Яркость экрана";case "zigbee_coordinator":return "Zigbee-координатор";case "custom_spotter":return "Фраза активации";case "voice_activity":return "Голосовая активность";case "motion":return "Движение";case "noise":return "Шум";case "volume":return "Громкость";case "pause":return "Пауза";case "mute":return "Без звука";default:return "Функция Яндекса";}}
 void yandexRequest(String path,boolean station){
  if(busy||token==null||!admin())return;Api server=api;String t=token;JSONObject[] response=new JSONObject[1];
  request(()->response[0]=server.post(path,t,new JSONObject()),()->{
   if(station){JSONObject r=response[0];new AlertDialog.Builder(this).setTitle("Диагностика Станции").setMessage("TCP: "+(r.optBoolean("tcp_reachable")?"доступен":"нет ответа")+"\nОбнаружение mDNS: "+(r.optBoolean("mdns_reply")?"подтверждено":"нет ответа")+"\nУправление: не авторизовано").setPositiveButton("Закрыть",null).show();}
   status.setText("Проверка завершена");load();
  },false);
 }

 void yandexAuth(boolean finish){
  if(!owner||busy||token==null)return;Api server=api;String t=token;JSONObject[] r=new JSONObject[1];
  request(()->r[0]=server.post("/yandex/authorize/"+(finish?"finish":"start"),t,new JSONObject()),()->{
   if(finish){new AlertDialog.Builder(this).setMessage(r[0].optBoolean("pending")?"Подтвердите код на сайте Яндекса.":r[0].optBoolean("control_scope")?"Управление разрешено OAuth.":"Яндекс выдал только чтение.").setPositiveButton("OK",null).show();load();}
   else{String code=r[0].optString("user_code");String url=r[0].optString("verification_url");final String verification="https://ya.ru/device".equals(url)?url:"https://oauth.yandex.ru/device";new AlertDialog.Builder(this).setTitle("Код авторизации Яндекса").setMessage(code+"\nПодтвердите код на сайте Яндекса и затем нажмите «Завершить авторизацию» в приложении.").setNeutralButton("Копировать",(d,w)->{android.content.ClipboardManager cb=(android.content.ClipboardManager)getSystemService(CLIPBOARD_SERVICE);cb.setPrimaryClip(android.content.ClipData.newPlainText("Код Яндекса",code));}).setNegativeButton("Закрыть",null).setPositiveButton("Открыть Яндекс",(d,w)->startActivity(new android.content.Intent(android.content.Intent.ACTION_VIEW,Uri.parse(verification)))).show();}
   status.setText("Запрос авторизации обработан");
  },false);
 }
 JSONObject yjson(Object... data){return editors.json(data);}
 void yandexDeviceControl(String id,String name){
  if(!owner||busy||token==null)return;Api server=api;String t=token;JSONObject[] r=new JSONObject[1];
  request(()->r[0]=server.post("/yandex/device",t,yjson("id",id)),()->{
   JSONObject data=r[0];JSONArray controls=arr(data,"controls");LinearLayout panel=vertical();panel.setPadding(dp(16),dp(10),dp(16),dp(12));ScrollView view=new ScrollView(this);view.addView(panel);
   caption(panel,data.optBoolean("online")?"● На связи":"Нет ответа устройства");
   AlertDialog dialog=new AlertDialog.Builder(this).setTitle(name+" · Яндекс").setView(view).setPositiveButton("Закрыть",null).create();
   if(controls.length()==0)caption(panel,"Официальный API не объявляет поддерживаемых команд.");
   else if(!data.optBoolean("control_scope"))caption(panel,"Подтвердите разрешение iot:control в разделе Яндекс.");
   else{
    boolean allowed=data.optBoolean("allowed");panel.addView(button(allowed?"Запретить управление":"Разрешить управление",()->{dialog.dismiss();new AlertDialog.Builder(this).setMessage((allowed?"Запретить":"Разрешить")+" облачное управление «"+name+"»?").setNegativeButton("Отмена",null).setPositiveButton("Подтвердить",(d,w)->yandexWrite("/yandex/permit",yjson("id",id,"enabled",!allowed),id,name,false)).show();}));
    if(allowed&&data.optBoolean("online"))for(int i=0;i<controls.length();i++){
     JSONObject c=controls.optJSONObject(i);if(c==null)continue;String instance=c.optString("instance");Object current=c.opt("value");String label=instance.equals("on")?"Питание":instance.equals("brightness")?"Яркость":instance.equals("volume")?"Громкость":instance.equals("pause")?"Пауза":"Без звука";
     if(current instanceof Boolean){panel.addView(button(label+": "+((Boolean)current?"вкл":"выкл"),()->{dialog.dismiss();confirmYandex(id,name,label,c,!((Boolean)current));}));}
     else if(current instanceof Number){
      caption(panel,label+" · "+c.optString("min")+"–"+c.optString("max"));
      EditText value=new EditText(this);value.setInputType(InputType.TYPE_CLASS_NUMBER|InputType.TYPE_NUMBER_FLAG_DECIMAL);value.setText(current.toString());panel.addView(value);
      panel.addView(button("Применить "+label.toLowerCase(Locale.ROOT),()->{try{double v=Double.parseDouble(value.getText().toString().replace(',','.'));if(!Double.isFinite(v)||v<c.optDouble("min")||v>c.optDouble("max"))throw new Exception();dialog.dismiss();confirmYandex(id,name,label,c,v);}catch(Exception e){value.setError("Проверьте значение");}}));
     }
    }
   }dialog.show();status.setText("Получено состояние Яндекса");
  },false);
 }
 void confirmYandex(String id,String name,String label,JSONObject c,Object value){
  if(!owner||busy||token==null)return;final int g=generation;
  new AlertDialog.Builder(this).setMessage("Изменить «"+label+"» устройства «"+name+"»?").setNegativeButton("Отмена",null).setPositiveButton("Подтвердить",(d,w)->{if(g==generation)yandexWrite("/yandex/action",yjson("id",id,"instance",c.optString("instance"),"expected",c.opt("value"),"value",value),id,name,true);}).show();
 }
 void yandexWrite(String path,JSONObject body,String id,String name,boolean action){
  if(!owner||busy||token==null)return;Api server=api;String t=token;JSONObject[] r=new JSONObject[1];
  request(()->r[0]=server.post(path,t,body),()->{
   if(action)new AlertDialog.Builder(this).setMessage(r[0].optBoolean("confirmed")?"Новое состояние подтверждено Яндексом.":"Результат не подтверждён. Не повторяйте команду автоматически.").setPositiveButton("Проверить состояние",(d,w)->yandexDeviceControl(id,name)).setNegativeButton("Закрыть",null).show();else yandexDeviceControl(id,name);
   status.setText("Запрос обработан");
  },action);
 }

 void renderEvents(){JSONArray a=arr(extra,"events");LinearLayout c=card("Последние события");c.addView(button("История событий — следующая страница",()->replayEvents(false)));c.addView(button("История событий — сначала",()->replayEvents(true)));if(a.length()==0)caption(c,extra==null?"Загрузка…":"Нет событий");for(int i=0;i<a.length();i++){JSONObject e=a.optJSONObject(i);if(e!=null){caption(c,val(e,"ts"));c.addView(text(val(e,"message"),15,TEXT));}}}
 String mib(JSONObject o,String key){return o.isNull(key)||!o.has(key)?"Нет данных":String.format(java.util.Locale.ROOT,"%.1f MiB",o.optLong(key)/1048576.0);}
 void renderDiagnostics(){LinearLayout c=card("Диагностика сервера");if(extra==null){caption(c,"Загрузка…");return;}metric(c,"Версия",val(extra,"version"));metric(c,"База данных",val(extra,"database"));caption(c,extra.optBoolean("production")?"Рабочий сервер":"Тестовый режим");JSONObject host=obj(extra,"host");if(host.has("core_rss_bytes")){metric(c,"RAM ядра",mib(host,"core_rss_bytes"));metric(c,"Свободная RAM",mib(host,"memory_available_bytes"));metric(c,"Свободное место",mib(host,"filesystem_available_bytes"));metric(c,"Нагрузка (1 мин)",val(host,"load_average_1m"));metric(c,"Сеть RX / TX",mib(host,"network_rx_bytes")+" / "+mib(host,"network_tx_bytes"));}JSONArray history=arr(obj(extra,"host_history"),"points");
 if(history.length()>0){
  caption(c,"История ресурсов за 24 часа · шаг около 5 минут");
  String[] keys={"cpu","ram","disk","rx","tx"},labels={"CPU, %","RAM, %","Диск, %","RX, KiB/s","TX, KiB/s"};
  for(int i=0;i<keys.length;i++){
   caption(c,labels[i]);ResourceTrendView graph=new ResourceTrendView(this,history,keys[i],labels[i],i<3);
   c.addView(graph,new LinearLayout.LayoutParams(-1,dp(88)));
  }
 }
JSONObject modules=obj(extra,"subsystems");for(String k:new String[]{"wifi","zigbee","esphome"}){JSONObject m=obj(modules,k);if(m.has("registered"))metric(c,k.equals("wifi")?"Tuya Wi-Fi":k.equals("zigbee")?"Zigbee (статус шлюза)":"ESPHome",m.optInt(k.equals("zigbee")?"confirmed_gateway_status":"confirmed_connection")+" / "+m.optInt("registered"));}}
 int settingsSection=0;
 void openSettingsSection(int section){
  settingsSection=section;
  if(scroll!=null)scroll.scrollTo(0,0);
  render();
 }
 @Override public void onBackPressed(){
  if(token!=null&&tab==SETTINGS&&settingsSection!=0){openSettingsSection(0);return;}
  super.onBackPressed();
 }
 Button settingsButton(String label,int icon,Runnable click){
  Button b=button(label,click);
  GradientDrawable bg=new GradientDrawable();bg.setColor(0xff262629);bg.setCornerRadius(dp(14));
  b.setBackground(new android.graphics.drawable.RippleDrawable(ColorStateList.valueOf(0x33e4bd78),bg,null));
  b.setBackgroundTintList(null);
  b.setGravity(android.view.Gravity.CENTER_VERTICAL|android.view.Gravity.START);
  b.setPadding(dp(16),dp(10),dp(16),dp(10));
  android.graphics.drawable.Drawable d=getDrawable(icon).mutate();d.setTint(GOLD);d.setBounds(0,0,dp(22),dp(22));
  b.setCompoundDrawablesRelative(d,null,null,null);b.setCompoundDrawablePadding(dp(14));
  b.setText(label+"   ›");
  LinearLayout.LayoutParams lp=new LinearLayout.LayoutParams(-1,-2);lp.bottomMargin=dp(6);b.setLayoutParams(lp);
  return b;
 }
 AlertDialog accountDialog;
 void closeAccountDialog(){if(accountDialog!=null){AlertDialog old=accountDialog;accountDialog=null;old.dismiss();}}
 boolean accountReady(int g,Api a,String t){return visible&&admin()&&!busy&&generation==g&&a==api&&t!=null&&t.equals(token);}
 void showAccountDialog(AlertDialog dialog,Runnable clear){
  closeAccountDialog();accountDialog=dialog;
  dialog.setOnDismissListener(d->{if(clear!=null)clear.run();if(accountDialog==dialog)accountDialog=null;});
  dialog.show();if(dialog.getWindow()!=null)dialog.getWindow().setBackgroundDrawable(surface(false));
 }
 void loadUsers(){
  final int g=generation;final Api a=api;final String t=token;
  if(!accountReady(g,a,t))return;
  final JSONObject[] out=new JSONObject[1];
  request(()->out[0]=a.get("/users",t),()->{
   if(!accountReady(g,a,t))return;
   try{
    JSONArray rows=out[0].getJSONArray("users");String[] names=new String[rows.length()];
    for(int i=0;i<rows.length();i++)names[i]=rows.getJSONObject(i).getString("username");
    AlertDialog dialog=new AlertDialog.Builder(this).setTitle("Пользователи").setItems(names,(d,i)->{
     if(!accountReady(g,a,t))return;
     JSONObject u=rows.optJSONObject(i);if(u!=null&&!u.optBoolean("owner")&&!names[i].equals(user))editAccount(u);
    }).setPositiveButton("Закрыть",null).create();
    showAccountDialog(dialog,null);
   }catch(JSONException e){status.setText("Список пользователей не подтверждён сервером");}
  },false);
 }
 void editAccount(JSONObject existing){
  boolean create=existing==null;final int g=generation;final Api a=api;final String t=token;
  if(!accountReady(g,a,t))return;
  LinearLayout panel=new LinearLayout(this);panel.setOrientation(LinearLayout.VERTICAL);panel.setPadding(dp(20),dp(8),dp(20),dp(8));
  EditText login=new EditText(this),password=new EditText(this);
  login.setHint("Логин");login.setSingleLine(true);login.setSaveEnabled(false);
  login.setText(create?"":existing.optString("username"));login.setEnabled(create);
  password.setHint(create?"Пароль":"Новый пароль (необязательно)");password.setSingleLine(true);password.setSaveEnabled(false);password.setInputType(InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_PASSWORD);
  panel.addView(login);panel.addView(password);
  String[] roles={"viewer","operator","admin"};RadioGroup choices=new RadioGroup(this);
  for(int i=0;i<roles.length;i++){RadioButton r=new RadioButton(this);r.setId(100+i);r.setText(new String[]{"Просмотр","Управление","Администратор"}[i]);choices.addView(r);if(roles[i].equals(create?"viewer":existing.optString("role")))choices.check(100+i);}
  panel.addView(choices);CheckBox enabled=new CheckBox(this);enabled.setText("Аккаунт активен");enabled.setChecked(create||existing.optBoolean("enabled"));panel.addView(enabled);
  ScrollView accountScroll=new ScrollView(this);accountScroll.addView(panel);
  AlertDialog.Builder builder=new AlertDialog.Builder(this).setTitle(create?"Добавить пользователя":"Изменить пользователя").setView(accountScroll).setNegativeButton("Отмена",null).setPositiveButton("Сохранить",null);
  if(!create&&!"admin".equals(existing.optString("role")))builder.setNeutralButton("Камеры",(d,w)->{if(accountReady(g,a,t))editCameraGrants(existing.optString("username"));});
  AlertDialog dialog=builder.create();showAccountDialog(dialog,()->password.setText(""));
  dialog.getButton(-1).setOnClickListener(v->{
   if(accountDialog!=dialog||!accountReady(g,a,t))return;
   String name=login.getText().toString().trim().toLowerCase(Locale.ROOT),pass=password.getText().toString();int idx=choices.getCheckedRadioButtonId()-100;
   if(!name.matches("[a-z0-9][a-z0-9_.-]{2,39}")||name.equals("admin")){login.setError("Логин: 3–40 латинских символов");return;}
   if(idx<0||idx>2)return;
   if((create||!pass.isEmpty())&&(pass.length()<(idx==2?15:6)||pass.length()>256)){password.setError("Недопустимая длина пароля");return;}
   try{JSONObject body=new JSONObject().put("username",name).put("password",pass).put("role",roles[idx]).put("enabled",enabled.isChecked()).put("create",create);
    dialog.dismiss();
    request(()->{if(!a.post("/users",t,body).optBoolean("ok"))throw new java.io.IOException("Сохранение не подтверждено");
     JSONArray saved=a.get("/users",t).getJSONArray("users");boolean verified=false;
     for(int i=0;i<saved.length();i++){JSONObject row=saved.getJSONObject(i);if(name.equals(row.optString("username"))&&roles[idx].equals(row.optString("role"))&&row.optBoolean("enabled")==body.getBoolean("enabled"))verified=true;}
     if(!verified)throw new java.io.IOException("Аккаунт не подтверждён сервером");
    },()->{if(accountReady(g,a,t)){if(idx!=2)editCameraGrants(name);else loadUsers();}},true);
   }catch(JSONException e){login.setError("Некорректные данные");}
  });
 }
 void editCameraGrants(String name){
  final Api a=api;final String t=token;final int g=generation;if(!accountReady(g,a,t))return;
  JSONObject[] out=new JSONObject[1];
  String familyPath="/family-access?username="+Uri.encode(name).replace(".","%2E");
  request(()->out[0]=a.get(familyPath,t),()->{
   if(!accountReady(g,a,t))return;
   try{
    JSONObject data=out[0],grants=data.getJSONObject("grants");JSONArray devices=data.getJSONArray("devices");
    long revision=data.getLong("revision");if(!name.equals(data.getString("username"))||revision<0)throw new JSONException("Invalid account");
    ArrayList<String> ids=new ArrayList<>(),labels=new ArrayList<>();
    for(int i=0;i<devices.length();i++){JSONObject d=devices.getJSONObject(i);String id=d.getString("source");if(id.startsWith("camera:")){if(ids.contains(id))throw new JSONException("Duplicate camera");ids.add(id);labels.add(d.getString("name"));}}
    boolean[] checked=new boolean[ids.size()];for(int i=0;i<checked.length;i++)checked[i]="view".equals(grants.optString(ids.get(i)));
    AlertDialog dialog=new AlertDialog.Builder(this).setTitle("Доступ к камерам: "+name).setMultiChoiceItems(labels.toArray(new String[0]),checked,(d,i,on)->checked[i]=on).setNegativeButton("Отмена",null).setPositiveButton("Сохранить",null).create();
    showAccountDialog(dialog,null);
    dialog.getButton(-1).setOnClickListener(v->{
     if(accountDialog!=dialog||!accountReady(g,a,t))return;
     try{JSONObject next=new JSONObject();Iterator<String> keys=grants.keys();while(keys.hasNext()){String key=keys.next();String level=grants.getString(key);if(!key.startsWith("camera:"))next.put(key,level);}
      for(int i=0;i<checked.length;i++){if(checked[i])next.put(ids.get(i),"view");}
      JSONObject body=new JSONObject().put("username",name).put("revision",revision).put("grants",next);
      dialog.dismiss();
      request(()->{if(!a.post("/family-access",t,body).optBoolean("ok"))throw new java.io.IOException("Права не сохранены");
       JSONObject verify=a.get(familyPath,t);JSONObject saved=verify.getJSONObject("grants");
       if(!name.equals(verify.getString("username"))||verify.getLong("revision")<=revision||saved.length()!=next.length())throw new java.io.IOException("Права не подтверждены");
       Iterator<String> expected=next.keys();while(expected.hasNext()){String key=expected.next();if(!next.getString(key).equals(saved.getString(key)))throw new java.io.IOException("Права не подтверждены");}
      },()->{if(accountReady(g,a,t))loadUsers();},true);
     }catch(JSONException e){status.setText("Некорректные права");}
    });
   }catch(JSONException e){status.setText("Права доступа не подтверждены сервером");}
  },false);
 }
 void renderSettings(){
  if(settingsSection==0){
   LinearLayout profile=card("Профиль");caption(profile,user+" · "+role);
   LinearLayout menu=card("");
   menu.addView(settingsButton("Подключение",android.R.drawable.ic_menu_share,()->openSettingsSection(1)));
   menu.addView(settingsButton("Умный дом",android.R.drawable.ic_menu_myplaces,()->openSettingsSection(2)));
   menu.addView(settingsButton("Безопасность",android.R.drawable.ic_lock_lock,()->openSettingsSection(3)));
   menu.addView(settingsButton("Приложение",android.R.drawable.ic_menu_preferences,()->openSettingsSection(4)));
   if(admin())menu.addView(settingsButton("Обслуживание",android.R.drawable.ic_menu_manage,()->openSettingsSection(5)));
   card("").addView(settingsButton("Выйти",android.R.drawable.ic_menu_close_clear_cancel,()->logout()));
   return;
  }
  content.addView(settingsButton("Настройки",android.R.drawable.ic_menu_revert,()->openSettingsSection(0)));
  switch(settingsSection){
   case 1:{
    LinearLayout c=card("Подключение");caption(c,shortAddress(api.base));
    if(api.base.startsWith("noise://")){
     caption(c,"Защищённое удалённое подключение (Noise)");
     c.addView(settingsButton("Отвязать ключ телефона",android.R.drawable.ic_menu_more,()->new AlertDialog.Builder(this)
      .setTitle("Удалить ключ Noise?").setMessage("Устройство потеряет доступ, пока его не привяжут заново. Также отзовите его публичный ключ на сервере.")
      .setNegativeButton("Отмена",null).setPositiveButton("Отвязать",(d,w)->{
       noiseStore.unlink();vault.clear();logoutLocalNoise();
      }).show()));
    }
    caption(c,mobileControl?"Управление устройствами разрешено":"Управление отключено или нет прав");
    break;
   }
   case 2:{
    renderDeviceSettings();
    LinearLayout c=card("Умный дом");
    c.addView(settingsButton("Состояние дома",android.R.drawable.ic_menu_more,()->selectPage(OVERVIEW)));
    c.addView(settingsButton("Избранное",android.R.drawable.ic_menu_more,()->selectPage(FAVORITES)));
    c.addView(settingsButton("Климат",android.R.drawable.ic_menu_more,()->selectPage(CLIMATE)));
    if(admin())c.addView(settingsButton("Автоматизация",android.R.drawable.ic_menu_more,()->selectPage(AUTOMATION)));
    c.addView(settingsButton("Интеграции",android.R.drawable.ic_menu_more,()->selectPage(INTEGRATIONS)));
    c.addView(settingsButton("Яндекс",android.R.drawable.ic_menu_more,()->selectPage(YANDEX)));
    LinearLayout p=card("Личные настройки");
    if(preferences!=null&&preferences.optBoolean("writable")){
     p.addView(settingsButton("Тариф и виджеты",android.R.drawable.ic_menu_more,()->editors.preferences()));
     p.addView(settingsButton("Группы устройств",android.R.drawable.ic_menu_more,()->editors.groups()));
     p.addView(settingsButton("Лимиты энергии",android.R.drawable.ic_menu_more,()->editors.limits()));
    }else caption(p,preferences==null?"Настройки недоступны":"Только чтение.");
    break;
   }
   case 3:{
    LinearLayout c=card("Безопасность");
    if(admin())c.addView(settingsButton("Пользователи",android.R.drawable.ic_menu_myplaces,()->openSettingsSection(6)));
    caption(c,vault.exists()?"Сохранённый вход защищён Android Keystore":"Сохранённый вход выключен");
    c.addView(settingsButton(vault.hasBio()?"Отпечаток пальца включён":"Включить отпечаток пальца",android.R.drawable.ic_lock_lock,()->unlockMethods.enableBio()));
    if(!vault.exists())caption(c,"Для быстрого входа выйдите и авторизуйтесь с включённым запоминанием входа.");
    if(vault.exists()){
     c.addView(settingsButton("Безопасность входа",android.R.drawable.ic_menu_more,()->unlockMethods.settings()));
     caption(c,"Отпечаток: "+(vault.hasBio()?"включён":"выключен")+" · Графический ключ: "+(vault.hasPattern()?"включён":"выключен"));
     c.addView(settingsButton("Заблокировать",android.R.drawable.ic_menu_more,()->lockNow()));
    }
    break;
   }
   case 6:{
    if(!admin())break;
    LinearLayout c=card("Пользователи");
    caption(c,"Учётные записи и права доступа хранятся на сервере.");
    c.addView(settingsButton("Загрузить список пользователей",android.R.drawable.ic_menu_view,()->loadUsers()));
    c.addView(settingsButton("Добавить пользователя",android.R.drawable.ic_input_add,()->editAccount(null)));
    break;
   }
   case 4:{
    LinearLayout c=card("Приложение");metric(c,"Версия",AppUpdate.VERSION);
    if(admin()){
     c.addView(button(AlertJob.enabled(this)?"Отключить фоновые уведомления":"Включить фоновые уведомления",this::toggleAlerts));
     caption(c,"Android проверяет число непрочитанных уведомлений примерно раз в 15 минут или реже, пока приложение свёрнуто. Блокировка, выход и завершение приложения отключают проверку.");
    }
    c.addView(settingsButton("Проверить обновление приложения",android.R.drawable.ic_menu_more,()->checkUpdate(true)));
    break;
   }
   case 5:{
    if(!admin())break;
    LinearLayout c=card("Обслуживание");
    c.addView(settingsButton("Журнал событий",android.R.drawable.ic_menu_more,()->selectPage(EVENTS)));
    c.addView(settingsButton("Диагностика",android.R.drawable.ic_menu_more,()->selectPage(DIAGNOSTICS)));
    break;
   }
  }
 }
 void writeMetadata(String path,JSONObject body,Runnable after){
  if(busy||token==null)return;Api a=api;String t=token;
  request(()->a.post(path,t,body),()->{if(after!=null)after.run();status.setText("Сохранено на сервере");load();},false);
 }
 void changeFavorite(String id){if(busy)return;try{JSONObject body=new JSONObject().put("source",id).put("enabled",!favorite(id));Api a=api;String t=token;request(()->a.post("/favorites",t,body),()->load(),false);}catch(JSONException e){status.setText("Некорректное устройство");}}
 void confirmSwitch(String id,String name,boolean old){
  if(busy||token==null)return;final int g=generation;new AlertDialog.Builder(this).setTitle(old?"Выключить реле?":"Включить реле?").setMessage(name).setNegativeButton("Отмена",null).setPositiveButton("Подтвердить",(x,y)->{
   if(g!=generation||busy||token==null)return;
   try{JSONObject b=new JSONObject().put("source",id).put("expected",old).put("value",!old);Api a=api;String t=token;JSONObject[] reply=new JSONObject[1];
    request(()->reply[0]=a.post("/devices/switch",t,b),()->{devices=new JSONArray();render();boolean confirmed=reply[0].optBoolean("ok")&&id.equals(reply[0].optString("id"))&&reply[0].opt("relay") instanceof Boolean&&reply[0].optBoolean("relay")==!old;new AlertDialog.Builder(this).setMessage(confirmed?"Команда подтверждена сервером.":"Проверьте состояние устройства. Команда автоматически не повторяется.").setPositiveButton("OK",null).show();load();},true);
   }catch(JSONException e){status.setText("Некорректный запрос");}
  }).show();
 }
 static String shortAddress(String value){try{java.net.URI u=new java.net.URI(ServerAddress.normalize(value));return u.getHost()+(u.getPort()==8080?"":":"+u.getPort());}catch(Exception e){return value;}}
 void checkUpdate(boolean manual){updateScreen.check(manual);}
 void downloadUpdate(AppUpdate.Release release){updateScreen.download(release);}
 void lockNow(){if(busy||token==null)return;Api a=api;String t=token;entryScreen("");executor.execute(()->{try{a.post("/auth/logout",t,new JSONObject());}catch(Exception ignored){}});}
 void logoutLocalNoise(){token=null;api=null;loginScreen("Ключ Noise удалён с телефона");}
 void logout(){if(busy)return;Api a=api;String t=token;vault.clear();loginScreen("Выход выполнен на телефоне");executor.execute(()->{try{a.post("/auth/logout",t,new JSONObject());}catch(Exception ignored){}});}
}
