package org.tuyaserver.mobile;

import com.southernstorm.noise.protocol.CipherStatePair;
import com.southernstorm.noise.protocol.HandshakeState;
import java.io.*;
import java.net.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.regex.*;

/** JVM cross-language regression for the opt-in Noise -> TuyaServer API gateway. */
public final class NoiseGatewayClientTest {
 private static byte[] serverPrivate=new byte[32],clientPrivate=new byte[32];
 static {Arrays.fill(serverPrivate,(byte)0x42);Arrays.fill(clientPrivate,(byte)0x57);}
 static byte[] pub(byte[] secret)throws Exception{
  HandshakeState h=NoisePairing.accept(secret);
  byte[] key=new byte[32];h.getLocalKeyPair().getPublicKey(key,0);h.destroy();return key;
 }
 static String hex(byte[] bytes){
  StringBuilder b=new StringBuilder();
  for(byte v:bytes)b.append(String.format(Locale.ROOT,"%02x",v&255));
  return b.toString();
 }
 static void send(DataOutputStream o,byte[] bytes,int len)throws Exception{
  if(len<1||len>32768)throw new IOException("frame invalid");
  o.writeShort(len);o.write(bytes,0,len);o.flush();
 }
 static int read(DataInputStream i,byte[] bytes)throws Exception{
  int len=i.readUnsignedShort();if(len<1||len>32768)throw new IOException("frame invalid");
  i.readFully(bytes,0,len);return len;
 }
 static void encryptedSend(DataOutputStream o,CipherStatePair c,String value)throws Exception{
  byte[] plain=value.getBytes(StandardCharsets.UTF_8),encrypted=new byte[plain.length+16];
  int n=c.getSender().encryptWithAd(null,plain,0,encrypted,0,plain.length);
  send(o,encrypted,n);
 }
 static byte[] encryptedRead(DataInputStream i,CipherStatePair c)throws Exception{
  byte[] encrypted=new byte[32768],plain=new byte[32768];
  int size=read(i,encrypted),len=c.getReceiver().decryptWithAd(null,encrypted,0,plain,0,size);
  return Arrays.copyOf(plain,len);
 }
 static int numeric(String json,String field){
  Matcher m=Pattern.compile("\""+field+"\"\\s*:\\s*(\\d+)").matcher(json);
  if(!m.find())throw new AssertionError("Missing field "+field+" in "+json);
  return Integer.parseInt(m.group(1));
 }
 static void check(String apiPath,boolean expectSuccess,byte[] secret)throws Exception{check(apiPath,expectSuccess,secret,false,false);}
 static void check(String apiPath,boolean expectSuccess,byte[] secret,boolean streaming,boolean denied)throws Exception{
  try(Socket sock=new Socket()){
   sock.connect(new InetSocketAddress("127.0.0.1",8181),5000);
   sock.setSoTimeout(8000);
   DataInputStream in=new DataInputStream(sock.getInputStream());
   DataOutputStream out=new DataOutputStream(sock.getOutputStream());
   HandshakeState hs=NoisePairing.initiate(secret,pub(serverPrivate));
   CipherStatePair transport=null;
   try {
    byte[] frame=new byte[32768],plain=new byte[32768],empty=new byte[0];
    int n=hs.writeMessage(frame,0,empty,0,0);send(out,frame,n);
    n=read(in,frame);if(hs.readMessage(frame,0,n,plain,0)!=0)throw new AssertionError();
    n=hs.writeMessage(frame,0,empty,0,0);send(out,frame,n);
    transport=hs.split();
    boolean video=apiPath.contains("/live-clip?");
    long began=System.nanoTime();
    encryptedSend(out,transport,"{\"method\":\"GET\",\"path\":\""+apiPath+"\""+((video||streaming)?",\"token\":\""+(denied?"BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")+"\"":"")+(streaming?",\"stream\":true":"")+"}");
    if(!expectSuccess){
     try{encryptedRead(in,transport);throw new AssertionError("Rejected request was answered");}
     catch(EOFException | java.net.SocketException expected){
      // A rejected Noise handshake may close with EOF or TCP reset, depending on OS.
     }
     return;
    }
    String meta=new String(encryptedRead(in,transport),StandardCharsets.UTF_8);
    if(streaming){
     if(denied){if(numeric(meta,"status")!=403||numeric(meta,"length")!=0)throw new AssertionError("Denied stream metadata");return;}
     if(numeric(meta,"status")!=200||!meta.contains("video/mp4")||!meta.contains("\"length\":-1")||!meta.contains("\"stream\":true"))throw new AssertionError("Stream metadata "+meta);
     byte[] first=encryptedRead(in,transport);
     if(first.length==0||(System.nanoTime()-began)>2500000000L)throw new AssertionError("First media bytes were not forwarded before upstream completed");
     ByteArrayOutputStream data=new ByteArrayOutputStream();data.write(first);
     while(true){byte[] chunk=encryptedRead(in,transport);if(chunk.length==0)break;if(chunk.length>16384||data.size()+chunk.length>140000)throw new AssertionError("Stream limit");data.write(chunk);}
     byte[] bytes=data.toByteArray(),prefix="first-media-fragment".getBytes(StandardCharsets.UTF_8);
     if(bytes.length!=prefix.length+131072||!Arrays.equals(prefix,Arrays.copyOf(bytes,prefix.length)))throw new AssertionError("Stream data size");
     for(int j=0;j<131072;j++)if((bytes[prefix.length+j]&255)!=(j&255))throw new AssertionError("Stream data changed");
     return;
    }
    if(numeric(meta,"status")!=200)throw new AssertionError("Gateway status "+meta);
    int length=numeric(meta,"length");
    if(length<1||length>(video?4*1024*1024:4096))throw new AssertionError("Response size invalid");
    ByteArrayOutputStream data=new ByteArrayOutputStream();
    while(data.size()<length){byte[] chunk=encryptedRead(in,transport);if(chunk.length==0||chunk.length>16384||data.size()+chunk.length>length)throw new AssertionError("Invalid encrypted chunk");data.write(chunk);}
    if(data.size()!=length)throw new AssertionError("Response fragmented incorrectly");
    if(video){
     byte[] bytes=data.toByteArray();
     if(!meta.contains("video/mp4")||bytes.length!=131105||bytes[4]!='f'||bytes[5]!='t'||bytes[6]!='y'||bytes[7]!='p')throw new AssertionError("Video metadata invalid");
     for(int j=0;j<131072;j++)if((bytes[33+j]&255)!=(j&255))throw new AssertionError("Video bytes changed");
     return;
    }
    if(apiPath.equals("/api/v1/health")){
     if(!meta.contains("\"persistent\":true"))throw new AssertionError("Missing persistent capability");
     for(int requestIndex=1;requestIndex<64;requestIndex++){
      encryptedSend(out,transport,"{\"method\":\"GET\",\"path\":\"/api/v1/health\"}");
      String next=new String(encryptedRead(in,transport),StandardCharsets.UTF_8);
      if(numeric(next,"status")!=200)throw new AssertionError("Persistent API status");
      int remaining=numeric(next,"length");
      if(remaining<1||remaining>4096)throw new AssertionError("Persistent body limit");
      ByteArrayOutputStream response=new ByteArrayOutputStream();
      while(remaining>0){
       byte[] chunk=encryptedRead(in,transport);
       if(chunk.length==0||chunk.length>remaining)throw new AssertionError("Persistent frame");
       response.write(chunk);remaining-=chunk.length;
      }
      if(!response.toString("UTF-8").contains("\"status\":\"ok\""))throw new AssertionError("Persistent body");
      if(!next.contains("\"persistent\":"+(requestIndex<63?"true":"false")))throw new AssertionError("Session limit");
     }
     if(in.read()!=-1)throw new AssertionError("Session not closed at limit");
    }
    String body=data.toString("UTF-8");
    if(!body.contains("\"status\":\"ok\"")||!body.contains("\"api_version\":1"))
     throw new AssertionError("Unexpected API response "+body);
   }finally{if(transport!=null)transport.destroy();hs.destroy();}
  }
 }
 public static void main(String[] args)throws Exception{
  if(args.length==1&&args[0].equals("keys")){
   System.out.println(hex(serverPrivate));System.out.println(hex(pub(clientPrivate)));System.out.println(hex(pub(serverPrivate)));return;
  }
  check("/api/v1/health",true,clientPrivate);
  check("/api/v1/video/fixture/live-clip?stream=main&hevc=false",true,clientPrivate);
  check("/api/v1/video/fixture/live?stream=main&hevc=false",true,clientPrivate,true,false);
  check("/api/v1/video/fixture/live?stream=main&hevc=false",true,clientPrivate,true,true);
  check("/api/v1/health",false,clientPrivate,true,false);
  check("/not-a-real-api",false,clientPrivate);
  byte[] unknown=new byte[32];Arrays.fill(unknown,(byte)0x31);
  check("/api/v1/health",false,unknown);
  System.out.println("Noise gateway API, path filtering and client authorization PASS");
 }
}
