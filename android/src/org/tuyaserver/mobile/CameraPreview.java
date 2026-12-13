package org.tuyaserver.mobile;

import android.app.AlertDialog;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.widget.Button;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.io.IOException;
import java.util.concurrent.Future;

// Only the existing authorized JPEG route is used. No media URLs or disk cache.
final class CameraPreview implements Runnable {
 private final MainActivity a;
 private final String id,auth;
 private final Api client;
 private final int generation;
 private final AlertDialog dialog;
 private final Button manual,automatic;
 private final ImageView image;
 private final TextView info;
 private final SnapshotRefresh state=new SnapshotRefresh();
 private Future<?> pending;
 private boolean closed;

 CameraPreview(MainActivity activity,String camera,String title){
  a=activity;id=camera;auth=a.token;client=a.api;generation=a.generation;
  LinearLayout panel=a.vertical();
  panel.setPadding(a.dp(16),a.dp(12),a.dp(16),a.dp(12));
  info=a.text("Получение кадра…",14,MainActivity.MUTED);
  panel.addView(info);
  image=new ImageView(a);
  image.setAdjustViewBounds(true);
  image.setScaleType(ImageView.ScaleType.FIT_CENTER);
  panel.addView(image,new LinearLayout.LayoutParams(-1,a.dp(210)));
  manual=a.button("Обновить кадр",this);
  automatic=a.button("Автообновление · 3 с",this::toggle);
  panel.addView(manual);
  panel.addView(automatic);
  android.widget.ScrollView scroll=new android.widget.ScrollView(a);
  scroll.addView(panel);
  dialog=new AlertDialog.Builder(a).setTitle(title).setView(scroll).setNegativeButton("Закрыть",null).create();
  dialog.setOnDismissListener(x->close());
 }
 void show(){a.cameraDialog=dialog;dialog.show();run();}
 private boolean current(){
  return !closed&&a.snapshotPreview==this&&a.cameraDialog==dialog&&dialog.isShowing()
    &&a.visible&&a.admin()&&generation==a.generation&&client==a.api&&auth.equals(a.token)
    &&(a.cameraPage()||a.tab==MainActivity.MAP);
 }
 private void controls(){
  automatic.setText(state.automatic()?"Остановить автообновление":"Автообновление · 3 с");
  manual.setEnabled(!state.loading()&&!state.automatic());
 }
 private void toggle(){
  if(!current())return;
  a.handler.removeCallbacks(this);
  state.setAutomatic(!state.automatic());
  controls();
  if(state.automatic()&&!state.loading())run();
 }
 @Override public void run(){
  if(!current()||!state.begin())return;
  controls();
  pending=a.executor.submit(()->{
   try{
    byte[] bytes=client.cameraFrame(id,auth);
    if(Thread.currentThread().isInterrupted())return;
    BitmapFactory.Options bounds=new BitmapFactory.Options();
    bounds.inJustDecodeBounds=true;
    BitmapFactory.decodeByteArray(bytes,0,bytes.length,bounds);
    if(bounds.outWidth<=0||bounds.outHeight<=0||bounds.outWidth>4096||bounds.outHeight>2160)
     throw new IOException("Image size");
    Bitmap bitmap=BitmapFactory.decodeByteArray(bytes,0,bytes.length);
    if(bitmap==null)throw new IOException("Image decode");
    a.handler.post(()->finish(bitmap,200));
   }catch(Exception ex){
    int code=ex instanceof Api.Failure?((Api.Failure)ex).status:0;
    a.handler.post(()->finish(null,code));
   }
  });
 }
 private void finish(Bitmap bitmap,int code){
  if(!current()){if(bitmap!=null)bitmap.recycle();close();return;}
  pending=null;
  int delay=state.complete(bitmap!=null,code);
  if(code==401){close();a.entryScreen("Сессия истекла. Разблокируйте вход.");return;}
  if(code==403){close();a.status.setText("Нет доступа к камере.");return;}
  if(bitmap!=null){
   image.setImageBitmap(bitmap);
   String time=android.text.format.DateFormat.format("HH:mm:ss",System.currentTimeMillis()).toString();
   info.setText("Получено в "+time+" · не прямой эфир");
  }else{
   image.setImageDrawable(null);
   info.setText(delay>0?"Кадр недоступен. Повтор через "+delay/1000+" с.":"Кадр недоступен. Проверьте связь.");
  }
  controls();
  if(delay>0)a.handler.postDelayed(this,delay);
 }
 void close(){
  if(closed)return;
  closed=true;state.close();
  a.handler.removeCallbacks(this);
  if(pending!=null)pending.cancel(true);
  image.setImageDrawable(null);
  if(a.snapshotPreview==this)a.snapshotPreview=null;
  if(a.cameraDialog==dialog)a.cameraDialog=null;
  if(dialog.isShowing())dialog.dismiss();
 }
}
