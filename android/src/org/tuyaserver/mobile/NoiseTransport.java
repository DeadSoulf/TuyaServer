package org.tuyaserver.mobile;

import com.southernstorm.noise.protocol.CipherStatePair;
import com.southernstorm.noise.protocol.HandshakeState;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.util.concurrent.TimeUnit;
import java.net.URI;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import org.json.JSONObject;

/** Authenticated Noise XK request/response channel. Never falls back to unencrypted HTTP. */
final class NoiseTransport {
 static final int MAX_FRAME=32768, MAX_MESSAGE=16384, MAX_BODY=5*1024*1024;
 static final class Reply {
  final int status;
  final String type;
  final byte[] body;
  Reply(int s,String t,byte[] b){status=s;type=t;body=b;}
 }
 static void send(DataOutputStream out,byte[] payload,int length)throws Exception {
  if(length<1||length>MAX_FRAME)throw new IOException("Некорректный размер сообщения");
  byte[] packet=new byte[length+2];packet[0]=(byte)(length>>>8);packet[1]=(byte)length;
  System.arraycopy(payload,0,packet,2,length);try{out.write(packet);out.flush();}finally{Arrays.fill(packet,(byte)0);}
 }
 static int recv(Socket socket,DataInputStream in,byte[] buffer,long deadline)throws Exception {
  byte[] head=new byte[2];NoiseFrameReader.readFully(socket,in,head,0,2,deadline);
  int size=((head[0]&255)<<8)|(head[1]&255);
  if(size<1||size>MAX_FRAME||size>buffer.length)throw new IOException("Некорректный размер пакета");
  NoiseFrameReader.readFully(socket,in,buffer,0,size,deadline);return size;
 }
 static void encryptedSend(DataOutputStream out,CipherStatePair c,byte[] input)throws Exception {
  if(input.length>MAX_MESSAGE)throw new IOException("Запрос слишком большой");
  byte[] cipher=new byte[input.length+16];
  try{
   int n=c.getSender().encryptWithAd(null,input,0,cipher,0,input.length);
   send(out,cipher,n);
  }finally{Arrays.fill(cipher,(byte)0);}
 }
 static byte[] encryptedRead(Socket socket,DataInputStream in,CipherStatePair c,int max,long deadline)throws Exception{
  byte[] frame=new byte[MAX_FRAME];
  byte[] plain=new byte[MAX_FRAME];
  try{
   int n=recv(socket,in,frame,deadline);
   int m=c.getReceiver().decryptWithAd(null,frame,0,plain,0,n);
   if(m<0||m>max)throw new IOException("Превышен размер ответа");
   return Arrays.copyOf(plain,m);
  }finally{Arrays.fill(frame,(byte)0);Arrays.fill(plain,(byte)0);}
 }
 static Socket connect(URI uri,NoiseStore store,String base,int timeout)throws IOException{
  String mode=store.connectionMode();
  String ip="ip".equals(mode)?store.manualIp():"auto".equals(mode)?store.cachedIp(base):"";
  if(NoiseStore.validIp(ip)){
   Socket cached=new Socket();
   try{cached.connect(new InetSocketAddress(ip,uri.getPort()),"auto".equals(mode)?Math.min(timeout,1500):timeout);return cached;}
   catch(IOException e){try{cached.close();}catch(IOException ignored){}if("ip".equals(mode))throw e;}
  }else if("ip".equals(mode))throw new IOException("Введите IPv4 в настройках подключения");
  Socket socket=new Socket();
  try{socket.connect(new InetSocketAddress(uri.getHost(),uri.getPort()),timeout);return socket;}
  catch(IOException e){try{socket.close();}catch(IOException ignored){}throw e;}
 }
 private static final java.util.concurrent.ScheduledExecutorService idleTimer=java.util.concurrent.Executors.newSingleThreadScheduledExecutor(r->{Thread t=new Thread(r,"NoiseIdle");t.setDaemon(true);return t;});
 private static final Session apiSession=new Session(false),keepSession=new Session(true);
 static Reply request(String base,NoiseStore store,String path,String token,JSONObject post,int max)throws Exception{
  return apiSession.request(base,store,path,token,post,max);
 }
 static Reply ptz(String base,NoiseStore store,String path,String token,JSONObject post,int max)throws Exception{
  if(!"/api/v1/cameras/ptz".equals(path)||post==null)throw new IOException("Invalid PTZ request");
  // Start may wait for the entire gesture. Stop must never queue behind Keep.
  if("keep".equals(post.optString("phase")))return keepSession.request(base,store,path,token,post,8192);
  return requestMedia(base,store,path,token,post,max);
 }
 private static final class Session {
 private final boolean heartbeat;
 Session(boolean heartbeat){this.heartbeat=heartbeat;}
 private Socket sessionSocket;
 private DataInputStream sessionIn;
 private DataOutputStream sessionOut;
 private CipherStatePair sessionCipher;
 private String sessionBase,sessionRoute;
 private long sessionLast;

