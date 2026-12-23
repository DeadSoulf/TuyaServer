package org.tuyaserver.mobile;
import android.view.MotionEvent;
import android.widget.Button;
import org.json.JSONObject;
final class PtzHold {
 private final MainActivity a; private final Api api; private final String auth; private final JSONObject row; private final java.util.function.BooleanSupplier valid;
 private final java.util.concurrent.ExecutorService start=java.util.concurrent.Executors.newSingleThreadExecutor(), signals=java.util.concurrent.Executors.newSingleThreadExecutor();
 private String id,direction; private boolean pending,closed;
 PtzHold(MainActivity a,JSONObject row,java.util.function.BooleanSupplier valid){this.a=a;this.api=a.api;this.auth=a.token;this.row=row;this.valid=valid;}
 private JSONObject body(String phase,String key,String dir)throws Exception{return new JSONObject().put("id",row.optString("id")).put("revision",row.optLong("revision")).put("onvif_port",80).put("username","").put("password","").put("direction",dir).put("confirmed",true).put("phase",phase).put("hold_id",key);}
 private final java.util.concurrent.ExecutorService stops=java.util.concurrent.Executors.newSingleThreadExecutor();
 private android.view.View pressed;
 private boolean signalBusy;
 void bind(Button b,String dir){
  b.setOnClickListener(v->{if(!closed&&!pending&&pressed==null&&valid.getAsBoolean())submit(dir,null);});
  b.setOnTouchListener((v,e)->{
   switch(e.getActionMasked()){
    case MotionEvent.ACTION_DOWN:
     if(!closed&&!pending&&pressed==null&&valid.getAsBoolean()){
      pressed=b;direction=dir;b.setPressed(true);
      if(row.optBoolean("ptz_hold"))a.handler.postDelayed(begin,200);
     }
     break;
    case MotionEvent.ACTION_MOVE:
     if(pressed==b&&(e.getX()<0||e.getY()<0||e.getX()>=b.getWidth()||e.getY()>=b.getHeight()))stop();
     break;
    case MotionEvent.ACTION_UP:
     if(pressed==b){boolean tap=id==null;stop();if(tap)b.performClick();}
     break;
    case MotionEvent.ACTION_POINTER_DOWN:case MotionEvent.ACTION_CANCEL:stop();break;
   }
   return true;
  });
  b.addOnAttachStateChangeListener(new android.view.View.OnAttachStateChangeListener(){
   public void onViewAttachedToWindow(android.view.View v){}
   public void onViewDetachedFromWindow(android.view.View v){if(pressed==b)stop();}
  });
 }
 boolean engage(android.view.View view,String dir){
  if(closed||pending||pressed!=null||!valid.getAsBoolean()||!row.optBoolean("ptz_hold"))return false;
  pressed=view;direction=dir;view.setPressed(true);begin.run();return true;
 }
 private boolean active(){return pressed!=null&&pressed.hasWindowFocus()&&pressed.isShown()&&valid.getAsBoolean();}
 private final Runnable begin=()->{
  if(!active()){stop();return;}
  id=java.util.UUID.randomUUID().toString();submit(direction,id);scheduleKeep();
 };
 private void scheduleKeep(){a.handler.postDelayed(tick,250);}
 private void submit(String dir,String key){
  pending=true;
  start.execute(()->{
   try{api.post("/cameras/ptz",auth,body(key==null?null:"start",key,dir));}
   catch(Exception failure){a.handler.post(()->{if(!closed&&valid.getAsBoolean())android.widget.Toast.makeText(a,"PTZ · команда не подтверждена",android.widget.Toast.LENGTH_SHORT).show();});}
   finally{a.handler.post(()->{pending=false;if(key!=null&&key.equals(id))stop();});}
  });
 }
 private final Runnable tick=this::heartbeat;
 private void heartbeat(){
  if(id==null)return;
  if(!active()){stop();return;}
  String key=id,dir=direction;
  if(!signalBusy){
   signalBusy=true;
   signals.execute(()->{
    try{api.post("/cameras/ptz",auth,body("keep",key,dir));}
    catch(Exception ignored){}finally{a.handler.post(()->signalBusy=false);}
   });
  }
  scheduleKeep();
 };
 void stop(){
  String key=id,dir=direction;id=null;
  if(pressed!=null)pressed.setPressed(false);pressed=null;
  a.handler.removeCallbacks(begin);a.handler.removeCallbacks(tick);
  if(key!=null)stops.execute(()->{try{api.post("/cameras/ptz",auth,body("stop",key,dir));}catch(Exception ignored){}});
 }
 void close(){if(closed)return;closed=true;stop();start.shutdown();signals.shutdown();stops.shutdown();}
}
