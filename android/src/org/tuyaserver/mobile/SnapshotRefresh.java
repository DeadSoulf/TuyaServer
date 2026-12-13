package org.tuyaserver.mobile;

// UI thread only. Delays are measured from completion, never from dispatch.
final class SnapshotRefresh {
 static final int INTERVAL_MS=3000;
 private boolean automatic,loading,closed;
 private int failures;
 boolean automatic(){return automatic;}
 boolean loading(){return loading;}
 boolean begin(){
  if(closed||loading)return false;
  loading=true;
  return true;
 }
 void setAutomatic(boolean enabled){
  automatic=enabled&&!closed;
  failures=0;
 }
 int complete(boolean success,int status){
  if(closed||!loading)return 0;
  loading=false;
  if(success)failures=0;
  else if(status==401||status==403||status==404||++failures>=3)automatic=false;
  if(!automatic)return 0;
  return INTERVAL_MS<<failures;
 }
 void close(){closed=true;automatic=false;loading=false;}
}
