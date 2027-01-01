package org.tuyaserver.mobile;
import android.content.Context;
import android.graphics.*;
import android.view.*;
import org.json.*;
import java.util.*;

final class MapCanvas extends View{
 interface MoveMarker{void move(String marker,float x,float y);}
 MoveMarker mover;
 private JSONObject dragging;
 private float dragX,dragY;
 void setMover(MoveMarker callback){mover=callback;dragging=null;invalidate();}
 boolean draggingMarker(){return dragging!=null;}
 private JSONObject hitMarker(float x,float y){
  JSONObject hit=null;
  double distance=Math.max(16*scale,24*getResources().getDisplayMetrics().density);
  for(int i=objects.length()-1;i>=0;i--){
   JSONObject o=objects.optJSONObject(i);
   if(o==null||o.optString("device").isEmpty()||!("device".equals(o.optString("kind"))||"camera".equals(o.optString("kind"))))continue;
   double d=Math.hypot(x-ox-f(o,"x")*scale,y-oy-f(o,"y")*scale);
   if(d<distance){hit=o;distance=d;}
  }
  return hit;
 }
 private float coordinate(float initial,float delta){return Math.max(-4000f,Math.min(4000f,initial+delta/scale));}
 interface OpenDevice{void open(JSONObject d);}
 interface OpenCameraMarker{void open(JSONObject marker);}
 private final JSONArray objects;JSONArray devices;final OpenDevice action;final OpenCameraMarker cameraAction;final Paint p=new Paint(Paint.ANTI_ALIAS_FLAG);
 private final int touchSlop;
 private String markerLabel(JSONObject o){return "camera".equals(o.optString("kind"))&&o.optString("device").isEmpty()?o.optString("name")+" · без привязки":o.optString("name");}
 final Map<String,Bitmap> artwork=new HashMap<>();
 Bitmap background;boolean backgroundDecoded=false;
 final Paint imagePaint=new Paint(Paint.ANTI_ALIAS_FLAG|Paint.FILTER_BITMAP_FLAG);
 final ScaleGestureDetector zoom;float scale=1,ox=0,oy=0,lastX,lastY,downX,downY;boolean moved=false,multi=false;
 MapCanvas(Context c,JSONArray a,JSONArray d,OpenDevice fn,OpenCameraMarker camera){super(c);objects=a;devices=d;action=fn;cameraAction=camera;touchSlop=ViewConfiguration.get(c).getScaledTouchSlop();setContentDescription("Интерактивная карта дома");zoom=new ScaleGestureDetector(c,new ScaleGestureDetector.SimpleOnScaleGestureListener(){@Override public boolean onScale(ScaleGestureDetector detector){multi=true;float n=Math.max(.025f,Math.min(12f,scale*detector.getScaleFactor()));float x=detector.getFocusX(),y=detector.getFocusY();ox=x-(x-ox)*n/scale;oy=y-(y-oy)*n/scale;scale=n;invalidate();return true;}});}
 boolean rect(JSONObject o){return Arrays.asList("building","room","wall","door","window","furniture","image").contains(o.optString("kind"));}
 float f(JSONObject o,String k){return (float)o.optDouble(k,0);}
 void updateDevices(JSONArray d){devices=d;invalidate();}
 @Override protected void onSizeChanged(int w,int h,int oldw,int oldh){fit();}
 void fit(){if(getWidth()==0||getHeight()==0)return;
  float left=Float.POSITIVE_INFINITY,top=left,right=Float.NEGATIVE_INFINITY,bottom=right;
  for(int i=0;i<objects.length();i++){JSONObject o=objects.optJSONObject(i);if(o==null)continue;float x=f(o,"x"),y=f(o,"y"),r="camera".equals(o.optString("kind"))?f(o,"range"):16;
   if(rect(o)){double a=Math.toRadians(f(o,"angle"));float w=f(o,"w"),h=f(o,"h");for(float u:new float[]{0,w})for(float v:new float[]{0,h}){float xx=x+(float)(u*Math.cos(a)-v*Math.sin(a)),yy=y+(float)(u*Math.sin(a)+v*Math.cos(a));left=Math.min(left,xx);right=Math.max(right,xx);top=Math.min(top,yy);bottom=Math.max(bottom,yy);}}else{left=Math.min(left,x-r);top=Math.min(top,y-r);right=Math.max(right,x+r);bottom=Math.max(bottom,y+r);}
   right=Math.max(right,x+16+markerLabel(o).length()*8);if("device".equals(o.optString("kind"))){right=Math.max(right,x+210);bottom=Math.max(bottom,y+24);}}
  if(!Float.isFinite(left)){scale=1;ox=getWidth()/2f;oy=getHeight()/2f;}else{scale=Math.max(.025f,Math.min(12f,Math.min((getWidth()-32)/Math.max(1,right-left),(getHeight()-32)/Math.max(1,bottom-top))));ox=getWidth()/2f-(left+right)*scale/2;oy=getHeight()/2f-(top+bottom)*scale/2;}invalidate();
 }
 JSONObject find(String id){if(id.isEmpty())return null;for(int i=0;i<devices.length();i++){JSONObject d=devices.optJSONObject(i);if(d!=null&&id.equals(d.optString("id")))return d;}return null;}
 Bitmap picture(String type){
  Bitmap b=artwork.get(type);if(b!=null)return b;
  int id=DeviceArtwork.resource(getContext(),type);if(id==0)return null;
  b=BitmapFactory.decodeResource(getResources(),id);if(b!=null)artwork.put(type,b);return b;
 }
 JSONObject roomFor(JSONObject o){
  String id=o.optString("room");JSONObject found=null;
  for(int i=0;i<objects.length();i++){JSONObject r=objects.optJSONObject(i);if(r==null||!"room".equals(r.optString("kind")))continue;
   if(!id.isEmpty()){if(id.equals(r.optString("id")))return r;continue;}
   double a=Math.toRadians(-f(r,"angle")),dx=f(o,"x")-f(r,"x"),dy=f(o,"y")-f(r,"y"),u=dx*Math.cos(a)-dy*Math.sin(a),v=dx*Math.sin(a)+dy*Math.cos(a);
   if(u>=0&&v>=0&&u<=f(r,"w")&&v<=f(r,"h"))found=r;
  }return found;
 }
 String roomTemperature(JSONObject o){if(!"device".equals(o.optString("kind"))||roomFor(o)==null)return "";String t=reading(find(o.optString("device"))).split(" · ",2)[0];return t.endsWith(" °C")?t:"";}
 @Override protected void onDraw(Canvas c){
  c.drawColor(0xff121214);c.save();c.translate(ox,oy);c.scale(scale,scale);
  for(int i=0;i<objects.length();i++){JSONObject o=objects.optJSONObject(i);if(o==null||!"image".equals(o.optString("kind")))continue;
   if(!backgroundDecoded){backgroundDecoded=true;String raw=o.optString("image");if(raw.length()<=150000)try{byte[] bytes=android.util.Base64.decode(raw,android.util.Base64.DEFAULT);BitmapFactory.Options opts=new BitmapFactory.Options();opts.inJustDecodeBounds=true;BitmapFactory.decodeByteArray(bytes,0,bytes.length,opts);if(opts.outWidth>0&&opts.outHeight>0&&opts.outWidth<=4096&&opts.outHeight<=4096&&"image/webp".equals(opts.outMimeType))background=BitmapFactory.decodeByteArray(bytes,0,bytes.length);}catch(IllegalArgumentException ignored){}}
   if(background!=null){float x=f(o,"x"),y=f(o,"y"),w=f(o,"w"),h=f(o,"h"),k=Math.min(w/background.getWidth(),h/background.getHeight()),bw=background.getWidth()*k,bh=background.getHeight()*k;float l=x+(w-bw)/2,t=y+(h-bh)/2;c.save();c.rotate(f(o,"angle"),x,y);c.drawBitmap(background,null,new RectF(l,t,l+bw,t+bh),imagePaint);c.restore();}break;
  }
  for(String kind:new String[]{"building","room","wall","window","door","furniture","camera","device"})for(int i=0;i<objects.length();i++){JSONObject o=objects.optJSONObject(i);if(o==null||!kind.equals(o.optString("kind")))continue;float x=f(o,"x"),y=f(o,"y");
   if(mover==null&&!roomTemperature(o).isEmpty())continue;
   if(o==dragging){x=dragX;y=dragY;}
   p.setStyle(Paint.Style.FILL);p.setColor(0xff302c26);
   if(rect(o)){c.save();c.rotate(f(o,"angle"),x,y);RectF r=new RectF(x,y,x+f(o,"w"),y+f(o,"h"));switch(kind){case "wall":p.setColor(0xffa99b88);break;case "window":p.setColor(0xff6aabc3);break;case "door":p.setColor(0xffb88d57);break;case "furniture":p.setColor(0xff64564b);break;default:break;}c.drawRoundRect(r,kind.equals("room")?4:1,kind.equals("room")?4:1,p);p.setStyle(Paint.Style.STROKE);p.setStrokeWidth(1.5f);p.setColor(0xffe4bd78);c.drawRoundRect(r,2,2,p);if(kind.equals("door")){float l=f(o,"w");c.drawArc(new RectF(x-l,y-l,x+l,y+l),0,90,false,p);c.drawLine(x,y,x,y+l,p);}p.setStyle(Paint.Style.FILL);c.restore();}
   else{
    if(kind.equals("camera")){float r=f(o,"range");p.setColor(0x448ee3b5);c.drawArc(new RectF(x-r,y-r,x+r,y+r),f(o,"angle")-f(o,"fov")/2,f(o,"fov"),true,p);}
    JSONObject d=find(o.optString("device"));p.setColor(d!=null&&d.optBoolean("online")&&d.optBoolean("fresh")?0xff166534:0xff494348);c.drawCircle(x,y,12,p);p.setStyle(Paint.Style.STROKE);p.setColor(0xffe4bd78);p.setStrokeWidth(1.5f);c.drawCircle(x,y,12,p);p.setStyle(Paint.Style.FILL);
    Bitmap b=picture(kind.equals("camera")?"camera":DeviceArtwork.type(d));if(b!=null)c.drawBitmap(b,null,new RectF(x-11,y-11,x+11,y+11),imagePaint);
   }p.setTextSize(13);p.setColor(0xfff4f1eb);if(!Arrays.asList("wall","door","window","furniture").contains(kind))c.drawText(markerLabel(o),x+(rect(o)?8:16),y+(rect(o)?20:4),p);
   if(kind.equals("device")){String value=reading(find(o.optString("device")));if(!value.isEmpty()){p.setTextSize(14);p.setTypeface(Typeface.DEFAULT_BOLD);p.setStyle(Paint.Style.STROKE);p.setStrokeWidth(3);p.setColor(0xff28241d);c.drawText(value,x+16,y+20,p);p.setStyle(Paint.Style.FILL);p.setColor(0xfff4f1eb);c.drawText(value,x+16,y+20,p);p.setTypeface(Typeface.DEFAULT);}}
  }
  for(int i=0;i<objects.length();i++){JSONObject r=objects.optJSONObject(i);if(r==null||!"room".equals(r.optString("kind")))continue;
   if(mover!=null)continue;ArrayList<String> values=new ArrayList<>();for(int j=0;j<objects.length();j++){JSONObject o=objects.optJSONObject(j);if(o==null)continue;JSONObject room=roomFor(o);if(room==null||!room.optString("id").equals(r.optString("id")))continue;String t=roomTemperature(o);if(!t.isEmpty())values.add(t);}
   if(values.isEmpty())continue;
   double a=Math.toRadians(f(r,"angle"));float w=f(r,"w"),h=f(r,"h"),x=f(r,"x")+(float)(w*Math.cos(a)-h*Math.sin(a))/2,y=f(r,"y")+(float)(w*Math.sin(a)+h*Math.cos(a))/2;
   p.setTypeface(Typeface.DEFAULT_BOLD);p.setTextSize(44);float widest=1;for(String t:values)widest=Math.max(widest,p.measureText(t));float size=Math.min(44,Math.min(44*w*.85f/widest,h/(values.size()*1.5f)));p.setTextSize(size);p.setColor(0x73edf4ff);p.setTextAlign(Paint.Align.CENTER);
   for(int j=0;j<values.size();j++)c.drawText(values.get(j),x,y+(j-(values.size()-1)/2f)*size*1.2f-(p.ascent()+p.descent())/2,p);
   p.setTextAlign(Paint.Align.LEFT);p.setTypeface(Typeface.DEFAULT);
  }c.restore();
 }
 String reading(JSONObject d){
  if(d==null)return "";String transport=d.optString("transport"),kind=d.optString("kind");
  JSONArray ms=d.optJSONArray("metrics");JSONObject temp=null,hum=null;
  if(ms!=null)for(int i=0;i<ms.length();i++){JSONObject m=ms.optJSONObject(i);if(m==null)continue;
   if(temp==null&&!"Температура корпуса".equals(m.optString("label"))&&!Arrays.asList("smart_meter","metering_breaker","three_phase_meter").contains(kind)&&TileTemperature.isActualTemperature(transport,m.optString("id"),m.optString("dp"),m.optString("unit"),m.optString("kind"),m.optString("class")))temp=m;
   if(hum==null&&"%".equals(m.optString("unit"))&&("humidity".equals(m.optString("id"))||"101".equals(m.optString("dp"))||"humidity".equals(m.optString("class"))||"Влажность".equals(m.optString("label"))))hum=m;
  }
  String t=temp!=null||kind.contains("climate")?TileTemperature.display(temp!=null&&TileTemperature.measurementFresh(d.optBoolean("fresh"),transport,temp.opt("age_seconds")),temp==null?null:temp.opt("value")):"";
  if(hum!=null){Object v=hum.opt("value");boolean valid=TileTemperature.measurementFresh(d.optBoolean("fresh"),transport,hum.opt("age_seconds"))&&v instanceof Number&&Double.isFinite(((Number)v).doubleValue())&&((Number)v).doubleValue()>=0&&((Number)v).doubleValue()<=100;String h=valid?java.text.NumberFormat.getNumberInstance(new Locale("ru")).format(v)+" %":"— %";t+=(t.isEmpty()?"":" · ")+h;}
  return t;
 }
 private void openTap(float x,float y,boolean camerasOnly){
  ArrayList<MapTapTarget.Marker> targets=new ArrayList<>();
  for(int i=0;i<objects.length();i++){
   JSONObject o=objects.optJSONObject(i);if(o==null)continue;
   boolean camera="camera".equals(o.optString("kind"));
   if(!camera&&(!"device".equals(o.optString("kind"))||find(o.optString("device"))==null||!roomTemperature(o).isEmpty()))continue;
   targets.add(new MapTapTarget.Marker(i,camera,f(o,"x"),f(o,"y")));
  }
  int index=MapTapTarget.nearest(targets,x,y,ox,oy,scale,getResources().getDisplayMetrics().density,camerasOnly);
  if(index<0)return;
  JSONObject marker=objects.optJSONObject(index);if(marker==null)return;
  performClick();
  if("camera".equals(marker.optString("kind")))cameraAction.open(marker);
  else{JSONObject device=find(marker.optString("device"));if(device!=null)action.open(device);}
 }
 @Override public boolean onTouchEvent(MotionEvent e){
  zoom.onTouchEvent(e);switch(e.getActionMasked()){
   case MotionEvent.ACTION_DOWN:getParent().requestDisallowInterceptTouchEvent(true);downX=lastX=e.getX();downY=lastY=e.getY();multi=moved=false;
    dragging=mover==null?null:hitMarker(downX,downY);
    if(dragging!=null){dragX=f(dragging,"x");dragY=f(dragging,"y");}
    return true;
   case MotionEvent.ACTION_POINTER_DOWN:dragging=null;invalidate();multi=true;return true;
   case MotionEvent.ACTION_MOVE:if(!multi&&!zoom.isInProgress()){float x=e.getX(),y=e.getY();if(Math.hypot(x-downX,y-downY)>touchSlop)moved=true;if(moved){
     if(dragging!=null){dragX=coordinate(f(dragging,"x"),x-downX);dragY=coordinate(f(dragging,"y"),y-downY);}
     else{ox+=x-lastX;oy+=y-lastY;}
     invalidate();
    }lastX=x;lastY=y;}return true;
   case MotionEvent.ACTION_UP:getParent().requestDisallowInterceptTouchEvent(false);
    boolean tap=!moved&&!multi&&Math.hypot(e.getX()-downX,e.getY()-downY)<=touchSlop;
    if(mover!=null){
     JSONObject marker=dragging;dragging=null;invalidate();
     if(marker!=null&&moved&&!multi)mover.move(marker.optString("id"),dragX,dragY);
     else if(tap)openTap(e.getX(),e.getY(),true);
     return true;
    }
    if(tap)openTap(e.getX(),e.getY(),false);return true;
   case MotionEvent.ACTION_CANCEL:dragging=null;invalidate();getParent().requestDisallowInterceptTouchEvent(false);return true;
  }return true;
 }
 @Override public boolean performClick(){super.performClick();return true;}
}
