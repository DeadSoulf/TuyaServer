package org.tuyaserver.mobile;
import android.content.Context;
import android.graphics.*;
import android.view.View;
import org.json.*;

final class HistoryPlot extends View{
 final JSONObject data;final String unit;final Paint p=new Paint(Paint.ANTI_ALIAS_FLAG);
 HistoryPlot(Context c,JSONObject d,String u){super(c);data=d;unit=u;setContentDescription("График истории "+u);}
 @Override protected void onDraw(Canvas c){
  super.onDraw(c);c.drawColor(MainActivity.BG);
  JSONArray a=data.optJSONArray("points");float density=getResources().getDisplayMetrics().density;float sp=getResources().getDisplayMetrics().scaledDensity;p.setColor(MainActivity.MUTED);p.setTextAlign(Paint.Align.LEFT);p.setTextSize(12*sp);
  if(a==null||a.length()==0){c.drawText("Нет данных",12*density,24*density,p);return;}
  double min=Double.POSITIVE_INFINITY,max=Double.NEGATIVE_INFINITY;
  for(int i=0;i<a.length();i++){JSONObject x=a.optJSONObject(i);if(x==null)continue;double v=x.optDouble("value");if(Double.isFinite(v)){min=Math.min(min,v);max=Math.max(max,v);}}
  if(!Double.isFinite(min)){c.drawText("Нет данных",12*density,24*density,p);return;}
  if(max==min){min-=Math.max(1,Math.abs(min)*.05);max+=Math.max(1,Math.abs(max)*.05);}
  long start=data.optLong("start"),end=data.optLong("end"),bucket=data.optLong("bucket");if(end<=start)return;
  String[] labels=new String[5];float widest=0;for(int k=0;k<=4;k++){labels[k]=String.format(java.util.Locale.getDefault(),"%.1f",max-(max-min)*k/4);widest=Math.max(widest,p.measureText(labels[k]));}
  float l=widest+16*density,r=getWidth()-12*density,t=12*density+p.getTextSize(),b=getHeight()-16*density-2*p.getTextSize();if(r-l<40*density||b-t<24*density){c.drawText("Недостаточно места для графика",8*density,24*density,p);return;}
  p.setStrokeWidth(density);
  for(int k=0;k<=4;k++){float y=t+(b-t)*k/4;p.setColor(0xff353538);c.drawLine(l,y,r,y,p);p.setColor(MainActivity.MUTED);p.setTextAlign(Paint.Align.RIGHT);c.drawText(labels[k],l-8*density,y+p.getTextSize()/3,p);}
  p.setColor(MainActivity.GOLD);p.setStrokeWidth(2*density);float px=0,py=0;long previous=Long.MIN_VALUE;
  for(int i=0;i<a.length();i++){JSONObject x=a.optJSONObject(i);if(x==null)continue;long ts=x.optLong("bucket");double v=x.optDouble("value");if(!Double.isFinite(v)||ts<start-bucket||ts>end)continue;
   float xx=l+(r-l)*(float)Math.max(0,Math.min(1,(double)(ts-start)/(end-start))),yy=t+(b-t)*(float)((max-v)/(max-min));
   if(previous!=Long.MIN_VALUE&&bucket>0&&ts-previous<=bucket&&ts>previous)c.drawLine(px,py,xx,yy,p);c.drawCircle(xx,yy,2*density,p);px=xx;py=yy;previous=ts;
   }
  p.setColor(MainActivity.MUTED);p.setTextSize(12*sp);
  java.text.SimpleDateFormat format=new java.text.SimpleDateFormat(end-start<=172800L?"HH:mm":"dd.MM",java.util.Locale.ROOT);
  format.setTimeZone(java.util.TimeZone.getDefault());
  String startLabel=format.format(new java.util.Date(start*1000L)),endLabel=format.format(new java.util.Date(end*1000L));
  int ticks=(r-l>=3*Math.max(p.measureText(startLabel),p.measureText(endLabel))+16*density)?3:2;
  for(int i=0;i<ticks;i++){long ts=start+(end-start)*i/(ticks-1);float xx=l+(r-l)*i/(ticks-1);String label=format.format(new java.util.Date(ts*1000L));p.setTextAlign(i==0?Paint.Align.LEFT:i==ticks-1?Paint.Align.RIGHT:Paint.Align.CENTER);c.drawText(label,xx,b+p.getTextSize()+4*density,p);}
  p.setTextAlign(Paint.Align.LEFT);String footer=unit+" · местное время";if(p.measureText(footer)>getWidth()-16*density)footer=unit;c.drawText(footer,8*density,getHeight()-6*density,p);
 }
}
