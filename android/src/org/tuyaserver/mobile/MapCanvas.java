package org.tuyaserver.mobile;
import android.content.Context;
import android.graphics.*;
import android.view.*;
import org.json.*;
import java.util.*;

final class MapCanvas extends View{
 interface OpenDevice{void open(JSONObject d);}
 final JSONArray objects;JSONArray devices;boolean editing=false,snap=true,resizing=false;int selected=-1;float startW,startH,startX,startY;Runnable onSelection=()->{},onChanged=()->{};final OpenDevice action;final Paint p=new Paint(Paint.ANTI_ALIAS_FLAG);
 final Map<String,Bitmap> artwork=new HashMap<>();
 final Paint imagePaint=new Paint(Paint.ANTI_ALIAS_FLAG|Paint.FILTER_BITMAP_FLAG);
 final ScaleGestureDetector zoom;float scale=1,ox=0,oy=0,lastX,lastY,downX,downY;boolean moved=false,multi=false;
 MapCanvas(Context c,JSONArray a,JSONArray d,OpenDevice fn){super(c);objects=a;devices=d;action=fn;setContentDescription("Интерактивная карта дома");zoom=new ScaleGestureDetector(c,new ScaleGestureDetector.SimpleOnScaleGestureListener(){@Override public boolean onScale(ScaleGestureDetector detector){multi=true;float n=Math.max(.025f,Math.min(12f,scale*detector.getScaleFactor()));float x=detector.getFocusX(),y=detector.getFocusY();ox=x-(x-ox)*n/scale;oy=y-(y-oy)*n/scale;scale=n;invalidate();return true;}});}
 boolean rect(JSONObject o){return Arrays.asList("building","room","wall","door","window","furniture").contains(o.optString("kind"));}
 float f(JSONObject o,String k){return (float)o.optDouble(k,0);}
 void updateDevices(JSONArray d){devices=d;invalidate();}
 JSONObject selectedObject(){return objects.optJSONObject(selected);}
 float bounded(float v,float lo,float hi){return Math.max(lo,Math.min(hi,snap?Math.round(v/20)*20:Math.round(v)));}
 void put(JSONObject o,String key,double value){try{o.put(key,value);}catch(JSONException ignored){}}
 void choose(int i){selected=i;onSelection.run();invalidate();}
 float[] local(JSONObject o,float x,float y){double a=Math.toRadians(-f(o,"angle"));float dx=x-f(o,"x"),dy=y-f(o,"y");return new float[]{(float)(dx*Math.cos(a)-dy*Math.sin(a)),(float)(dx*Math.sin(a)+dy*Math.cos(a))};}
 int hit(float x,float y){String[] order={"device","camera","furniture","door","window","wall","room","building"};for(String kind:order)for(int i=objects.length()-1;i>=0;i--){JSONObject o=objects.optJSONObject(i);if(o==null||!kind.equals(o.optString("kind")))continue;float[] v=local(o,x,y);if(rect(o)?v[0]>=0&&v[1]>=0&&v[0]<=f(o,"w")&&v[1]<=f(o,"h"):Math.hypot(v[0],v[1])<=Math.max(16,24/scale))return i;}return -1;}
 @Override protected void onSizeChanged(int w,int h,int oldw,int oldh){fit();}
 void fit(){if(getWidth()==0||getHeight()==0)return;
  float left=Float.POSITIVE_INFINITY,top=left,right=Float.NEGATIVE_INFINITY,bottom=right;
  for(int i=0;i<objects.length();i++){JSONObject o=objects.optJSONObject(i);if(o==null)continue;float x=f(o,"x"),y=f(o,"y"),r="camera".equals(o.optString("kind"))?f(o,"range"):16;
   if(rect(o)){double a=Math.toRadians(f(o,"angle"));float w=f(o,"w"),h=f(o,"h");for(float u:new float[]{0,w})for(float v:new float[]{0,h}){float xx=x+(float)(u*Math.cos(a)-v*Math.sin(a)),yy=y+(float)(u*Math.sin(a)+v*Math.cos(a));left=Math.min(left,xx);right=Math.max(right,xx);top=Math.min(top,yy);bottom=Math.max(bottom,yy);}}else{left=Math.min(left,x-r);top=Math.min(top,y-r);right=Math.max(right,x+r);bottom=Math.max(bottom,y+r);}
   right=Math.max(right,x+16+o.optString("name").length()*8);if("device".equals(o.optString("kind"))){right=Math.max(right,x+210);bottom=Math.max(bottom,y+24);}}
  if(!Float.isFinite(left)){scale=1;ox=getWidth()/2f;oy=getHeight()/2f;}else{scale=Math.max(.025f,Math.min(12f,Math.min((getWidth()-32)/Math.max(1,right-left),(getHeight()-32)/Math.max(1,bottom-top))));ox=getWidth()/2f-(left+right)*scale/2;oy=getHeight()/2f-(top+bottom)*scale/2;}invalidate();
 }
 JSONObject find(String id){if(id.isEmpty())return null;for(int i=0;i<devices.length();i++){JSONObject d=devices.optJSONObject(i);if(d!=null&&id.equals(d.optString("id")))return d;}return null;}
 Bitmap picture(String type){
  Bitmap b=artwork.get(type);if(b!=null)return b;
  int id=DeviceArtwork.resource(getContext(),type);if(id==0)return null;
  b=BitmapFactory.decodeResource(getResources(),id);if(b!=null)artwork.put(type,b);return b;
 }
 @Override protected void onDraw(Canvas c){
  c.drawColor(0xff121214);c.save();c.translate(ox,oy);c.scale(scale,scale);
  for(String kind:new String[]{"building","room","wall","window","door","furniture","camera","device"})for(int i=0;i<objects.length();i++){JSONObject o=objects.optJSONObject(i);if(o==null||!kind.equals(o.optString("kind")))continue;float x=f(o,"x"),y=f(o,"y");
   p.setStyle(Paint.Style.FILL);p.setColor(0xff302c26);
   if(rect(o)){c.save();c.rotate(f(o,"angle"),x,y);RectF r=new RectF(x,y,x+f(o,"w"),y+f(o,"h"));switch(kind){case "wall":p.setColor(0xffa99b88);break;case "window":p.setColor(0xff6aabc3);break;case "door":p.setColor(0xffb88d57);break;case "furniture":p.setColor(0xff64564b);break;default:break;}c.drawRoundRect(r,kind.equals("room")?4:1,kind.equals("room")?4:1,p);p.setStyle(Paint.Style.STROKE);p.setStrokeWidth(i==selected&&editing?3:1.5f);p.setColor(0xffe4bd78);c.drawRoundRect(r,2,2,p);if(kind.equals("door")){float l=f(o,"w");c.drawArc(new RectF(x-l,y-l,x+l,y+l),0,90,false,p);c.drawLine(x,y,x,y+l,p);}p.setStyle(Paint.Style.FILL);if(editing&&i==selected){float z=8/scale;c.drawRect(r.right-z,r.bottom-z,r.right+z,r.bottom+z,p);}c.restore();}
   else{
    if(kind.equals("camera")){float r=f(o,"range");p.setColor(0x448ee3b5);c.drawArc(new RectF(x-r,y-r,x+r,y+r),f(o,"angle")-f(o,"fov")/2,f(o,"fov"),true,p);}
    JSONObject d=find(o.optString("device"));p.setColor(d!=null&&d.optBoolean("online")&&d.optBoolean("fresh")?0xff166534:0xff494348);c.drawCircle(x,y,12,p);p.setStyle(Paint.Style.STROKE);p.setColor(0xffe4bd78);p.setStrokeWidth(1.5f);c.drawCircle(x,y,12,p);p.setStyle(Paint.Style.FILL);
    Bitmap b=picture(kind.equals("camera")?"camera":DeviceArtwork.type(d));if(b!=null)c.drawBitmap(b,null,new RectF(x-11,y-11,x+11,y+11),imagePaint);
   }p.setTextSize(13);p.setColor(0xfff4f1eb);if(editing||!Arrays.asList("wall","door","window","furniture").contains(kind))c.drawText(o.optString("name"),x+(rect(o)?8:16),y+(rect(o)?20:4),p);
   if(kind.equals("device")){String value=reading(find(o.optString("device")));if(!value.isEmpty()){p.setTextSize(14);p.setTypeface(Typeface.DEFAULT_BOLD);p.setStyle(Paint.Style.STROKE);p.setStrokeWidth(3);p.setColor(0xff28241d);c.drawText(value,x+16,y+20,p);p.setStyle(Paint.Style.FILL);p.setColor(0xfff4f1eb);c.drawText(value,x+16,y+20,p);p.setTypeface(Typeface.DEFAULT);}}
   if(editing&&i==selected&&!rect(o)){p.setStyle(Paint.Style.STROKE);p.setStrokeWidth(2);p.setColor(0xffe4bd78);c.drawCircle(x,y,15,p);p.setStyle(Paint.Style.FILL);}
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
 @Override public boolean onTouchEvent(MotionEvent e){
  zoom.onTouchEvent(e);switch(e.getActionMasked()){
   case MotionEvent.ACTION_DOWN:getParent().requestDisallowInterceptTouchEvent(true);downX=lastX=e.getX();downY=lastY=e.getY();multi=moved=false;resizing=false;if(editing){float x=(downX-ox)/scale,y=(downY-oy)/scale;JSONObject prior=selectedObject();if(prior!=null&&rect(prior)){float[] q=local(prior,x,y);resizing=Math.hypot(q[0]-f(prior,"w"),q[1]-f(prior,"h"))<=20/scale;}if(!resizing)choose(hit(x,y));JSONObject o=selectedObject();if(o!=null){startX=f(o,"x");startY=f(o,"y");startW=f(o,"w");startH=f(o,"h");}}return true;
   case MotionEvent.ACTION_POINTER_DOWN:multi=true;return true;
   case MotionEvent.ACTION_MOVE:if(!multi&&!zoom.isInProgress()){float x=e.getX(),y=e.getY();if(Math.hypot(x-downX,y-downY)>8)moved=true;if(moved){JSONObject o=editing?selectedObject():null;if(o!=null){float dx=(x-downX)/scale,dy=(y-downY)/scale;if(resizing){double a=Math.toRadians(f(o,"angle"));put(o,"w",bounded(startW+(float)(dx*Math.cos(a)+dy*Math.sin(a)),20,1000));put(o,"h",bounded(startH+(float)(-dx*Math.sin(a)+dy*Math.cos(a)),20,1000));}else{put(o,"x",bounded(startX+dx,-4000,4000));put(o,"y",bounded(startY+dy,-4000,4000));}}else{ox+=x-lastX;oy+=y-lastY;}invalidate();}lastX=x;lastY=y;}return true;
   case MotionEvent.ACTION_UP:getParent().requestDisallowInterceptTouchEvent(false);if(editing){if(moved&&!multi&&selectedObject()!=null)onChanged.run();return true;}if(!moved&&!multi){performClick();float x=(e.getX()-ox)/scale,y=(e.getY()-oy)/scale;for(int i=objects.length()-1;i>=0;i--){JSONObject o=objects.optJSONObject(i);if(o==null||rect(o))continue;if(Math.hypot(x-f(o,"x"),y-f(o,"y"))<=Math.max(16,24/scale)){JSONObject d=find(o.optString("device"));if(d!=null){action.open(d);break;}}}}return true;
   case MotionEvent.ACTION_CANCEL:getParent().requestDisallowInterceptTouchEvent(false);return true;
  }return true;
 }
 @Override public boolean performClick(){super.performClick();return true;}
}
