package org.tuyaserver.mobile;
import android.view.MotionEvent;
import android.widget.Button;
import org.json.JSONObject;
final class PtzHold {
 private final MainActivity a; private final Api api; private final String auth; private final JSONObject row; private final java.util.function.BooleanSupplier valid;
 private final java.util.concurrent.ExecutorService start=java.util.concurrent.Executors.newSingleThreadExecutor(), signals=java.util.concurrent.Executors.newSingleThreadExecutor();
 private volatile String id; private String direction; private boolean pending,closed;
 PtzHold(MainActivity a,JSONObject row,java.util.function.BooleanSupplier valid){this.a=a;this.api=a.api;this.auth=a.token;this.row=row;this.valid=valid;}
 private JSONObject body(String phase,String key,String dir)throws Exception{return new JSONObject().put("id",row.optString("id")).put("revision",row.optLong("revision")).put("onvif_port",80).put("username","").put("password","").put("direction",dir).put("confirmed",true).put("phase",phase).put("hold_id",key);}
 private final java.util.concurrent.ExecutorService stops=java.util.concurrent.Executors.newSingleThreadExecutor();
 private android.view.View pressed;
 private boolean signalBusy;
 private android.view.View desiredView;
 private String desiredDirection;
 private boolean uncertain;
 void steer(android.view.View view,String dir){
  if(closed||uncertain)return;
  if(dir==null){stop();return;}
  if(view==pressed&&dir.equals(direction))return;
  if(pressed!=null)stop();
  desiredView=view;desiredDirection=dir;resumeDesired();
 }
 private void resumeDesired(){
  if(closed||uncertain||pending||desiredView==null)return;
  android.view.View v=desiredView;String d=desiredDirection;
  desiredView=null;desiredDirection=null;
  if(v.hasWindowFocus()&&v.isShown()&&valid.getAsBoolean())engage(v,d);
 }
 void bind(Button b,String dir){
  b.setOnClickListener(v->{if(!closed&&!uncertain&&!pending&&pressed==null&&valid.getAsBoolean())submit(dir,null);});
  b.setOnTouchListener((v,e)->{
   switch(e.getActionMasked()){
    case MotionEvent.ACTION_DOWN:
     if(!closed&&!uncertain&&!pending&&pressed==null&&valid.getAsBoolean()){
      b.getParent().requestDisallowInterceptTouchEvent(true);pressed=b;direction=dir;b.setPressed(true);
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
  if(closed||uncertain||pending||pressed!=null||!valid.getAsBoolean()||!row.optBoolean("ptz_hold"))return false;
  pressed=view;direction=dir;view.setPressed(true);begin.run();return true;
 }
 private boolean active(){return pressed!=null&&pressed.hasWindowFocus()&&pressed.isShown()&&valid.getAsBoolean();}
 private final Runnable begin=()->{
  if(!active()){stop();return;}
  id=java.util.UUID.randomUUID().toString();submit(direction,id);scheduleKeep(100);
 };
 private void scheduleKeep(int delay){a.handler.postDelayed(tick,delay);}
 private void submit(String dir,String key){
  pending=true;
  start.execute(()->{
   boolean ok=false,rejected=false;
   try{ok=api.post("/cameras/ptz",auth,body(key==null?null:"start",key,dir)).optBoolean("acknowledged");}
   catch(Api.Failure failure){
    // Core rejects a conflicting hold before invoking the native driver.
    rejected=key!=null&&failure.status==409;
   }catch(Exception unknown){/* Keep the interlock on ambiguous transport failures. */}
   final boolean confirmed=ok,conflict=rejected;
   a.handler.post(()->{
    pending=false;
    if(conflict){
     boolean stillPressed=key.equals(id);
     stop(); // Discard queued direction changes. Never replay a rejected gesture.
     if(stillPressed&&!closed&&valid.getAsBoolean())
      android.widget.Toast.makeText(a,"PTZ · движение не началось. Нажмите ещё раз.",android.widget.Toast.LENGTH_SHORT).show();
     return;
    }
    if(!confirmed){
     uncertain=true;stop();
     if(!closed)android.widget.Toast.makeText(a,"PTZ · Проверьте положение камеры и откройте просмотр заново.",android.widget.Toast.LENGTH_LONG).show();
     return;
    }
    if(key!=null&&key.equals(id))stop();
    resumeDesired();
   });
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
    try{if(key.equals(id))api.post("/cameras/ptz",auth,body("keep",key,dir));}
    catch(Exception failure){
     android.util.Log.w("TuyaPTZ","Keep "+(failure instanceof Api.Failure?Integer.toString(((Api.Failure)failure).status):failure.getClass().getSimpleName()));
    }finally{a.handler.post(()->signalBusy=false);}
   });
  }
  scheduleKeep(250);
 };
 void stop(){
  desiredView=null;desiredDirection=null;
  String key=id,dir=direction;id=null;
  if(pressed!=null)pressed.setPressed(false);pressed=null;
  a.handler.removeCallbacks(begin);a.handler.removeCallbacks(tick);
  if(key!=null)stops.execute(()->{try{api.post("/cameras/ptz",auth,body("stop",key,dir));}catch(Exception ignored){a.handler.post(()->{if(!closed&&valid.getAsBoolean())android.widget.Toast.makeText(a,"PTZ: Stop не подтверждён сервером",android.widget.Toast.LENGTH_LONG).show();});}});
 }
 void close(){if(closed)return;closed=true;stop();start.shutdown();signals.shutdown();stops.shutdown();}
}
