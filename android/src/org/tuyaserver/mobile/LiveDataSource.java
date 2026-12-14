package org.tuyaserver.mobile;

import android.net.Uri;
import androidx.media3.common.C;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.datasource.BaseDataSource;
import androidx.media3.datasource.DataSpec;
import java.io.IOException;
import java.io.InputStream;
import java.net.Proxy;
import java.net.Socket;
import java.net.URL;
import javax.net.ssl.HttpsURLConnection;

/** Fixed authenticated endpoint for Media3 progressive fMP4. No redirects,
 * external URLs, disk cache, cookies or unencrypted fallback. */
@UnstableApi
final class LiveDataSource extends BaseDataSource {
 private final Api api;private final String path,token;private final Uri uri;
 private volatile Socket socket;
 private volatile HttpsURLConnection https;
 private volatile boolean cancelled;
 private InputStream input;private boolean opened;
 LiveDataSource(Api api,String id,boolean sub,boolean hevc,String token){
  super(true);if(!id.matches("cam_[0-9a-f]{32}")||token==null)throw new IllegalArgumentException("Invalid live request");
  this.api=api;this.token=token;path="/api/v1/video/"+id+"/live?stream="+(sub?"sub":"main")+"&hevc="+hevc;uri=Uri.parse("tuya-live://"+id);
 }
 Uri uri(){return uri;}
 @Override public long open(DataSpec spec)throws IOException{
  transferInitializing(spec);
  if(cancelled||spec.position!=0||!uri.equals(spec.uri))throw new IOException("Live source cannot seek");
  try{
   if(api.noise!=null){
    Socket s=new Socket();socket=s;if(cancelled){s.close();throw new IOException("Cancelled");}
    input=NoiseTransport.openLive(api.base,api.noise,path,token,s);
   }else{
    HttpsURLConnection c=(HttpsURLConnection)new URL(api.base+path).openConnection(Proxy.NO_PROXY);https=c;
    if(cancelled){c.disconnect();throw new IOException("Cancelled");}
    c.setInstanceFollowRedirects(false);c.setConnectTimeout(5000);c.setReadTimeout(16000);c.setUseCaches(false);
    c.setRequestProperty("Authorization","Bearer "+token);c.setRequestProperty("Accept","video/mp4");
    int status=c.getResponseCode();if(status!=200)throw new Api.Failure(status);
    if(c.getContentType()==null||!c.getContentType().split(";")[0].trim().equalsIgnoreCase("video/mp4"))throw new IOException("Unexpected video content type");
    input=c.getInputStream();
   }
   if(cancelled)throw new IOException("Cancelled");opened=true;transferStarted(spec);return C.LENGTH_UNSET;
  }catch(Exception e){try{close();}catch(IOException ignored){}if(e instanceof IOException)throw (IOException)e;throw new IOException("Live source unavailable",e);}
 }
 @Override public int read(byte[] b,int off,int len)throws IOException{
  if(len==0)return 0;if(cancelled||input==null)throw new IOException("Live source closed");
  int n=input.read(b,off,len);if(n<0)return C.RESULT_END_OF_INPUT;if(n>0)bytesTransferred(n);return n;
 }
 @Override public Uri getUri(){return opened?uri:null;}
 void cancel(){cancelled=true;Socket s=socket;if(s!=null)try{s.close();}catch(IOException ignored){}HttpsURLConnection c=https;if(c!=null)c.disconnect();}
 @Override public void close()throws IOException{
  try{if(input!=null)input.close();}finally{input=null;cancel();socket=null;https=null;if(opened){opened=false;transferEnded();}}
 }
}
