package org.tuyaserver.mobile;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.SurfaceTexture;
import android.media.MediaCodecInfo;
import android.media.MediaCodecList;
import android.media.MediaDataSource;
import android.media.MediaPlayer;
import androidx.media3.common.MediaItem;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.Player;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.exoplayer.DefaultLoadControl;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.exoplayer.source.ProgressiveMediaSource;
import androidx.media3.exoplayer.upstream.DefaultLoadErrorHandlingPolicy;
import androidx.media3.extractor.Extractor;
import androidx.media3.extractor.mp4.FragmentedMp4Extractor;
import android.os.SystemClock;
import android.view.Surface;
import android.view.TextureView;
import android.view.View;
import android.widget.ImageView;
import android.widget.TextView;
import java.io.IOException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Future;
import java.util.function.BooleanSupplier;

/** One shared live controller for grid and focused playback. Frames never leave
 * the authenticated session; the still fallback is explicitly labelled. */
@UnstableApi
final class GridStream implements TextureView.SurfaceTextureListener {
 private final MainActivity a;
 private final TextureView view;
 private final TextView status;
 private final ImageView cover;
 private final Api api;
 private final String token,id;
 private final int generation;
 private final ExecutorService workers,frames;
 private final Runnable denied;
 private final BooleanSupplier scope;
 private LivePolicy policy;
 private final boolean hasSub;
 private float videoAspect=0;
 private void fitVideo(){int w=view.getWidth(),h=view.getHeight();if(w<=0||h<=0||videoAspect<=0)return;float box=(float)w/h;android.graphics.Matrix matrix=new android.graphics.Matrix();matrix.setScale(Math.min(1f,videoAspect/box),Math.min(1f,box/videoAspect),w/2f,h/2f);view.setTransform(matrix);}
 private void videoSize(int w,int h,float pixel){if(w>0&&h>0&&pixel>0){videoAspect=w*pixel/h;fitVideo();}}
 // Only the focused viewer registers a listener. Grid decoders always stay muted.
 interface AudioListener {void available(boolean value);}
 private AudioListener audioListener;
 private boolean audioPresent,audible;
 void focusAudio(AudioListener listener,boolean enabled){audioListener=listener;setAudible(enabled);}
 void setAudible(boolean enabled){
  audible=enabled;
  if(!audioPresent)return;
  float volume=enabled&&valid()?1f:0f;
  if(livePlayer!=null)livePlayer.setVolume(volume);
  if(player!=null)try{player.setVolume(volume,volume);}catch(IllegalStateException ignored){}
 }
 private void audioTrack(boolean present){
  if(audioListener==null)return;
  if(!present)setAudibleWhileClearing();
  audioPresent=present;
  if(present)setAudible(audible);
  audioListener.available(present);
 }
 private void setAudibleWhileClearing(){
  boolean preference=audible;setAudible(false);audible=preference;
 }
 private MediaPlayer player;
 private ExoPlayer livePlayer;
 private LiveDataSource liveSource;
 private boolean legacyNoise;
 private Surface surface;
 private Bytes source;
 private Future<?> pending,preview,ahead;
 private byte[] nextClip;
 private Bitmap still;
 private boolean wanted,closed,rendered,started,waiting,previewOnly;
 private int epoch,frameEpoch;
 private long retryAt,nextSnapshot,lastFrame,startedAt;
 private final Runnable deadline=()->failed();
 private final Runnable tick=this::tick;
 GridStream(MainActivity a,TextureView view,ImageView cover,TextView status,String id,boolean sub,boolean hasSub,ExecutorService workers,ExecutorService frames,BooleanSupplier scope,Runnable denied){
  this.a=a;this.view=view;this.cover=cover;this.status=status;this.id=id;this.hasSub=hasSub;this.workers=workers;this.frames=frames;this.scope=scope;this.denied=denied;
  api=a.api;token=a.token;generation=a.generation;policy=new LivePolicy(sub,hasSub,HEVC);
  view.setSurfaceTextureListener(this);
 }
 private static final boolean HEVC=hevcAvailable();
 private static boolean hevcAvailable(){
  try{for(MediaCodecInfo c:new MediaCodecList(MediaCodecList.REGULAR_CODECS).getCodecInfos())if(!c.isEncoder())for(String t:c.getSupportedTypes())if("video/hevc".equalsIgnoreCase(t))return true;}catch(RuntimeException ignored){}
  return false;
 }
 private boolean valid(){return !closed&&wanted&&a.visible&&scope.getAsBoolean()&&a.api==api&&generation==a.generation&&token.equals(a.token);}
 private String quality(){return policy.sub()?"SD":"HD";}
 private void label(String message){String value=message+(still!=null&&!rendered?" · кадр":"");if(!value.contentEquals(status.getText()))status.setText(value);}
 void seed(Bitmap bitmap){if(bitmap==null)return;clearStill();still=bitmap;cover.setImageBitmap(bitmap);cover.setVisibility(View.VISIBLE);label("Подключение…");}
 Bitmap copyFrame(){
  if(!valid())return null;
  try{if(rendered&&view.isAvailable())return view.getBitmap(480,270);if(still!=null)return still.copy(Bitmap.Config.ARGB_8888,false);}catch(RuntimeException ignored){}
  return null;
 }
 void selectQuality(boolean sub){if(closed)return;policy=new LivePolicy(sub,hasSub,HEVC);retryAt=0;rememberFrame();releasePlayer();if(valid())start();}
 void setGridMode(boolean visible,boolean decode){
  if(!visible){setWanted(false);return;}
  if(previewOnly==decode){
   previewOnly=!decode;
   if(previewOnly){rememberFrame();releasePlayer();retryAt=0;}
  }
  setWanted(true);
 }
 void setWanted(boolean value){
  if(closed)return;
  if(!value){if(wanted){wanted=false;releasePlayer();clearPreview();clearStill();a.handler.removeCallbacks(tick);label("Ожидание");}return;}
  if(!wanted){wanted=true;retryAt=0;nextSnapshot=0;}a.handler.removeCallbacks(tick);a.handler.post(tick);
 }
 private void tick(){
  if(!valid())return;
  long now=SystemClock.elapsedRealtime();
  if(!rendered&&preview==null&&now>=nextSnapshot)requestFrame();
  if(rendered&&now-lastFrame>LivePolicy.STALL_MS){failed();}
  else if(rendered&&now-startedAt>=(legacyNoise?1800:15000))policy.healthy();
  if(!previewOnly&&player==null&&livePlayer==null&&pending==null&&view.isAvailable()&&now>=retryAt)start();
  a.handler.postDelayed(tick,400);
 }
 private void clearStill(){cover.setImageDrawable(null);if(still!=null){still.recycle();still=null;}cover.setVisibility(View.VISIBLE);}
 private void clearPreview(){frameEpoch++;if(preview!=null){preview.cancel(true);preview=null;}}
 private void requestFrame(){
  final int f=++frameEpoch;nextSnapshot=SystemClock.elapsedRealtime()+LivePolicy.SNAPSHOT_MS;
  preview=frames.submit(()->{
   Bitmap bitmap=null;byte[] data=null;
   try{
    data=api.cameraFrame(id,token);
    BitmapFactory.Options opts=new BitmapFactory.Options();opts.inJustDecodeBounds=true;BitmapFactory.decodeByteArray(data,0,data.length,opts);
    if(opts.outWidth<=0||opts.outHeight<=0||opts.outWidth>8192||opts.outHeight>8192)throw new IOException("Image size");
    opts.inJustDecodeBounds=false;opts.inSampleSize=1;while(opts.outWidth/opts.inSampleSize>960||opts.outHeight/opts.inSampleSize>540)opts.inSampleSize*=2;
    bitmap=BitmapFactory.decodeByteArray(data,0,data.length,opts);
    final Bitmap result=bitmap;
    a.handler.post(()->{if(f!=frameEpoch||!valid()||rendered){if(result!=null)result.recycle();return;}preview=null;if(result!=null){seed(result);label((previewOnly?"Кадр · ":"Кадр получен ")+android.text.format.DateFormat.format("HH:mm:ss",System.currentTimeMillis()));}});
   }catch(Exception e){if(bitmap!=null)bitmap.recycle();a.handler.post(()->{if(f!=frameEpoch||!valid())return;preview=null;if(isDenied(e))deny();});}
   finally{VideoWindow.wipe(data);}
  });
 }
 private static boolean isDenied(Exception e){return e instanceof Api.Failure&&(((Api.Failure)e).status==401||((Api.Failure)e).status==403);}
 private void deny(){setWanted(false);denied.run();}
 private void rememberFrame(){Bitmap frame=copyFrame();if(frame!=null)seed(frame);}
 private void releasePlayer(){
  audioTrack(false);epoch++;a.handler.removeCallbacks(deadline);rendered=false;started=false;waiting=false;cover.setVisibility(View.VISIBLE);
  if(pending!=null){pending.cancel(true);pending=null;}
  if(ahead!=null){ahead.cancel(true);ahead=null;}VideoWindow.wipe(nextClip);nextClip=null;
  if(liveSource!=null){liveSource.cancel();liveSource=null;}
  if(livePlayer!=null){livePlayer.release();livePlayer=null;}
  if(player!=null){player.setOnPreparedListener(null);player.setOnErrorListener(null);player.setOnInfoListener(null);player.setOnCompletionListener(null);player.release();player=null;}
  if(source!=null){source.close();source=null;}
  if(surface!=null){surface.release();surface=null;}
 }
 private void failed(){
  if(!valid())return;
  rememberFrame();releasePlayer();retryAt=SystemClock.elapsedRealtime()+policy.failed();label("Переподключение "+quality()+"…");
 }
 private void start(){
  if(!valid()||!view.isAvailable())return;
  releasePlayer();final int request=epoch;
  label("Подключение "+quality()+"…");a.handler.postDelayed(deadline,LivePolicy.CONNECT_MS);
  if(api.noise!=null&&legacyNoise){
   final boolean sub=policy.sub(),hevc=policy.hevc();
   pending=workers.submit(()->{
    byte[] data=null;
    try{
     data=api.liveClip(id,sub,hevc,token);
     if(Thread.currentThread().isInterrupted()){VideoWindow.wipe(data);return;}
     final byte[] result=data;
     a.handler.post(()->{if(request!=epoch||!valid()){VideoWindow.wipe(result);return;}pending=null;playBytes(result);});
    }catch(Exception e){VideoWindow.wipe(data);a.handler.post(()->{if(request!=epoch||!valid())return;if(isDenied(e)){deny();return;}failed();});}
   });
  }else startContinuous(request);
 }
 private void startContinuous(int request){
  try{
   SurfaceTexture texture=view.getSurfaceTexture();if(texture==null)throw new IllegalStateException("No texture");
   surface=new Surface(texture);
   LiveDataSource data=new LiveDataSource(api,id,policy.sub(),policy.hevc(),token);liveSource=data;
   DefaultLoadControl buffers=new DefaultLoadControl.Builder()
       .setBufferDurationsMs(500,2500,250,500)
       .setTargetBufferBytes(2*1024*1024).setPrioritizeTimeOverSizeThresholds(true).build();
   ExoPlayer p=new ExoPlayer.Builder(a).setLoadControl(buffers).build();livePlayer=p;
   p.setVideoSurface(surface);p.setVolume(0);
   p.addListener(new Player.Listener(){
    private boolean alive(){return valid()&&epoch==request&&livePlayer==p;}
    @Override public void onTracksChanged(androidx.media3.common.Tracks tracks){
     if(alive())audioTrack(tracks.isTypeSelected(androidx.media3.common.C.TRACK_TYPE_AUDIO));
    }
    @Override public void onVideoSizeChanged(androidx.media3.common.VideoSize size){if(alive())videoSize(size.width,size.height,size.pixelWidthHeightRatio);}
    @Override public void onRenderedFirstFrame(){if(alive()){started=true;startedAt=SystemClock.elapsedRealtime();showFrame();}}
    @Override public void onPlaybackStateChanged(int state){
     if(!alive())return;
     if(state==Player.STATE_ENDED){failed();return;}
     if(state==Player.STATE_BUFFERING){label("Буферизация…");a.handler.removeCallbacks(deadline);a.handler.postDelayed(deadline,rendered?LivePolicy.STALL_MS:LivePolicy.CONNECT_MS);}
    }
    @Override public void onPlayerError(PlaybackException error){
     if(!alive())return;
     for(Throwable cause=error;cause!=null;cause=cause.getCause()){
      if(cause instanceof Api.Failure){if(isDenied((Api.Failure)cause)){deny();return;}}
      if(cause instanceof NoiseTransport.LegacyGateway&&api.noise!=null&&!rendered){
       legacyNoise=true;releasePlayer();retryAt=0;label("Совместимый режим Noise…");return;
      }
     }
     failed();
    }
   });
   ProgressiveMediaSource media=new ProgressiveMediaSource.Factory(()->data,()->new Extractor[]{new FragmentedMp4Extractor()})
      .setLoadErrorHandlingPolicy(new DefaultLoadErrorHandlingPolicy(0))
      .createMediaSource(MediaItem.fromUri(data.uri()));
   p.setMediaSource(media);p.prepare();p.play();
  }catch(Exception e){failed();}
 }

