package org.tuyaserver.mobile;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.view.View;
import org.json.JSONArray;
import org.json.JSONObject;

/** Read-only graph of server-calculated bounded history. Unknown values break the line. */
final class ResourceTrendView extends View {
 private final long[] times;
 private final double[] values;
 private final boolean percent;
 private final Paint paint=new Paint(Paint.ANTI_ALIAS_FLAG);
 ResourceTrendView(Context c,JSONArray rows,String key,String label,boolean percent){
  super(c);this.percent=percent;int n=Math.min(288,rows.length());times=new long[n];values=new double[n];
  double last=Double.NaN;
  for(int i=0;i<n;i++){
   JSONObject row=rows.optJSONObject(rows.length()-n+i);
   times[i]=row==null?0:row.optLong("ts",0);
   double v=row==null?Double.NaN:row.optDouble(key,Double.NaN);
   values[i]=Double.isFinite(v)&&v>=0&&(!percent||v<=100)?v:Double.NaN;
   last=values[i];
  }
  setContentDescription(label+": "+(Double.isFinite(last)?String.format(java.util.Locale.ROOT,"%.1f",last):"нет данных"));
  setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_YES);
 }
 @Override protected void onDraw(Canvas canvas){
  super.onDraw(canvas);int w=getWidth(),h=getHeight();if(w<20||h<20||times.length==0)return;
  float margin=8*getResources().getDisplayMetrics().density;
  double maximum=percent?100:1;
  if(!percent)for(double v:values)if(Double.isFinite(v))maximum=Math.max(maximum,v);
  long first=times[0],last=times[times.length-1];double duration=Math.max(1,last-first);
  paint.setStyle(Paint.Style.STROKE);paint.setColor(0xff64748b);paint.setStrokeWidth(1);
  canvas.drawLine(margin,h-margin,w-margin,h-margin,paint);
  canvas.drawLine(margin,margin,w-margin,margin,paint);
  Path line=new Path();boolean connected=false;long prev=0;
  for(int i=0;i<times.length;i++){
   if(times[i]<=0||!Double.isFinite(values[i])){connected=false;continue;}
   float x=(float)(margin+(w-2*margin)*(times[i]-first)/duration);
   float y=(float)(h-margin-(h-2*margin)*values[i]/maximum);
   if(connected&&times[i]>prev&&times[i]-prev<=900)line.lineTo(x,y);else line.moveTo(x,y);
   connected=true;prev=times[i];
  }
  paint.setColor(0xff38bdf8);paint.setStrokeWidth(2*getResources().getDisplayMetrics().density);canvas.drawPath(line,paint);
  paint.setStyle(Paint.Style.FILL);paint.setTextSize(11*getResources().getDisplayMetrics().scaledDensity);
  paint.setColor(0xff94a3b8);
  double v=values[values.length-1];canvas.drawText(Double.isFinite(v)?String.format(java.util.Locale.ROOT,"%.1f",v):"—",margin,h-margin,paint);
 }
}
