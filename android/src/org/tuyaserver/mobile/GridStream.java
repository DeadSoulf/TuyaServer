package org.tuyaserver.mobile;

import android.graphics.SurfaceTexture;
import android.media.MediaDataSource;
import android.media.MediaPlayer;
import android.net.Uri;
import android.view.Surface;
import android.view.TextureView;
import android.view.View;
import android.widget.TextView;
import java.io.IOException;
import java.util.HashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Future;

/** One visible tile. All player ownership and callbacks are on the main thread.
 * Noise v1 is a bounded clip transport, not a continuous live connection. */
final class GridStream implements TextureView.SurfaceTextureListener {
 private final MainActivity a;
 private final TextureView view;
 private final TextView status;
 private final View cover;
 private boolean rendered,started;
 private final Api api;
 private final String token,id;
 private final int generation;
 private final boolean sub;
 private final ExecutorService workers;
 private final Runnable denied;
 private MediaPlayer player;
 private Surface surface;
 private Bytes source;
 private Future<?> pending;
 private boolean wanted,closed;
 private int epoch,failures;
 private long retryAt;
 private final Runnable deadline=()->failed();
 GridStream(MainActivity a,TextureView view,View cover,TextView status,String id,boolean sub,ExecutorService workers,Runnable denied){
  this.a=a;this.view=view;this.cover=cover;this.status=status;this.id=id;this.sub=sub;this.workers=workers;this.denied=denied;
  api=a.api;token=a.token;generation=a.generation;view.setSurfaceTextureListener(this);
 }
 private boolean valid(){return !closed&&wanted&&a.visible&&a.admin()&&a.cameraDialog==null&&a.api==api&&generation==a.generation&&token.equals(a.token);}
 void setWanted(boolean value){
  if(closed)return;
  if(!value){if(wanted){wanted=false;release();status.setText("Ожидание");}return;}
  wanted=true;
  if(valid()&&player==null&&pending==null&&view.isAvailable()&&android.os.SystemClock.elapsedRealtime()>=retryAt)start();
 }
 private void release(){
  epoch++;a.handler.removeCallbacks(deadline);rendered=false;started=false;cover.setVisibility(View.VISIBLE);
  if(pending!=null){pending.cancel(true);pending=null;}
  if(player!=null){player.setOnPreparedListener(null);player.setOnErrorListener(null);player.setOnInfoListener(null);player.setOnCompletionListener(null);player.release();player=null;}
  if(source!=null){source.close();source=null;}
  if(surface!=null){surface.release();surface=null;}
 }
 private void failed(){
  release();
  failures=Math.min(6,failures+1);
  retryAt=android.os.SystemClock.elapsedRealtime()+Math.min(30000,1000L<<failures);
  status.setText("Переподключение…");
 }
 private void start(){
  if(!valid()||!view.isAvailable())return;
  release();final int request=epoch;
  status.setText("Подключение…");a.handler.postDelayed(deadline,30000);
  if(api.noise!=null){
   pending=workers.submit(()->{
    byte[] data=null;
    try{
     data=api.liveClip(id,sub,token);
     if(Thread.currentThread().isInterrupted()){VideoWindow.wipe(data);return;}
     final byte[] result=data;
     a.handler.post(()->{
      if(request!=epoch||!valid()){VideoWindow.wipe(result);return;}
      pending=null;
      try{source=new Bytes(result);MediaPlayer p=prepare(request);p.setDataSource(source);p.prepareAsync();}
      catch(Exception e){failed();}
     });
    }catch(Exception e){VideoWindow.wipe(data);a.handler.post(()->{
     if(request!=epoch||!valid())return;
     if(e instanceof Api.Failure&&(((Api.Failure)e).status==401||((Api.Failure)e).status==403)){release();denied.run();return;}
     failed();
    });}
   });
  }else{
   try{
    MediaPlayer p=prepare(request);
    HashMap<String,String> headers=new HashMap<>();
    headers.put("Authorization","Bearer "+token);headers.put("android-allow-cross-domain-redirect","0");
    p.setDataSource(a,Uri.parse(api.base+"/api/v1/video/"+id+"/live?stream="+(sub?"sub":"main")+"&hevc=false"),headers);
    p.prepareAsync();
   }catch(Exception e){failed();}
  }
 }
 private MediaPlayer prepare(int request){
  SurfaceTexture texture=view.getSurfaceTexture();if(texture==null)throw new IllegalStateException("No texture");
  surface=new Surface(texture);
  MediaPlayer p=new MediaPlayer();player=p;p.setSurface(surface);p.setVolume(0,0);
  p.setOnPreparedListener(m->{if(valid()&&request==epoch&&player==m){try{m.start();started=true;}catch(IllegalStateException e){failed();}}});
  p.setOnInfoListener((m,what,extra)->{
   if(!valid()||request!=epoch||player!=m)return true;
   if(what==MediaPlayer.MEDIA_INFO_VIDEO_RENDERING_START){showFrame();}
   else if(what==MediaPlayer.MEDIA_INFO_BUFFERING_START){status.setText("Буферизация…");a.handler.removeCallbacks(deadline);a.handler.postDelayed(deadline,30000);}
   else if(what==MediaPlayer.MEDIA_INFO_BUFFERING_END&&rendered){a.handler.removeCallbacks(deadline);status.setText(api.noise==null?"Онлайн":"Видео · фрагменты");}
   return false;
  });
  p.setOnErrorListener((m,w,e)->{if(valid()&&request==epoch&&player==m)failed();return true;});
  p.setOnCompletionListener(m->{if(valid()&&request==epoch&&player==m){
   if(api.noise!=null){release();retryAt=0;status.setText("Следующий фрагмент…");}
   else failed();
  }});
  return p;
 }
 void close(){closed=true;wanted=false;release();view.setSurfaceTextureListener(null);}
 @Override public void onSurfaceTextureAvailable(SurfaceTexture s,int w,int h){setWanted(wanted);}
 @Override public void onSurfaceTextureSizeChanged(SurfaceTexture s,int w,int h){}
 @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture s){release();return true;}
 private void showFrame(){a.handler.removeCallbacks(deadline);failures=0;rendered=true;cover.setVisibility(View.GONE);status.setText(api.noise==null?"Онлайн":"Видео · фрагменты");}
 @Override public void onSurfaceTextureUpdated(SurfaceTexture s){if(started&&!rendered&&valid())showFrame();}
 private static final class Bytes extends MediaDataSource{
  private byte[] data;
  Bytes(byte[] b){data=b;}
  @Override public synchronized int readAt(long pos,byte[] dst,int off,int size)throws IOException{
   if(data==null||pos<0||off<0||size<0||off>dst.length-size)throw new IOException("Invalid range");
   if(size==0)return 0;if(pos>=data.length)return -1;
   int n=(int)Math.min(size,data.length-pos);System.arraycopy(data,(int)pos,dst,off,n);return n;
  }
  @Override public synchronized long getSize(){return data==null?0:data.length;}
  @Override public synchronized void close(){VideoWindow.wipe(data);data=null;}
 }
}
