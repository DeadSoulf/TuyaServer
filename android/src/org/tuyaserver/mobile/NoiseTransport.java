package org.tuyaserver.mobile;

import com.southernstorm.noise.protocol.CipherStatePair;
import com.southernstorm.noise.protocol.HandshakeState;
import java.net.InetSocketAddress;
import java.net.Socket;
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
  out.writeShort(length);out.write(payload,0,length);out.flush();
 }
 static int recv(DataInputStream in,byte[] buffer)throws Exception {
  int size=in.readUnsignedShort();
  if(size<1||size>MAX_FRAME||size>buffer.length)throw new IOException("Некорректный размер пакета");
  in.readFully(buffer,0,size);return size;
 }
 static void encryptedSend(DataOutputStream out,CipherStatePair c,byte[] input)throws Exception {
  if(input.length>MAX_MESSAGE)throw new IOException("Запрос слишком большой");
  byte[] cipher=new byte[input.length+16];
  try{
   int n=c.getSender().encryptWithAd(null,input,0,cipher,0,input.length);
   send(out,cipher,n);
  }finally{Arrays.fill(cipher,(byte)0);}
 }
 static byte[] encryptedRead(DataInputStream in,CipherStatePair c,int max)throws Exception{
  byte[] frame=new byte[MAX_FRAME];
  byte[] plain=new byte[MAX_FRAME];
  try{
   int n=recv(in,frame);
   int m=c.getReceiver().decryptWithAd(null,frame,0,plain,0,n);
   if(m<0||m>max)throw new IOException("Превышен размер ответа");
   return Arrays.copyOf(plain,m);
  }finally{Arrays.fill(frame,(byte)0);Arrays.fill(plain,(byte)0);}
 }
 static Reply request(String base,NoiseStore store,String path,String token,JSONObject post,int max)throws Exception{
  if(!base.startsWith("noise://"))throw new SecurityException("Noise transport is not paired");
  NoiseStore.Profile profile=store.getFor(base);
  URI uri=new URI(base);
  if(uri.getHost()==null||uri.getPort()<=0||uri.getPort()>65535)throw new IOException("Некорректный адрес сервера");
  JSONObject call=new JSONObject()
    .put("method",post==null?"GET":"POST")
    .put("path",path)
    .put("token",token==null?JSONObject.NULL:token)
    .put("body",post==null?JSONObject.NULL:post);
  byte[] request=call.toString().getBytes(StandardCharsets.UTF_8);
  if(request.length>8192)throw new IOException("Запрос превышает лимит");
  try(Socket socket=new Socket()){
   socket.connect(new InetSocketAddress(uri.getHost(),uri.getPort()),8000);
   socket.setSoTimeout(path.contains("/devices/switch")||path.contains("/yandex/")?50000:45000);
   socket.setTcpNoDelay(true);
   DataInputStream in=new DataInputStream(socket.getInputStream());
   DataOutputStream out=new DataOutputStream(socket.getOutputStream());
   HandshakeState handshake=NoisePairing.initiate(profile.secret,profile.serverPublic);
   CipherStatePair cipher=null;
   try{
    byte[] frame=new byte[MAX_FRAME],plain=new byte[MAX_FRAME],empty=new byte[0];
    int size=handshake.writeMessage(frame,0,empty,0,0);
    send(out,frame,size);
    size=recv(in,frame);
    int plen=handshake.readMessage(frame,0,size,plain,0);
    if(plen!=0)throw new SecurityException("Сервер не подтвердил личность");
    size=handshake.writeMessage(frame,0,empty,0,0);
    send(out,frame,size);
    cipher=handshake.split();
    encryptedSend(out,cipher,request);
    byte[] meta=encryptedRead(in,cipher,2048);
    JSONObject header=new JSONObject(new String(meta,StandardCharsets.UTF_8));
    int status=header.getInt("status"),total=header.getInt("length");
    String type=header.getString("content_type");
    if(status<100||status>599||type.length()>120||total<0||total>max||total>MAX_BODY)
     throw new IOException("Некорректный ответ сервера");
    byte[] body=new byte[total];
    int offset=0;
    while(offset<total){
     byte[] chunk=encryptedRead(in,cipher,Math.min(MAX_MESSAGE,total-offset));
     if(chunk.length==0)throw new IOException("Пустой пакет данных");
     System.arraycopy(chunk,0,body,offset,chunk.length);
     offset+=chunk.length;
    }
    return new Reply(status,type,body);
   }finally{
    if(cipher!=null)cipher.destroy();
    handshake.destroy();
   }
  }finally{
   Arrays.fill(profile.secret,(byte)0);
   Arrays.fill(request,(byte)0);
  }
 }
}
