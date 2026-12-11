package org.tuyaserver.mobile;
/** UI-thread-only terminal callback gate. A paused Activity defers, a stopped
 * Activity cancels, and stale or duplicate callbacks cannot consume a result. */
final class BiometricAttempt {
 private int generation,serial;
 private boolean active,completed;
 private Runnable pending;
 void begin(int g,int n){cancel();generation=g;serial=n;active=true;}
 void cancel(){active=false;completed=false;pending=null;}
 void complete(int g,int n,boolean visible,Runnable action){
  if(!active||completed||generation!=g||serial!=n)return;
  completed=true;pending=action;
  if(visible)resume(g,n);
 }
 void resume(int g,int n){
  if(!active||generation!=g||serial!=n||pending==null)return;
  Runnable action=pending;cancel();action.run();
 }
}
