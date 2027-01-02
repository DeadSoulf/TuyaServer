package org.tuyaserver.mobile;

import android.app.*;
import android.app.job.*;
import android.content.*;
import android.os.*;
import java.lang.ref.WeakReference;
import java.util.concurrent.Future;
import org.json.JSONObject;

/** Optional summary checks while an unlocked admin session remains in memory. */
public final class AlertJob extends JobService {
 private static final int JOB=2781,NOTICE=2782;
 static final int PERMISSION=2783;
 private static final String CHANNEL="tuya.alert.summary";
 private static WeakReference<MainActivity> owner=new WeakReference<>(null);
 private static int previous=-1;
 private static long previousId;
 private Future<?> work;
 private JobParameters active;

 static boolean enabled(MainActivity a){return owner.get()==a;}
 static void disable(MainActivity a){
  if(!enabled(a))return;
  owner.clear();previous=-1;
  a.getSystemService(JobScheduler.class).cancel(JOB);
  a.getSystemService(NotificationManager.class).cancel(NOTICE);
 }
 static void enable(MainActivity a){
  if(!a.admin()||a.token==null||a.isDestroyed())return;
  NotificationManager nm=a.getSystemService(NotificationManager.class);
  if(Build.VERSION.SDK_INT>=26){
   nm.createNotificationChannel(new NotificationChannel(CHANNEL,"События дома",NotificationManager.IMPORTANCE_DEFAULT));
   if(nm.getNotificationChannel(CHANNEL).getImportance()==NotificationManager.IMPORTANCE_NONE){a.status.setText("Разрешите канал «События дома» в настройках Android");return;}
  }
  if(!nm.areNotificationsEnabled()){a.status.setText("Уведомления отключены в Android");return;}
  JobInfo job=new JobInfo.Builder(JOB,new ComponentName(a,AlertJob.class))
   .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY).setPeriodic(15*60*1000L).build();
  if(a.getSystemService(JobScheduler.class).schedule(job)==JobScheduler.RESULT_SUCCESS){
   owner=new WeakReference<>(a);previous=-1;
  }else a.status.setText("Android не запланировал проверку уведомлений");
 }
 @Override public boolean onStartJob(JobParameters params){
  MainActivity a=owner.get();
  if(a==null){getSystemService(JobScheduler.class).cancel(JOB);return false;}
  if(a.visible||!a.admin()||a.token==null||a.isDestroyed())return false;
  final Api client=a.api;
  final String token=a.token;
  final int generation=a.generation;
  active=params;
  work=a.executor.submit(()->{
   int unread=-1;long latest=0;
   try{
    JSONObject data=client.get("/alerts/summary",token);
    unread=data.optInt("unread",-1);latest=data.optLong("latest_unread_id",0);
   }catch(Api.Failure e){if(e.status==401||e.status==403)unread=-2;}
   catch(Exception ignored){}
   final int count=unread;final long latestId=latest;
   new Handler(Looper.getMainLooper()).post(()->{
    if(active!=params)return;
    active=null;work=null;
    try{
     if(!enabled(a)||a.generation!=generation||client!=a.api||!token.equals(a.token)||!a.admin())return;
     if(count==-2){disable(a);return;}
     if(!a.visible&&count>=0)showCount(count,latestId);
    }finally{jobFinished(params,false);}
   });
  });
  return true;
 }
 private void showCount(int count,long latestId){
  NotificationManager nm=getSystemService(NotificationManager.class);
  if(count==0){nm.cancel(NOTICE);previous=0;previousId=0;return;}
  if((count==previous&&latestId==previousId)||!nm.areNotificationsEnabled())return;
  Intent launch=new Intent(this,MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP|Intent.FLAG_ACTIVITY_SINGLE_TOP);
  PendingIntent open=PendingIntent.getActivity(this,NOTICE,launch,PendingIntent.FLAG_IMMUTABLE|PendingIntent.FLAG_UPDATE_CURRENT);
  Notification.Builder b=Build.VERSION.SDK_INT>=26?new Notification.Builder(this,CHANNEL):new Notification.Builder(this);
  Notification n=b.setSmallIcon(R.drawable.nav_automation).setContentTitle("HomeAiServer")
   .setContentText("Непрочитанных уведомлений · "+count).setContentIntent(open)
   .setVisibility(Notification.VISIBILITY_SECRET).setAutoCancel(true).build();
  try{nm.notify(NOTICE,n);previous=count;previousId=latestId;}catch(SecurityException ignored){}
 }
 @Override public boolean onStopJob(JobParameters params){
  if(active==params){active=null;if(work!=null)work.cancel(true);work=null;}
  return false;
 }
}
