package org.tuyaserver.mobile;
import java.net.*;
import android.content.Context;
import javax.net.ssl.HttpsURLConnection;
import java.io.*;
import java.nio.charset.StandardCharsets;
import org.json.*;

final class Api {
 final String base;
 final NoiseStore noise;
 Api(String address, Context context)throws Exception{
  base=ServerAddress.normalize(address);
  noise=base.startsWith("noise://")?new NoiseStore(context):null;
  if(noise!=null){NoiseStore.Profile profile=noise.getFor(base);profile.clearSecret();}
 }
 static final class Failure extends Exception {
  final int status;
  Failure(int s){super(s==401?"Сессия истекла":s==403?"Недостаточно прав":s==409?"Состояние изменилось или сервер занят":s==429?"Слишком много запросов":"Ошибка сервера: "+s);status=s;}
 }
 JSONObject get(String path,String token)throws Exception{return request(path,token,null);}
 JSONObject post(String path,String token,JSONObject data)throws Exception{return request(path,token,data);}
 byte[] cameraFrame(String id,String token)throws Exception{
  if(id==null||!id.matches("[a-zA-Z0-9_-]{1,128}")||token==null)throw new IllegalArgumentException("Invalid camera");
  if(noise!=null){
   NoiseTransport.Reply r=NoiseTransport.requestMedia(base,noise,"/api/v1/frigate/cameras/"+id+"/frame",token,null,2*1024*1024);
   if(r.status!=200)throw new Failure(r.status);
   if(!r.type.split(";")[0].trim().equalsIgnoreCase("image/jpeg"))throw new IOException("Image type");
   byte[] data=r.body;
   if(data.length<4||(data[0]&255)!=255||(data[1]&255)!=216||(data[data.length-2]&255)!=255||(data[data.length-1]&255)!=217)throw new IOException("Image format");
   return data;
  }
  HttpsURLConnection c=(HttpsURLConnection)new URL(base+"/api/v1/frigate/cameras/"+id+"/frame").openConnection(Proxy.NO_PROXY);
  try{
   c.setInstanceFollowRedirects(false);c.setConnectTimeout(5000);c.setReadTimeout(8000);c.setUseCaches(false);
   c.setRequestProperty("Authorization","Bearer "+token);c.setRequestProperty("Accept","image/jpeg");
   int status=c.getResponseCode();if(status!=200)throw new Failure(status);
   String type=c.getContentType();if(type==null||!type.split(";")[0].trim().equalsIgnoreCase("image/jpeg"))throw new IOException("Image type");
   try(InputStream in=c.getInputStream();ByteArrayOutputStream out=new ByteArrayOutputStream()){byte[] b=new byte[8192];int n;long end=System.nanoTime()+10_000_000_000L;while((n=in.read(b))!=-1){if(out.size()+n>2*1024*1024||System.nanoTime()>end)throw new IOException("Image limit");out.write(b,0,n);}byte[] data=out.toByteArray();if(data.length<4||(data[0]&255)!=255||(data[1]&255)!=216||(data[data.length-2]&255)!=255||(data[data.length-1]&255)!=217)throw new IOException("Image format");return data;}
  }finally{c.disconnect();}
 }
 // Archive files are bounded for both authenticated transports. No external
 // media URLs, redirects, cookies, or unencrypted fallback.
 byte[] videoClip(String id,long start,long end,String token)throws Exception{
  if(!id.matches("cam_[0-9a-f]{32}")||start<946684800L||token==null||end!=0&&(end<=start||end-start>60))throw new IllegalArgumentException("Invalid clip");
  String path="/api/v1/video/"+id+(end==0?"/segment/"+start:"/export?after="+start+"&before="+end);
  final int max=4*1024*1024;
  byte[] data;
  if(noise!=null){
   NoiseTransport.Reply r=NoiseTransport.request(base,noise,path,token,null,max);
   if(r.status!=200)throw new Failure(r.status);
   if(!r.type.split(";")[0].trim().equalsIgnoreCase("video/mp4"))throw new IOException("Invalid video type");
   data=r.body;
  }else{
   HttpsURLConnection c=(HttpsURLConnection)new URL(base+path).openConnection(Proxy.NO_PROXY);
   try{
    c.setInstanceFollowRedirects(false);c.setConnectTimeout(5000);c.setReadTimeout(20000);c.setUseCaches(false);
    c.setRequestProperty("Authorization","Bearer "+token);c.setRequestProperty("Accept","video/mp4");
    int status=c.getResponseCode();if(status!=200)throw new Failure(status);
    String type=c.getContentType();if(type==null||!type.split(";")[0].trim().equalsIgnoreCase("video/mp4"))throw new IOException("Invalid video type");
    int length=c.getContentLength();if(length>max||length==0)throw new IOException("Video limit");
    try(InputStream in=c.getInputStream();ByteArrayOutputStream out=new ByteArrayOutputStream()){
     byte[] b=new byte[8192];int n;long deadline=System.nanoTime()+25_000_000_000L;
     while((n=in.read(b))!=-1){if(Thread.currentThread().isInterrupted()||out.size()+n>max||System.nanoTime()>deadline)throw new IOException("Video limit");out.write(b,0,n);}
     data=out.toByteArray();if(length>=0&&data.length!=length)throw new IOException("Incomplete video");
    }
   }finally{c.disconnect();}
  }
  if(data.length<16||data.length>max||data[4]!='f'||data[5]!='t'||data[6]!='y'||data[7]!='p')throw new IOException("Invalid MP4");
  return data;
 }
 byte[] liveClip(String id,boolean sub,String token)throws Exception{return liveClip(id,sub,false,token);}
 byte[] liveClip(String id,boolean sub,boolean hevc,String token)throws Exception{
  if(noise==null||!id.matches("cam_[0-9a-f]{32}")||token==null)throw new IllegalArgumentException("Invalid live request");
  NoiseTransport.Reply r=NoiseTransport.requestMedia(base,noise,"/api/v1/video/"+id+"/live-clip?stream="+(sub?"sub":"main")+"&hevc="+hevc,token,null,4*1024*1024);
  if(r.status!=200)throw new Failure(r.status);
  byte[] b=r.body;
  if(!r.type.split(";")[0].trim().equalsIgnoreCase("video/mp4")||b.length<16||b.length>4*1024*1024||b[4]!='f'||b[5]!='t'||b[6]!='y'||b[7]!='p')throw new IOException("Invalid live MP4");
  return b;
 }
 private JSONObject request(String path,String token,JSONObject body)throws Exception {
  if(!path.startsWith("/")||path.startsWith("//")||path.contains(".."))throw new IllegalArgumentException("Invalid endpoint");
  if(noise!=null){
   if(path.equals("/device-label"))android.util.Log.i("TuyaLabelDiag","SEND transport=noise source="+(body==null?"":body.optString("source"))+" at="+System.currentTimeMillis());
   // PTZ start waits for keep/stop; these must never queue behind its response.
   NoiseTransport.Reply r=path.equals("/cameras/ptz")
    ?NoiseTransport.requestMedia(base,noise,"/api/v1"+path,token,body,4*1024*1024)
    :NoiseTransport.request(base,noise,"/api/v1"+path,token,body,4*1024*1024);
   if(path.equals("/device-label"))android.util.Log.i("TuyaLabelDiag","RESPONSE transport=noise status="+r.status+" at="+System.currentTimeMillis());
   if(r.status!=200)throw new Failure(r.status);
   if(!r.type.split(";")[0].trim().equalsIgnoreCase("application/json"))throw new IOException("Invalid JSON type");
   return new JSONObject(new String(r.body,StandardCharsets.UTF_8));
  }
  if(path.equals("/device-label"))android.util.Log.i("TuyaLabelDiag","SEND transport=https source="+(body==null?"":body.optString("source"))+" at="+System.currentTimeMillis());
  HttpsURLConnection c=(HttpsURLConnection)new URL(base+"/api/v1"+path).openConnection(Proxy.NO_PROXY);
  try{
   
   c.setInstanceFollowRedirects(false);c.setConnectTimeout(8000);c.setReadTimeout(CameraSyncStatus.extendedMutationTimeout(path,body!=null)?60000:(path.equals("/devices/switch")||path.startsWith("/yandex/")||path.equals("/cameras/verify-streams")||path.equals("/cameras/ptz"))?45000:12000);c.setUseCaches(false);
   c.setRequestProperty("Accept","application/json");
   if(token!=null)c.setRequestProperty("Authorization","Bearer "+token);
   if(body!=null){
    byte[] b=body.toString().getBytes(StandardCharsets.UTF_8);
    c.setRequestMethod("POST");c.setDoOutput(true);c.setRequestProperty("Content-Type","application/json");
    c.setRequestProperty("X-Tuya-Request","1");c.setFixedLengthStreamingMode(b.length);
    try(OutputStream out=c.getOutputStream()){out.write(b);}
   }
   int status=c.getResponseCode();
   if(path.equals("/device-label"))android.util.Log.i("TuyaLabelDiag","RESPONSE transport=https status="+status+" at="+System.currentTimeMillis());
   if(status!=200)throw new Failure(status);
   try(InputStream in=c.getInputStream();ByteArrayOutputStream out=new ByteArrayOutputStream()){
    byte[] b=new byte[8192];int n;long deadline=System.nanoTime()+20_000_000_000L;
    while((n=in.read(b))!=-1){if(out.size()+n>4*1024*1024||System.nanoTime()>deadline)throw new IOException("Response limit");out.write(b,0,n);}
    return new JSONObject(new String(out.toByteArray(),StandardCharsets.UTF_8));
   }
  }finally{c.disconnect();}
 }
}
