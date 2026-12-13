package org.tuyaserver.mobile;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.view.MotionEvent;
import android.view.View;
import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.Locale;

/** Time-based archive, independent of the server's physical file boundaries. */
final class ArchiveTimeline extends View {
 interface Seek {void at(long second);}
 private final Paint paint=new Paint(Paint.ANTI_ALIAS_FLAG);
 private final Seek callback;
 private long dayStart,dayEnd,start,end,cursor;
 private long[] starts=new long[0],ends=new long[0];
 private int minutes=1440;
 private boolean dragging;
 ArchiveTimeline(MainActivity a,Seek seek){super(a);callback=seek;setContentDescription("Временная шкала архива; выберите время");setFocusable(true);}
 void setRanges(long first,long last,long[] s,long[] e){
  dayStart=first;dayEnd=last;starts=s;ends=e;cursor=last;zoom(minutes);
 }
 void zoom(int m){
  minutes=m;long span=Math.min(dayEnd-dayStart,m*60L);
  start=Math.max(dayStart,Math.min(dayEnd-span,cursor-span/2));end=start+span;invalidate();
 }
 void cursor(long second){
  if(dragging)return;cursor=second;
  if(second<start||second>end)zoom(minutes);else invalidate();
 }
 private float px(long second){return getWidth()*(float)(second-start)/Math.max(1,end-start);}
 private String time(long t){return new SimpleDateFormat(minutes<=60?"HH:mm:ss":"HH:mm",Locale.getDefault()).format(new Date(t*1000L));}
 @Override protected void onDraw(Canvas c){
  super.onDraw(c);float w=getWidth(),h=getHeight(),d=getResources().getDisplayMetrics().density;
  paint.setColor(0xff20252b);c.drawRect(0,h*.35f,w,h*.73f,paint);
  if(end<=start)return;
  paint.setColor(0xff4a91d8);
  for(int i=0;i<starts.length;i++){if(ends[i]<=start||starts[i]>=end)continue;c.drawRect(Math.max(0,px(starts[i])),h*.35f,Math.min(w,px(ends[i])),h*.73f,paint);}
  paint.setTextSize(11*d);paint.setColor(0xffd6d9df);
  for(int i=0;i<=4;i++){long t=start+(end-start)*i/4;String label=time(t);float x=w*i/4f;c.drawText(label,Math.max(0,Math.min(w-paint.measureText(label),x-paint.measureText(label)/2)),h*.93f,paint);}
  float x=Math.max(0,Math.min(w,px(cursor)));paint.setColor(0xffeab771);paint.setStrokeWidth(2*d);c.drawLine(x,h*.27f,x,h*.78f,paint);
  String label=time(cursor);c.drawText(label,Math.max(0,Math.min(w-paint.measureText(label),x-paint.measureText(label)/2)),h*.20f,paint);
 }
 @Override public boolean onTouchEvent(MotionEvent event){
  if(end<=start||getWidth()==0)return false;
  switch(event.getActionMasked()){
   case MotionEvent.ACTION_DOWN:dragging=true;getParent().requestDisallowInterceptTouchEvent(true);break;
   case MotionEvent.ACTION_MOVE:break;
   case MotionEvent.ACTION_UP:dragging=false;getParent().requestDisallowInterceptTouchEvent(false);break;
   case MotionEvent.ACTION_CANCEL:dragging=false;getParent().requestDisallowInterceptTouchEvent(false);return true;
   default:return true;
  }
  cursor=Math.min(end-1,ArchiveRange.position(start,end,event.getX()/getWidth()));invalidate();
  if(event.getActionMasked()==MotionEvent.ACTION_UP){performClick();callback.at(cursor);}return true;
 }
 @Override public boolean performClick(){super.performClick();return true;}
}