 private java.util.concurrent.ScheduledFuture<?> idleClose;
 private void closeSession(){
  if(idleClose!=null){idleClose.cancel(false);idleClose=null;}
  if(sessionCipher!=null)sessionCipher.destroy();
  if(sessionSocket!=null)try{sessionSocket.close();}catch(IOException ignored){}
  sessionSocket=null;sessionCipher=null;sessionIn=null;sessionOut=null;sessionBase=null;sessionRoute=null;
 }
 synchronized Reply request(String base,NoiseStore store,String path,String token,JSONObject post,int max)throws Exception{
  // Retry only the explicitly read-only health probe, never commands or login.
  try{return requestOnce(base,store,path,token,post,max);}
  catch(java.net.SocketException | java.io.EOFException e){
   if(post!=null||!"/api/v1/health".equals(path))throw e;
   return requestOnce(base,store,path,token,post,max);
  }
 }
 private Reply requestOnce(String base,NoiseStore store,String path,String token,JSONObject post,int max)throws Exception{
  if(!base.startsWith("noise://"))throw new SecurityException("Noise transport is not paired");
  NoiseStore.Profile profile=store.getFor(base);
  byte[] request=null;
  try{
  URI uri=new URI(base);
  if(uri.getHost()==null||uri.getPort()<=0||uri.getPort()>65535)throw new IOException("Некорректный адрес сервера");
  JSONObject call=new JSONObject()
    .put("method",post==null?"GET":"POST")
    .put("path",path)
    .put("token",token==null?JSONObject.NULL:token)
    .put("body",post==null?JSONObject.NULL:post);
  request=call.toString().getBytes(StandardCharsets.UTF_8);
  if(request.length>8192)throw new IOException("Запрос превышает лимит");
  String route=store.connectionMode()+":"+store.manualIp()+":"+Arrays.toString(profile.serverPublic)+":"+Arrays.toString(profile.clientPublic);
  if(sessionSocket!=null&&(!base.equals(sessionBase)||!route.equals(sessionRoute)||System.nanoTime()-sessionLast>TimeUnit.SECONDS.toNanos(8)))closeSession();
  try{
   if(sessionSocket==null){
    Socket socket=connect(uri,store,base,heartbeat?1200:8000);
    sessionSocket=socket;
    socket.setKeepAlive(true);
   long handshakeDeadline=System.nanoTime()+TimeUnit.MILLISECONDS.toNanos(heartbeat?1200:45000);
   socket.setTcpNoDelay(true);
   DataInputStream in=new DataInputStream(socket.getInputStream());
   DataOutputStream out=new DataOutputStream(socket.getOutputStream());
   HandshakeState handshake=NoisePairing.initiate(profile.secret,profile.serverPublic);
   CipherStatePair cipher=null;
   try{
    byte[] frame=new byte[MAX_FRAME],plain=new byte[MAX_FRAME],empty=new byte[0];
    int size=handshake.writeMessage(frame,0,empty,0,0);
    send(out,frame,size);
    size=recv(socket,in,frame,handshakeDeadline);
    int plen=handshake.readMessage(frame,0,size,plain,0);
    if(plen!=0)throw new SecurityException("Сервер не подтвердил личность");
    size=handshake.writeMessage(frame,0,empty,0,0);
    send(out,frame,size);
    cipher=handshake.split();
    sessionCipher=cipher;sessionIn=in;sessionOut=out;sessionBase=base;sessionRoute=route;
   }finally{handshake.destroy();}
   }
   Socket socket=sessionSocket;DataInputStream in=sessionIn;DataOutputStream out=sessionOut;CipherStatePair cipher=sessionCipher;
    encryptedSend(out,cipher,request);
    long responseDeadline=System.nanoTime()+TimeUnit.SECONDS.toNanos(90);
    if(heartbeat)responseDeadline=System.nanoTime()+TimeUnit.MILLISECONDS.toNanos(850);
    byte[] meta=encryptedRead(socket,in,cipher,2048,responseDeadline);
    JSONObject header=new JSONObject(new String(meta,StandardCharsets.UTF_8));
    int status=header.getInt("status"),total=header.getInt("length");
    String type=header.getString("content_type");
    if(status<100||status>599||type.length()>120||total<0||total>max||total>MAX_BODY)
     throw new IOException("Некорректный ответ сервера");
    byte[] body=new byte[total];
    int offset=0;
    while(offset<total){
     byte[] chunk=encryptedRead(socket,in,cipher,Math.min(MAX_MESSAGE,total-offset),responseDeadline);
     if(chunk.length==0)throw new IOException("Пустой пакет данных");
     System.arraycopy(chunk,0,body,offset,chunk.length);
     offset+=chunk.length;
    }
    store.verifiedIp(base,socket.getInetAddress().getHostAddress());
    sessionLast=System.nanoTime();
    if(!header.optBoolean("persistent",false))closeSession();
    else {
     final Socket expected=sessionSocket;
     if(idleClose!=null)idleClose.cancel(false);
     idleClose=idleTimer.schedule(()->{
      synchronized(this){
       if(sessionSocket==expected&&System.nanoTime()-sessionLast>=TimeUnit.SECONDS.toNanos(8))closeSession();
      }
     },8,TimeUnit.SECONDS);
    }
    return new Reply(status,type,body);
  }catch(Exception e){closeSession();throw e;}
  }finally{
   profile.clearSecret();
   if(request!=null)Arrays.fill(request,(byte)0);
  }
 }
 }
 static int recvMedia(Socket socket,DataInputStream in,byte[] buffer,long deadline)throws Exception {
  byte[] head=new byte[2];NoiseFrameReader.readMediaFully(socket,in,head,0,2,deadline);
  int size=((head[0]&255)<<8)|(head[1]&255);
  if(size<1||size>MAX_FRAME||size>buffer.length)throw new IOException("Некорректный размер пакета");
  NoiseFrameReader.readMediaFully(socket,in,buffer,0,size,deadline);return size;
 }
 static byte[] encryptedMediaRead(Socket socket,DataInputStream in,CipherStatePair c,int max,long deadline)throws Exception{
  byte[] frame=new byte[MAX_FRAME];
  byte[] plain=new byte[MAX_FRAME];
  try{
   int n=recvMedia(socket,in,frame,deadline);
   int m=c.getReceiver().decryptWithAd(null,frame,0,plain,0,n);
   if(m<0||m>max)throw new IOException("Превышен размер ответа");
   return Arrays.copyOf(plain,m);
  }finally{Arrays.fill(frame,(byte)0);Arrays.fill(plain,(byte)0);}
 }
 static Reply requestMedia(String base,NoiseStore store,String path,String token,JSONObject post,int max)throws Exception{
  if(!base.startsWith("noise://"))throw new SecurityException("Noise transport is not paired");
  NoiseStore.Profile profile=store.getFor(base);
  byte[] request=null;
  try{
  URI uri=new URI(base);
  if(uri.getHost()==null||uri.getPort()<=0||uri.getPort()>65535)throw new IOException("Некорректный адрес сервера");
  JSONObject call=new JSONObject()
    .put("method",post==null?"GET":"POST")
    .put("path",path)
    .put("token",token==null?JSONObject.NULL:token)
    .put("body",post==null?JSONObject.NULL:post);
  request=call.toString().getBytes(StandardCharsets.UTF_8);
  if(request.length>8192)throw new IOException("Запрос превышает лимит");
  try(Socket socket=connect(uri,store,base,8000)){
   boolean preview=path.contains("/live-clip?")||path.endsWith("/frame");
   long handshakeDeadline=System.nanoTime()+TimeUnit.SECONDS.toNanos(preview?8:45);
   socket.setTcpNoDelay(true);
   DataInputStream in=new DataInputStream(socket.getInputStream());
   DataOutputStream out=new DataOutputStream(socket.getOutputStream());
   HandshakeState handshake=NoisePairing.initiate(profile.secret,profile.serverPublic);
   CipherStatePair cipher=null;
   try{
    byte[] frame=new byte[MAX_FRAME],plain=new byte[MAX_FRAME],empty=new byte[0];
    int size=handshake.writeMessage(frame,0,empty,0,0);
    send(out,frame,size);
    size=recvMedia(socket,in,frame,handshakeDeadline);
    int plen=handshake.readMessage(frame,0,size,plain,0);
    if(plen!=0)throw new SecurityException("Сервер не подтвердил личность");
    size=handshake.writeMessage(frame,0,empty,0,0);
    send(out,frame,size);
    cipher=handshake.split();
    encryptedSend(out,cipher,request);
    long responseDeadline=System.nanoTime()+TimeUnit.SECONDS.toNanos(preview?15:90);
    byte[] meta=encryptedMediaRead(socket,in,cipher,2048,responseDeadline);
    JSONObject header=new JSONObject(new String(meta,StandardCharsets.UTF_8));
    int status=header.getInt("status"),total=header.getInt("length");
    String type=header.getString("content_type");
    if(status<100||status>599||type.length()>120||total<0||total>max||total>MAX_BODY)
     throw new IOException("Некорректный ответ сервера");
    byte[] body=new byte[total];
    int offset=0;
    while(offset<total){
     byte[] chunk=encryptedMediaRead(socket,in,cipher,Math.min(MAX_MESSAGE,total-offset),responseDeadline);
     if(chunk.length==0)throw new IOException("Пустой пакет данных");
     System.arraycopy(chunk,0,body,offset,chunk.length);
     offset+=chunk.length;
    }
    store.verifiedIp(base,socket.getInetAddress().getHostAddress());
    return new Reply(status,type,body);
   }finally{
    if(cipher!=null)cipher.destroy();
    handshake.destroy();
   }
  }
  }finally{
   profile.clearSecret();
   if(request!=null)Arrays.fill(request,(byte)0);
  }
 }
 /** New, opt-in authenticated streaming response; old peers reject the extension.
  * Closing the socket interrupts pending reads; no plaintext or disk cache. */
 static final class LegacyGateway extends IOException {
  LegacyGateway(Exception cause){super("Streaming extension unavailable",cause);}
 }
 static final class LiveInput extends java.io.InputStream {
  private final Socket socket;private final DataInputStream input;private final CipherStatePair cipher;
  private byte[] chunk;private int offset;private boolean eof,closed;
  LiveInput(Socket s,DataInputStream in,CipherStatePair c){socket=s;input=in;cipher=c;}
  @Override public int read(byte[] b,int off,int len)throws IOException{
   if(off<0||len<0||off>b.length-len)throw new IndexOutOfBoundsException();
   if(len==0)return 0;if(closed)throw new IOException("Closed");if(eof)return -1;
   try{
    if(chunk==null||offset==chunk.length){VideoWindow.wipe(chunk);chunk=encryptedMediaRead(socket,input,cipher,MAX_MESSAGE,System.nanoTime()+TimeUnit.SECONDS.toNanos(16));offset=0;if(chunk.length==0){eof=true;return -1;}}
    int n=Math.min(len,chunk.length-offset);System.arraycopy(chunk,offset,b,off,n);offset+=n;return n;
   }catch(IOException e){throw e;}catch(Exception e){throw new IOException("Encrypted media read failed",e);}
  }
  @Override public int read()throws IOException{byte[] one=new byte[1];return read(one,0,1)<0?-1:one[0]&255;}
  @Override public void close()throws IOException{if(closed)return;closed=true;try{socket.close();}finally{VideoWindow.wipe(chunk);chunk=null;cipher.destroy();}}
 }
 static LiveInput openLive(String base,NoiseStore store,String path,String token,Socket socket)throws Exception{
  if(!base.startsWith("noise://")||token==null||!path.matches("/api/v1/video/cam_[0-9a-f]{32}/live\\?stream=(main|sub)&hevc=(true|false)"))throw new SecurityException("Invalid live endpoint");
  NoiseStore.Profile profile=store.getFor(base);HandshakeState handshake=null;CipherStatePair cipher=null;byte[] request=null;boolean transferred=false;
  try{
   URI uri=new URI(base);if(uri.getHost()==null||uri.getPort()<=0||uri.getPort()>65535)throw new IOException("Invalid gateway");
   String mode=store.connectionMode();
   String ip="ip".equals(mode)?store.manualIp():"auto".equals(mode)?store.cachedIp(base):"";
   if("ip".equals(mode)&&!NoiseStore.validIp(ip))throw new IOException("Введите IPv4 в настройках подключения");
   socket.connect(new InetSocketAddress(NoiseStore.validIp(ip)?ip:uri.getHost(),uri.getPort()),5000);socket.setTcpNoDelay(true);
   DataInputStream in=new DataInputStream(socket.getInputStream());DataOutputStream out=new DataOutputStream(socket.getOutputStream());
   handshake=NoisePairing.initiate(profile.secret,profile.serverPublic);long deadline=System.nanoTime()+TimeUnit.SECONDS.toNanos(8);
   byte[] frame=new byte[MAX_FRAME],plain=new byte[MAX_FRAME],empty=new byte[0];
   int n=handshake.writeMessage(frame,0,empty,0,0);send(out,frame,n);
   n=recvMedia(socket,in,frame,deadline);if(handshake.readMessage(frame,0,n,plain,0)!=0)throw new SecurityException("Unexpected Noise payload");
   n=handshake.writeMessage(frame,0,empty,0,0);send(out,frame,n);cipher=handshake.split();
   request=new JSONObject().put("method","GET").put("path",path).put("token",token).put("stream",true).toString().getBytes(StandardCharsets.UTF_8);
   encryptedSend(out,cipher,request);
   byte[] meta;try{meta=encryptedMediaRead(socket,in,cipher,2048,System.nanoTime()+TimeUnit.SECONDS.toNanos(12));}
   catch(java.io.EOFException|java.net.SocketException e){if(socket.isClosed())throw e;throw new LegacyGateway(e);}
   JSONObject header=new JSONObject(new String(meta,StandardCharsets.UTF_8));int status=header.getInt("status");
   if(status!=200)throw new Api.Failure(status);
   if(!header.optBoolean("stream")||header.getInt("length")!=-1||!"video/mp4".equals(header.getString("content_type")))throw new IOException("Invalid stream envelope");
   store.verifiedIp(base,socket.getInetAddress().getHostAddress());
   LiveInput result=new LiveInput(socket,in,cipher);transferred=true;return result;
  }finally{profile.clearSecret();VideoWindow.wipe(request);if(handshake!=null)handshake.destroy();if(!transferred){if(cipher!=null)cipher.destroy();socket.close();}}
 }

}
