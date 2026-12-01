package org.tuyaserver.mobile;
/** Seven rolling 24-hour slots. Hourly server usage buckets are indivisible;
 * missing readings remain missing (never fabricated zeros). */
final class WeekUsage {
 final long start,end,bucket;
 final double[] sums=new double[7];
 final boolean[] seen=new boolean[7];
 WeekUsage(long start,long end,long bucket){if(start<0||end-start!=604800L||bucket!=3600L)throw new IllegalArgumentException("week");this.start=start;this.end=end;this.bucket=bucket;}
 void add(long ts,double value,long count){
  if(ts<start-bucket||ts>end||!Double.isFinite(value)||value<0||count<=0)return;
  int i=(int)Math.min(6,Math.max(0,(ts-start)/86400L));
  double sum=sums[i]+value;if(!Double.isFinite(sum))return;sums[i]=sum;seen[i]=true;
 }
 double maximum(){double m=0;for(int i=0;i<7;i++)if(seen[i])m=Math.max(m,sums[i]);return m;}
 long slotEnd(int i){return start+(i+1)*86400L;}
}
