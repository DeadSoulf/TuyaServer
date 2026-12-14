package org.tuyaserver.mobile;

/** One bounded recovery policy for grid and single-camera playback. */
final class LivePolicy {
 static final int CONNECT_MS=10000, STALL_MS=12000, SNAPSHOT_MS=4000;
 private final boolean hasSub,hevcSupported,preferSub;
 private int failures,choice;
 LivePolicy(boolean preferSub,boolean hasSub,boolean hevcSupported){
  this.preferSub=preferSub&&hasSub;this.hasSub=hasSub;this.hevcSupported=hevcSupported;
 }
 boolean sub(){return hasSub&&(preferSub ? (choice%(hevcSupported?4:2)<(hevcSupported?2:1)) : (choice%(hevcSupported?4:2)>=(hevcSupported?2:1)));}
 boolean hevc(){return hevcSupported&&(choice%2==1);}
 long failed(){choice=(choice+1)%4;failures=Math.min(1000,failures+1);return Math.min(15000,500L<<Math.min(5,failures-1));}
 void reset(){failures=0;choice=0;}
 void healthy(){failures=0;}
 static boolean visible(int height,int full){return full>0&&height*2>=full;}
}