 private void playBytes(byte[] bytes){
  try{source=new Bytes(bytes);MediaPlayer p=prepare(epoch);p.setDataSource(source);p.prepareAsync();}
  catch(Exception e){VideoWindow.wipe(bytes);failed();}
 }
 private void prefetch(int request){
  if(api.noise==null||!legacyNoise||ahead!=null||nextClip!=null||!valid())return;
  final boolean sub=policy.sub(),hevc=policy.hevc();
  ahead=workers.submit(()->{
   byte[] data=null;
   try{
    data=api.liveClip(id,sub,hevc,token);
    if(Thread.currentThread().isInterrupted()){VideoWindow.wipe(data);return;}
    final byte[] result=data;
    a.handler.post(()->{if(request!=epoch||!valid()){VideoWindow.wipe(result);return;}ahead=null;nextClip=result;if(waiting)advance();});
   }catch(Exception e){VideoWindow.wipe(data);a.handler.post(()->{if(request!=epoch||!valid())return;ahead=null;if(isDenied(e)){deny();return;}if(waiting)failed();});}
  });
 }
 private void advance(){
  if(nextClip==null)return;byte[] bytes=nextClip;nextClip=null;rememberFrame();releasePlayer();
  label("Продолжение…");a.handler.postDelayed(deadline,LivePolicy.CONNECT_MS);playBytes(bytes);
 }
 private MediaPlayer prepare(int request){
  SurfaceTexture texture=view.getSurfaceTexture();if(texture==null)throw new IllegalStateException("No texture");
  surface=new Surface(texture);
  MediaPlayer p=new MediaPlayer();player=p;p.setSurface(surface);p.setVolume(0,0);
  p.setOnVideoSizeChangedListener((m,w,h)->{if(valid()&&request==epoch&&player==m)videoSize(w,h,1f);});
  p.setOnPreparedListener(m->{if(valid()&&request==epoch&&player==m){try{
   if(audioListener!=null)try{
    audioTrack(m.getSelectedTrack(MediaPlayer.TrackInfo.MEDIA_TRACK_TYPE_AUDIO)>=0);
   }catch(RuntimeException ignored){audioTrack(false);}
   m.start();started=true;startedAt=SystemClock.elapsedRealtime();prefetch(request);}catch(IllegalStateException e){failed();}}});
  p.setOnInfoListener((m,what,extra)->{
   if(!valid()||request!=epoch||player!=m)return true;
   if(what==MediaPlayer.MEDIA_INFO_VIDEO_RENDERING_START)showFrame();
   else if(what==MediaPlayer.MEDIA_INFO_BUFFERING_START){label("Буферизация…");a.handler.removeCallbacks(deadline);a.handler.postDelayed(deadline,LivePolicy.STALL_MS);}
   else if(what==MediaPlayer.MEDIA_INFO_BUFFERING_END&&rendered){a.handler.removeCallbacks(deadline);label(api.noise==null?"Онлайн "+quality():"Видео "+quality()+" · фрагменты");}
   return false;
  });
  p.setOnErrorListener((m,w,e)->{if(valid()&&request==epoch&&player==m)failed();return true;});
  p.setOnCompletionListener(m->{if(valid()&&request==epoch&&player==m){
   if(api.noise!=null){if(nextClip!=null){advance();return;}if(ahead!=null){rememberFrame();waiting=true;rendered=false;cover.setVisibility(View.VISIBLE);label("Продолжение…");a.handler.removeCallbacks(deadline);a.handler.postDelayed(deadline,LivePolicy.CONNECT_MS);return;}}
   failed();
  }});
  return p;
 }
 void close(){if(closed)return;setWanted(false);closed=true;releasePlayer();clearPreview();clearStill();view.setSurfaceTextureListener(null);}
 @Override public void onSurfaceTextureAvailable(SurfaceTexture s,int w,int h){}
 @Override public void onSurfaceTextureSizeChanged(SurfaceTexture s,int w,int h){fitVideo();}
 @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture s){releasePlayer();return true;}
 private void showFrame(){a.handler.removeCallbacks(deadline);rendered=true;lastFrame=SystemClock.elapsedRealtime();clearPreview();clearStill();cover.setVisibility(View.GONE);label(legacyNoise?"Видео "+quality()+" · фрагменты":"Онлайн "+quality());}
 @Override public void onSurfaceTextureUpdated(SurfaceTexture s){if(started&&valid()&&!waiting){lastFrame=SystemClock.elapsedRealtime();a.handler.removeCallbacks(deadline);if(!rendered)showFrame();else label(legacyNoise?"Видео "+quality()+" · фрагменты":"Онлайн "+quality());}}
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
