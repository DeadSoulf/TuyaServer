package org.tuyaserver.mobile;

import android.app.AlertDialog;
import android.graphics.Bitmap;
import android.view.*;
import android.widget.*;
import org.json.JSONArray;
import org.json.JSONObject;

/** Keep the same TextureView attached while resizing the viewer. */
final class LiveCameraDialog {
 private final MainActivity a;
 private final AlertDialog dialog;
 private final GridStream stream;
 private final String id;
 private final FrameLayout root,frame;
 private final LinearLayout header,extras;
 private final ScrollView panel;
 private final TextView info;
 private final Button sound,fullscreen;
 private boolean closed,playing=true,sub,preferredSub,audible=true,manual,wide,tracking;
 private float downX,downY;
 private PtzHold ptzHold;
 private LinearLayout directionsPanel;
 private FrameLayout ptzOverlay;
 private boolean ptzMode;
 private Button ptzEntry;
 private final Runnable hide=()->{if(!closed&&wide&&!expanded())menus(false);};

 LiveCameraDialog(MainActivity a,String id,String name,boolean sub,boolean hasSub,Bitmap seed){
  this.a=a;this.id=id;this.sub=sub&&hasSub;this.preferredSub=sub;
  root=new FrameLayout(a){
   @Override public void onWindowFocusChanged(boolean focus){
    super.onWindowFocusChanged(focus);
    if(!focus){tracking=false;LiveCameraDialog.this.stop();}
   }
   @Override public boolean dispatchTouchEvent(MotionEvent event){
    a.handler.removeCallbacks(hide);
    boolean result=super.dispatchTouchEvent(event);
    int action=event.getActionMasked();
    if(action==MotionEvent.ACTION_UP||action==MotionEvent.ACTION_CANCEL)scheduleHide();
    return result;
   }
  };
  root.setBackgroundColor(0xff111115);
  frame=new FrameLayout(a);frame.setBackgroundColor(0xff000000);root.addView(frame);
  TextureView video=new TextureView(a);frame.addView(video,new FrameLayout.LayoutParams(-1,-1));
  ImageView cover=new ImageView(a);cover.setScaleType(ImageView.ScaleType.FIT_CENTER);cover.setBackgroundColor(0xff000000);frame.addView(cover,new FrameLayout.LayoutParams(-1,-1));
  info=a.text("Подключение…",12,0xffffffff);info.setShadowLayer(a.dp(3),0,1,0xff000000);info.setPadding(a.dp(5),a.dp(3),a.dp(5),a.dp(3));
  frame.addView(info,new FrameLayout.LayoutParams(-2,-2,Gravity.TOP|Gravity.START));
  frame.setOnTouchListener(this::touch);
  header=new LinearLayout(a);header.setGravity(Gravity.CENTER_VERTICAL);header.setBackgroundColor(0xbb111115);
  Button back=control("←",this::back);back.setContentDescription("Назад");header.addView(back,a.dp(52),-1);
  TextView title=a.text(name,17,MainActivity.TEXT);title.setSingleLine(true);title.setEllipsize(android.text.TextUtils.TruncateAt.END);
  title.setPadding(a.dp(10),0,0,0);header.addView(title,new LinearLayout.LayoutParams(0,-2,1));
  header.addView(control("Ещё",this::more),a.dp(66),-1);
  root.addView(header,new FrameLayout.LayoutParams(-1,a.dp(52)));
  panel=new ScrollView(a);panel.setBackgroundColor(0xbb111115);root.addView(panel);
  LinearLayout body=a.vertical();panel.addView(body);
  LinearLayout actions=new LinearLayout(a);body.addView(actions);
  extras=a.vertical();body.addView(extras);
  LinearLayout tools=new LinearLayout(a);extras.addView(tools);
  Button toggle=control("Пауза",()->{});add(actions,toggle);
  sound=control("Звук",this::toggleSound);sound.setVisibility(View.GONE);add(actions,sound);
  Button quality=control(sub?"HD":"SD",()->{});if(hasSub)add(actions,quality);
  add(actions,control(a.cameraPage()?"Сетка":"План",this::close));
  fullscreen=control("Развернуть",()->{manual=!manual;relayout();});add(actions,fullscreen);
  add(tools,control("Архив",()->a.openCameraVideo(id,name,false,false)));
  if(a.admin())add(tools,control("Снимок",()->a.cameraFrame(id,name)));
  JSONArray rows=a.videoRows();
  for(int i=0;i<rows.length();i++){
   JSONObject row=rows.optJSONObject(i);
   if(row!=null&&id.equals(row.optString("id"))&&supportsPtz(a,row)){addPtz(extras,tools,row);break;}
  }
  dialog=new AlertDialog.Builder(a,android.R.style.Theme_Material_NoActionBar).create();
  dialog.setOnKeyListener((d,key,event)->{
   if(key!=KeyEvent.KEYCODE_BACK)return false;
   if(event.getAction()==KeyEvent.ACTION_UP&&!event.isCanceled())back();
   return true;
  });
  stream=new GridStream(a,video,cover,info,id,sub,hasSub,a.cameraWall.focused,a.cameraWall.frames,()->!closed&&a.livePreview==this&&a.cameraDialog==dialog&&dialog.isShowing(),()->{close();a.entryScreen("Сессия или доступ к камере изменились.");});
  stream.focusAudio(present->{sound.setVisibility(present?View.VISIBLE:View.GONE);soundLabel();},audible);
  quality.setOnClickListener(v->{stop();this.sub=!this.sub;preferredSub=this.sub;stream.selectQuality(this.sub);quality.setText(this.sub?"HD":"SD");});
  toggle.setOnClickListener(v->{stop();playing=!playing;stream.setWanted(playing);toggle.setText(playing?"Пауза":"Пуск");});
  stream.seed(seed);dialog.setOnDismissListener(d->close());
 }
 private Button control(String label,Runnable run){
  Button b=a.button(label,run);b.setPadding(0,0,0,0);b.setTextSize(12);b.getBackground().mutate().setAlpha(190);return b;
 }
 private void add(LinearLayout row,Button b){row.addView(b,new LinearLayout.LayoutParams(0,a.dp(48),1));}
 private void soundLabel(){sound.setText(audible?"Без звука":"Звук");}
 private void toggleSound(){audible=!audible;stream.setAudible(audible);soundLabel();}
 private boolean expanded(){return ptzMode||directionsPanel!=null&&directionsPanel.getVisibility()==View.VISIBLE;}
 private void stop(){if(ptzHold!=null)ptzHold.stop();}
 private void back(){
  if(ptzMode){exitPtz();}
  else if(expanded()){stop();directionsPanel.setVisibility(View.GONE);scheduleHide();}
  else if(manual){manual=false;relayout();}
  else close();
 }
 private void more(){
  if(ptzMode){exitPtz();return;}
  stop();if(expanded())directionsPanel.setVisibility(View.GONE);
  extras.setVisibility(extras.getVisibility()==View.VISIBLE?View.GONE:View.VISIBLE);
 }
 private void scheduleHide(){
  a.handler.removeCallbacks(hide);
  if(!closed&&wide&&!expanded()&&header.isShown())a.handler.postDelayed(hide,5000);
 }
 private void menus(boolean show){
  int state=show?View.VISIBLE:View.GONE;
  header.setVisibility(state);panel.setVisibility(state);info.setVisibility(state);
 }
 private boolean touch(View v,MotionEvent e){
  switch(e.getActionMasked()){
   case MotionEvent.ACTION_DOWN:
    downX=e.getX();downY=e.getY();tracking=downX>a.dp(28)&&downX<v.getWidth()-a.dp(28);break;
   case MotionEvent.ACTION_CANCEL:case MotionEvent.ACTION_POINTER_DOWN:tracking=false;break;
   case MotionEvent.ACTION_UP:
    if(!tracking||closed||expanded())return true;
    tracking=false;
    float dx=e.getX()-downX,dy=e.getY()-downY;
    if(Math.abs(dx)>a.dp(64)&&Math.abs(dx)>2*Math.abs(dy))neighbor(dx<0?1:-1);
    else if(wide&&!expanded()&&Math.hypot(dx,dy)<a.dp(10))menus(!header.isShown());
    break;
  }
  return true;
 }
 private void neighbor(int step){
  if(a.livePreview!=this||!a.visible||a.token==null)return;
  JSONArray rows=a.videoRows();
  int i=0;
  while(i<rows.length()&&(rows.optJSONObject(i)==null||!id.equals(rows.optJSONObject(i).optString("id"))))i++;
  if(i==rows.length())return;
  for(i+=step;i>=0&&i<rows.length();i+=step){
   JSONObject r=rows.optJSONObject(i);
   if(r==null||!r.optBoolean("enabled")||r.optBoolean("archived")||r.optBoolean("hidden")||r.optBoolean("pending")||!r.optBoolean("available",true))continue;
   String next=r.optString("id");if(id.equals(next)||!next.matches("cam_[0-9a-f]{32}"))continue;
   stop();stream.setAudible(false);
   a.openCameraVideo(next,r.optString("name","Камера"),true,preferredSub&&r.optBoolean("has_substream"));
   LiveCameraDialog target=a.livePreview;
   if(target!=null&&target!=this){
    target.preferredSub=preferredSub;target.audible=audible;target.stream.setAudible(audible);target.soundLabel();
    target.manual=manual;target.relayout();
   }
   return;
  }
 }
 static boolean supportsPtz(MainActivity a,org.json.JSONObject row){
  return a.admin()&&a.extra!=null&&a.extra.optBoolean("ptz_control_enabled")&&!row.optBoolean("pending")&&row.optString("transport").startsWith("rtsp_")&&(row.optBoolean("ptz_supported")||(!row.has("ptz_supported")&&"DS-2DE2C400MWG-E".equalsIgnoreCase(row.optString("name").trim())));
 }
 private void addPtz(LinearLayout panel,LinearLayout actions,org.json.JSONObject row){
  LinearLayout controls=a.vertical();directionsPanel=controls;controls.setVisibility(android.view.View.GONE);
  Button expand=a.button("PTZ",()->{stop();controls.setVisibility(controls.getVisibility()==android.view.View.VISIBLE?android.view.View.GONE:android.view.View.VISIBLE);});actions.addView(expand,new LinearLayout.LayoutParams(0,-2,1));
  LinearLayout credentials=new LinearLayout(a);
  EditText port=new EditText(a),login=new EditText(a),password=new EditText(a);
  port.setInputType(android.text.InputType.TYPE_CLASS_NUMBER);port.setText("80");port.setHint("Порт");login.setSingleLine(true);login.setHint("ONVIF логин");password.setSingleLine(true);password.setHint("Пароль");password.setInputType(129);
  credentials.addView(port,new LinearLayout.LayoutParams(0,-2,1));credentials.addView(login,new LinearLayout.LayoutParams(0,-2,2));credentials.addView(password,new LinearLayout.LayoutParams(0,-2,2));controls.addView(credentials);credentials.setVisibility(android.view.View.GONE);
  TextView status=a.text("hcnetsdk".equals(row.optString("ptz_protocol"))?(row.optBoolean("ptz_hold")?"Hikvision · удерживайте кнопку":"Hikvision · один шаг за нажатие"):"PTZ · сохранённые данные камеры",12,MainActivity.TEXT);controls.addView(status);
  final Api client=a.api;final String auth=a.token;final int generation=a.generation;
  if("hcnetsdk".equals(row.optString("ptz_protocol")))ptzHold=new PtzHold(a,row,()->!closed&&a.visible&&a.admin()&&a.generation==generation&&auth.equals(a.token)&&a.livePreview==this&&(ptzMode||controls.getVisibility()==android.view.View.VISIBLE));
  if(ptzHold!=null&&row.optBoolean("ptz_hold")){ptzEntry=expand;expand.setOnClickListener(v->{if(wide)enterPtz();else{stop();controls.setVisibility(controls.getVisibility()==View.VISIBLE?View.GONE:View.VISIBLE);}});}
  java.util.ArrayList<Button> buttons=new java.util.ArrayList<>();boolean[] busy={false};
  String[][] directions={{"","up","zoom_in"},{"left","down","right"},{"","","zoom_out"}};
  String[][] labels={{"","↑","+"},{"←","↓","→"},{"","","−"}};
  for(int i=0;i<directions.length;i++){LinearLayout line=new LinearLayout(a);for(int j=0;j<3;j++){
   String direction=directions[i][j];if(direction.isEmpty()){line.addView(new android.view.View(a),new LinearLayout.LayoutParams(0,a.dp(42),1));continue;}
   Button b=a.button(labels[i][j],()->{
    if(closed||busy[0]||!a.visible||!a.admin()||a.generation!=generation||!auth.equals(a.token)||a.livePreview!=this)return;
    int pn;try{pn=Integer.parseInt(port.getText().toString());if(pn<1||pn>65535)throw new Exception();}catch(Exception e){status.setText("Проверьте порт");return;}
    org.json.JSONObject body=new org.json.JSONObject();try{body.put("id",row.optString("id")).put("revision",row.optLong("revision")).put("onvif_port",pn).put("username",login.getText().toString()).put("password",password.getText().toString()).put("direction",direction).put("confirmed",true);}catch(org.json.JSONException e){return;}
    busy[0]=true;for(Button x:buttons)x.setEnabled(false);status.setText("Выполнение…");
    a.executor.execute(()->{String message;try{message=client.post("/cameras/ptz",auth,body).optBoolean("acknowledged")?"Команда подтверждена. Проверьте положение камеры.":"Проверьте положение камеры";}catch(Exception e){message="Нет подтверждения. Проверьте, остановилась ли камера. Не повторяйте команду сразу.";}finally{body.remove("password");}final String result=message;a.handler.post(()->{if(!closed&&a.livePreview==this&&a.generation==generation&&auth.equals(a.token)){busy[0]=false;for(Button x:buttons)x.setEnabled(true);status.setText(result);}});});
   });if(ptzHold!=null)ptzHold.bind(b,direction);buttons.add(b);line.addView(b,new LinearLayout.LayoutParams(0,a.dp(42),1));
  }controls.addView(line);}panel.addView(controls);
 }
 private void exitPtz(){
  stop();ptzMode=false;
  if(ptzOverlay!=null){root.removeView(ptzOverlay);ptzOverlay=null;}
  menus(true);scheduleHide();
 }
 private void enterPtz(){
  if(ptzHold==null||ptzMode||!wide)return;
  stop();directionsPanel.setVisibility(View.GONE);ptzMode=true;menus(false);
  ptzOverlay=new FrameLayout(a);root.addView(ptzOverlay,new FrameLayout.LayoutParams(-1,-1));
  View stick=new View(a){
   final android.graphics.Paint paint=new android.graphics.Paint(3);
   float x,y; boolean touching; String selected;
   @Override protected void onDraw(android.graphics.Canvas c){
    float cx=getWidth()/2f,cy=getHeight()/2f,r=Math.min(cx,cy)-a.dp(2);
    paint.setColor(0x66777777);c.drawCircle(cx,cy,r,paint);
    paint.setColor(0xddffffff);paint.setTextSize(a.dp(20));paint.setTextAlign(android.graphics.Paint.Align.CENTER);
    c.drawText("↑",cx,cy-r*.68f,paint);c.drawText("↓",cx,cy+r*.82f,paint);
    c.drawText("←",cx-r*.76f,cy+a.dp(7),paint);c.drawText("→",cx+r*.76f,cy+a.dp(7),paint);
    c.drawText("↖",cx-r*.53f,cy-r*.45f,paint);c.drawText("↗",cx+r*.53f,cy-r*.45f,paint);
    c.drawText("↙",cx-r*.53f,cy+r*.62f,paint);c.drawText("↘",cx+r*.53f,cy+r*.62f,paint);
    paint.setColor(0xcc30343a);c.drawCircle(cx+x,cy+y,r*.29f,paint);
    paint.setColor(0xddffffff);paint.setStyle(android.graphics.Paint.Style.STROKE);paint.setStrokeWidth(a.dp(2));c.drawCircle(cx+x,cy+y,r*.29f,paint);paint.setStyle(android.graphics.Paint.Style.FILL);
   }
   void reset(){stop();touching=false;selected=null;x=y=0;invalidate();}
   @Override public boolean onTouchEvent(MotionEvent e){
    int action=e.getActionMasked();
    if(action==MotionEvent.ACTION_UP||action==MotionEvent.ACTION_CANCEL||action==MotionEvent.ACTION_POINTER_DOWN){reset();return true;}
    if(action==MotionEvent.ACTION_DOWN){reset();touching=true;getParent().requestDisallowInterceptTouchEvent(true);}
    if(!touching)return true;
    if(action==MotionEvent.ACTION_DOWN||action==MotionEvent.ACTION_MOVE){
     float dx=e.getX()-getWidth()/2f,dy=e.getY()-getHeight()/2f;
     double d=Math.hypot(dx,dy);float limit=getWidth()*.29f;
     float scale=(float)Math.min(1,limit/Math.max(1,d));x=dx*scale;y=dy*scale;
     if(d<a.dp(10)){selected=null;ptzHold.steer(this,null);x=y=0;}
     else if(d>a.dp(14)){
      String[] dirs={"right","down_right","down","down_left","left","up_left","up","up_right"};
      double angle=Math.toDegrees(Math.atan2(dy,dx));
      int sector=((int)Math.floor((angle+22.5+360)/45))%8;
      String next=dirs[sector];if(!next.equals(selected)){selected=next;ptzHold.steer(this,next);}
     }
     invalidate();
    }
    return true;
   }
   @Override public void onWindowFocusChanged(boolean focus){super.onWindowFocusChanged(focus);if(!focus)reset();}
   @Override protected void onDetachedFromWindow(){reset();super.onDetachedFromWindow();}
  };
  stick.setContentDescription("Джойстик PTZ");
  int size=a.dp(Math.min(180,Math.max(100,a.getResources().getConfiguration().screenHeightDp-64)));
  FrameLayout.LayoutParams sp=new FrameLayout.LayoutParams(size,size,Gravity.BOTTOM|Gravity.START);sp.setMargins(a.dp(16),0,0,a.dp(20));ptzOverlay.addView(stick,sp);
  Button close=control("×",this::exitPtz);close.setContentDescription("Закрыть управление PTZ");FrameLayout.LayoutParams cp=new FrameLayout.LayoutParams(a.dp(44),a.dp(44),Gravity.TOP|Gravity.END);ptzOverlay.addView(close,cp);
  LinearLayout rail=a.vertical();FrameLayout.LayoutParams rp=new FrameLayout.LayoutParams(a.dp(48),-2,Gravity.CENTER_VERTICAL|Gravity.END);ptzOverlay.addView(rail,rp);
  LinearLayout zoom=a.vertical();zoom.setVisibility(View.GONE);
  rail.addView(control("«",()->{stop();zoom.setVisibility(zoom.getVisibility()==View.VISIBLE?View.GONE:View.VISIBLE);}),-1,a.dp(44));
  rail.addView(zoom);
  Button plus=control("+",()->{}),minus=control("−",()->{});zoom.addView(plus,-1,a.dp(44));zoom.addView(minus,-1,a.dp(44));ptzHold.bind(plus,"zoom_in");ptzHold.bind(minus,"zoom_out");
 }
 void relayout(){
  if(closed)return;
  if(ptzMode)exitPtz();
  stop();tracking=false;
  if(directionsPanel!=null)directionsPanel.setVisibility(View.GONE);
  android.content.res.Configuration c=a.getResources().getConfiguration();
  boolean landscape=c.orientation==android.content.res.Configuration.ORIENTATION_LANDSCAPE;
  if(landscape)manual=false;
  wide=landscape||manual;
  fullscreen.setVisibility(landscape?View.GONE:View.VISIBLE);
  fullscreen.setText(manual?"Свернуть":"На экран");
  dialog.getWindow().getDecorView().setSystemUiVisibility(wide?
   View.SYSTEM_UI_FLAG_FULLSCREEN|View.SYSTEM_UI_FLAG_HIDE_NAVIGATION|View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY:View.SYSTEM_UI_FLAG_VISIBLE);
  int top=a.dp(52),height=Math.min(a.dp(c.screenWidthDp)*9/16,Math.max(a.dp(96),a.dp(c.screenHeightDp)-top-a.dp(105)));
  FrameLayout.LayoutParams videoParams=new FrameLayout.LayoutParams(-1,wide?-1:height);
  videoParams.topMargin=wide?0:top;frame.setLayoutParams(videoParams);
  FrameLayout.LayoutParams controls=new FrameLayout.LayoutParams(wide?a.dp(300):-1,wide?-2:-1,wide?Gravity.BOTTOM|Gravity.END:Gravity.TOP);
  controls.topMargin=wide?top:top+height;panel.setLayoutParams(controls);
  ((FrameLayout.LayoutParams)info.getLayoutParams()).topMargin=wide?top:0;
  info.requestLayout();menus(true);scheduleHide();
 }
 void show(){
  a.cameraDialog=dialog;dialog.show();dialog.setContentView(root);
  if(android.os.Build.VERSION.SDK_INT>=28){
   root.setOnApplyWindowInsetsListener((view,insets)->{
    android.view.DisplayCutout cut=insets.getDisplayCutout();
    if(cut==null)view.setPadding(0,0,0,0);
    else view.setPadding(cut.getSafeInsetLeft(),cut.getSafeInsetTop(),cut.getSafeInsetRight(),cut.getSafeInsetBottom());
    return insets;
   });
   root.requestApplyInsets();
  }
  dialog.getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
  dialog.getWindow().setLayout(-1,-1);relayout();stream.setWanted(true);
 }
 void close(){
  if(closed)return;closed=true;a.handler.removeCallbacks(hide);
  if(ptzHold!=null)ptzHold.close();stream.close();
  if(a.livePreview==this)a.livePreview=null;
  if(a.cameraDialog==dialog)a.cameraDialog=null;
  if(dialog.isShowing())dialog.dismiss();
 }
}
