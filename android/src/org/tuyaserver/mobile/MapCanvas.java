package org.tuyaserver.mobile;
import android.content.Context;
import android.graphics.*;
import android.view.*;
import org.json.*;
import java.util.*;

final class MapCanvas extends View{
 interface OpenDevice{void open(JSONObject d);}
 final JSONArray objects,devices;final OpenDevice action;final Paint p=new Paint(Paint.ANTI_ALIAS_FLAG);
 final Map<String,Bitmap> artwork=new HashMap<>();
 final Paint imagePaint=new Paint(Paint.ANTI_ALIAS_FLAG|Paint.FILTER_BITMAP_FLAG);
 final ScaleGestureDetector zoom;float scale=1,ox=0,oy=0,lastX,lastY,downX,downY;boolean moved=false,multi=false;
 MapCanvas(Context c,JSONArray a,JSONArray d,OpenDevice fn){super(c);objects=a;devices=d;action=fn;setContentDescription("Интерактивная карта дома");zoom=new ScaleGestureDetector(c,new ScaleGestureDetector.SimpleOnScaleGestureListener(){@Override public boolean onScale(ScaleGestureDetector detector){multi=true;float n=Math.max(.025f,Math.min(12f,scale*detector.getScaleFactor()));float x=detector.getFocusX(),y=detector.getFocusY();ox=x-(x-ox)*n/scale;oy=y-(y-oy)*n/scale;scale=n;invalidate();return true;}});}
 boolean rect(JSONObject o){return "building".equals(o.optString("kind"))||"room".equals(o.optString("kind"));}
 float f(JSONObject o,String k){return (float)o.optDouble(k,0);}
 @Override protected void onSizeChanged(int w,int h,int oldw,int oldh){fit();}
 void fit(){if(getWidth()==0||getHeight()==0)return;
  float left=Float.POSITIVE_INFINITY,top=left,right=Float.NEGATIVE_INFINITY,bottom=right;
  for(int i=0;i<objects.length();i++){JSONObject o=objects.optJSONObject(i);if(o==null)continue;float x=f(o,"x"),y=f(o,"y"),r="camera".equals(o.optString("kind"))?f(o,"range"):16;
   left=Math.min(left,rect(o)?x:x-r);top=Math.min(top,rect(o)?y:y-r);right=Math.max(right,Math.max(rect(o)?x+f(o,"w"):x+r,x+16+o.optString("name").length()*8));bottom=Math.max(bottom,rect(o)?y+f(o,"h"):y+r);}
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
  for(String kind:new String[]{"building","room","camera","device"})for(int i=0;i<objects.length();i++){JSONObject o=objects.optJSONObject(i);if(o==null||!kind.equals(o.optString("kind")))continue;float x=f(o,"x"),y=f(o,"y");
   p.setStyle(Paint.Style.FILL);p.setColor(0xff302c26);
   if(rect(o)){RectF r=new RectF(x,y,x+f(o,"w"),y+f(o,"h"));c.drawRoundRect(r,5,5,p);p.setStyle(Paint.Style.STROKE);p.setStrokeWidth(1.5f);p.setColor(0xff8b7453);c.drawRoundRect(r,5,5,p);p.setStyle(Paint.Style.FILL);}
   else{
    if(kind.equals("camera")){float r=f(o,"range");p.setColor(0x448ee3b5);c.drawArc(new RectF(x-r,y-r,x+r,y+r),f(o,"angle")-f(o,"fov")/2,f(o,"fov"),true,p);}
    JSONObject d=find(o.optString("device"));p.setColor(d!=null&&d.optBoolean("online")&&d.optBoolean("fresh")?0xff166534:0xff494348);c.drawCircle(x,y,12,p);p.setStyle(Paint.Style.STROKE);p.setColor(0xffe4bd78);p.setStrokeWidth(1.5f);c.drawCircle(x,y,12,p);p.setStyle(Paint.Style.FILL);
    Bitmap b=picture(kind.equals("camera")?"camera":DeviceArtwork.type(d));if(b!=null)c.drawBitmap(b,null,new RectF(x-11,y-11,x+11,y+11),imagePaint);
   }p.setTextSize(13);p.setColor(0xfff4f1eb);c.drawText(o.optString("name"),x+(rect(o)?8:16),y+(rect(o)?20:4),p);
  }c.restore();
 }
 @Override public boolean onTouchEvent(MotionEvent e){
  zoom.onTouchEvent(e);switch(e.getActionMasked()){
   case MotionEvent.ACTION_DOWN:getParent().requestDisallowInterceptTouchEvent(true);downX=lastX=e.getX();downY=lastY=e.getY();multi=moved=false;return true;
   case MotionEvent.ACTION_POINTER_DOWN:multi=true;return true;
   case MotionEvent.ACTION_MOVE:if(!multi&&!zoom.isInProgress()){float x=e.getX(),y=e.getY();if(Math.hypot(x-downX,y-downY)>8)moved=true;if(moved){ox+=x-lastX;oy+=y-lastY;invalidate();}lastX=x;lastY=y;}return true;
   case MotionEvent.ACTION_UP:getParent().requestDisallowInterceptTouchEvent(false);if(!moved&&!multi){performClick();float x=(e.getX()-ox)/scale,y=(e.getY()-oy)/scale;for(int i=objects.length()-1;i>=0;i--){JSONObject o=objects.optJSONObject(i);if(o==null||rect(o))continue;if(Math.hypot(x-f(o,"x"),y-f(o,"y"))<=Math.max(16,24/scale)){JSONObject d=find(o.optString("device"));if(d!=null){action.open(d);break;}}}}return true;
   case MotionEvent.ACTION_CANCEL:getParent().requestDisallowInterceptTouchEvent(false);return true;
  }return true;
 }
 @Override public boolean performClick(){super.performClick();return true;}
}
