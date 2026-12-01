package org.tuyaserver.mobile;
import android.content.Context;
import android.graphics.*;
import android.view.View;
import org.json.*;

final class HistoryPlot extends View{
 final JSONObject data;final String unit;final Paint p=new Paint(Paint.ANTI_ALIAS_FLAG);
 HistoryPlot(Context c,JSONObject d,String u){super(c);data=d;unit=u;setContentDescription("График истории "+u);}
 @Override protected void onDraw(Canvas c){
  super.onDraw(c);c.drawColor(0xff151517);
  JSONArray a=data.optJSONArray("points");p.setColor(0xffb6b1aa);p.setTextSize(13*getResources().getDisplayMetrics().scaledDensity);
  if(a==null||a.length()==0){c.drawText("Нет данных",16,36,p);return;}
  float density=getResources().getDisplayMetrics().density;float l=64*density,r=getWidth()-12*density,t=22*density,b=getHeight()-42*density;if(r<=l||b<=t)return;
  double min=Double.POSITIVE_INFINITY,max=Double.NEGATIVE_INFINITY;
  for(int i=0;i<a.length();i++){JSONObject x=a.optJSONObject(i);if(x==null)continue;double v=x.optDouble("value");if(Double.isFinite(v)){min=Math.min(min,v);max=Math.max(max,v);}}
  if(!Double.isFinite(min)){c.drawText("Нет данных",16,36,p);return;}
  if(max==min){min-=Math.max(1,Math.abs(min)*.05);max+=Math.max(1,Math.abs(max)*.05);}
  long start=data.optLong("start"),end=data.optLong("end"),bucket=data.optLong("bucket");if(end<=start)return;
  p.setStrokeWidth(1);
  for(int k=0;k<=4;k++){float y=t+(b-t)*k/4;p.setColor(0xff474348);c.drawLine(l,y,r,y,p);p.setColor(0xffb6b1aa);c.drawText(String.format(java.util.Locale.ROOT,"%.1f",max-(max-min)*k/4),4,y+p.getTextSize()/3,p);}
  p.setColor(0xffe4bd78);p.setStrokeWidth(3);float px=0,py=0;long previous=Long.MIN_VALUE;
  for(int i=0;i<a.length();i++){JSONObject x=a.optJSONObject(i);if(x==null)continue;long ts=x.optLong("bucket");double v=x.optDouble("value");if(!Double.isFinite(v)||ts<start-bucket||ts>end)continue;
   float xx=l+(r-l)*(float)Math.max(0,Math.min(1,(double)(ts-start)/(end-start))),yy=t+(b-t)*(float)((max-v)/(max-min));
   if(previous!=Long.MIN_VALUE&&bucket>0&&ts-previous<=bucket&&ts>previous)c.drawLine(px,py,xx,yy,p);c.drawCircle(xx,yy,3,p);px=xx;py=yy;previous=ts;
   }
  p.setColor(MainActivity.MUTED);p.setTextSize(Math.min(12*density, p.getTextSize()));
  java.text.SimpleDateFormat format=new java.text.SimpleDateFormat(end-start<=172800L?"HH:mm":"dd.MM",java.util.Locale.ROOT);
  format.setTimeZone(java.util.TimeZone.getDefault());
  for(int i=0;i<3;i++){long ts=start+(end-start)*i/2;float xx=l+(r-l)*i/2;String label=format.format(new java.util.Date(ts*1000L));p.setTextAlign(i==0?Paint.Align.LEFT:i==2?Paint.Align.RIGHT:Paint.Align.CENTER);c.drawText(label,xx,b+17*density,p);}
  p.setTextAlign(Paint.Align.LEFT);c.drawText(unit+" · местное время",l,getHeight()-7*density,p);
 }
}
