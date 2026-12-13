package org.tuyaserver.mobile;

/** Single-slot handoff on the UI thread. A seek or close discards unread media. */
final class VideoWindow {
 private byte[] data;
 private int next=-1;
 private boolean waiting;
 void begin(int target){clear();next=target;}
 boolean offer(int target,byte[] bytes){
  if(target<0||target!=next||data!=null){wipe(bytes);return false;}
  data=bytes;return waiting;
 }
 boolean expect(int target){
  if(target<0||target!=next)return false;
  waiting=true;return true;
 }
 byte[] take(){
  if(!waiting||data==null)return null;
  byte[] result=data;data=null;clear();return result;
 }
 void clear(){wipe(data);data=null;waiting=false;next=-1;}
 static void wipe(byte[] b){if(b!=null)java.util.Arrays.fill(b,(byte)0);}
 static int find(long[] ends,long second){
  int low=0,high=ends.length;
  while(low<high){int mid=(low+high)>>>1;if(ends[mid]<=second)low=mid+1;else high=mid;}
  return low<ends.length?low:-1;
 }
}
