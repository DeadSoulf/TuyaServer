package org.tuyaserver.mobile;
public final class WeekUsageTest{
 public static void main(String[] args){
  long s=1700000000L;WeekUsage w=new WeekUsage(s,s+604800,3600);
  w.add(s-100,2,1);w.add(s+7200,3,1);w.add(s+86400,0,1);w.add(s+604800,4,1);
  w.add(s-3601,100,1);w.add(s+604801,100,1);w.add(s+172800,Double.NaN,1);w.add(s+172800,-5,1);w.add(s+172800,7,0);
  if(w.sums[0]!=5||!w.seen[0]||w.sums[1]!=0||!w.seen[1]||w.seen[2]||w.sums[6]!=4||w.maximum()!=5)throw new AssertionError("week bins");
  try{new WeekUsage(s,s+86400,3600);throw new AssertionError("invalid range");}catch(IllegalArgumentException expected){}
  System.out.println("WEEK USAGE PASS: rolling intervals, missing vs zero, invalid readings and boundaries");
 }
}
