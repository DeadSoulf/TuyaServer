package org.tuyaserver.mobile;
import android.content.Context;
import android.graphics.*;
import android.view.*;
final class PatternView extends View{
 interface Done{void done(String code);}
 private final Paint paint=new Paint(Paint.ANTI_ALIAS_FLAG);private final PatternCode code=new PatternCode();private final Done done;
 private float x,y;private boolean dragging=false;
 PatternView(Context c,Done d){super(c);done=d;setContentDescription("Графический ключ: девять точек. Проведите по пяти или более точкам.");setSaveEnabled(false);}
 private float step(){return Math.min(getWidth(),getHeight())/3f;}
 private float cx(int n){return (getWidth()-step()*2)/2+step()*(n%3);}
 private float cy(int n){return (getHeight()-step()*2)/2+step()*(n/3);}
 private void hit(float x,float y){for(int i=0;i<9;i++)if(Math.hypot(x-cx(i),y-cy(i))<=step()*.30f){code.add(i);break;}}
 void reset(){dragging=false;code.reset();invalidate();}
 @Override protected void onDraw(Canvas c){
  super.onDraw(c);String s=code.value();paint.setColor(0xff23c8a5);paint.setStrokeWidth(Math.max(3,step()*.055f));paint.setStrokeCap(Paint.Cap.ROUND);paint.setStyle(Paint.Style.STROKE);
  for(int i=1;i<s.length();i++){int a=s.charAt(i-1)-'0',b=s.charAt(i)-'0';c.drawLine(cx(a),cy(a),cx(b),cy(b),paint);}
  if(dragging&&!s.isEmpty()){int a=s.charAt(s.length()-1)-'0';c.drawLine(cx(a),cy(a),x,y,paint);}
  paint.setStyle(Paint.Style.FILL);for(int n=0;n<9;n++){boolean selected=s.indexOf(String.valueOf(n))>=0;paint.setColor(selected?0xff23c8a5:0xff777b82);c.drawCircle(cx(n),cy(n),step()*.095f,paint);}
 }
 @Override public boolean onTouchEvent(MotionEvent e){
  switch(e.getActionMasked()){
   case MotionEvent.ACTION_DOWN:code.reset();dragging=true;getParent().requestDisallowInterceptTouchEvent(true);break;
   case MotionEvent.ACTION_MOVE:if(!dragging)return true;for(int i=0;i<e.getHistorySize();i++)hit(e.getHistoricalX(i),e.getHistoricalY(i));break;
   case MotionEvent.ACTION_POINTER_DOWN:case MotionEvent.ACTION_CANCEL:reset();getParent().requestDisallowInterceptTouchEvent(false);return true;
   case MotionEvent.ACTION_UP:if(!dragging)return true;hit(e.getX(),e.getY());String result=code.value();reset();getParent().requestDisallowInterceptTouchEvent(false);performClick();done.done(result);return true;
   default:return true;
  }
  x=e.getX();y=e.getY();hit(x,y);invalidate();return true;
 }
 @Override public boolean performClick(){super.performClick();return true;}
}
