package org.tuyaserver.mobile;
import com.southernstorm.noise.protocol.*;
import java.net.Socket;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
public final class NoiseInteropTest {
 static final byte[] S=new byte[32],C=new byte[32];
 static{Arrays.fill(S,(byte)0x42);Arrays.fill(C,(byte)0x57);}
 static byte[] pub(byte[] secret)throws Exception{
  HandshakeState h=NoisePairing.accept(secret);
  byte[] key=new byte[32];h.getLocalKeyPair().getPublicKey(key,0);h.destroy();return key;
 }
 static String hex(byte[] b){StringBuilder s=new StringBuilder();for(byte x:b)s.append(String.format("%02x",x&255));return s.toString();}
 static void send(DataOutputStream d,byte[] b,int n)throws Exception{if(n<1||n>4096)throw new IOException();d.writeShort(n);d.write(b,0,n);d.flush();}
 static int recv(DataInputStream d,byte[] b)throws Exception{int n=d.readUnsignedShort();if(n<1||n>4096)throw new IOException();d.readFully(b,0,n);return n;}
 public static void main(String[] args)throws Exception{
  if(args.length==1&&args[0].equals("vectors")){System.out.println(hex(S));System.out.println(hex(pub(C)));return;}
  if(args.length!=1)throw new IllegalArgumentException("port");
  HandshakeState h=NoisePairing.initiate(C,pub(S));
  try(Socket socket=new Socket("127.0.0.1",Integer.parseInt(args[0]))){
   socket.setSoTimeout(10000);
   DataOutputStream out=new DataOutputStream(socket.getOutputStream());
   DataInputStream in=new DataInputStream(socket.getInputStream());
   byte[] buf=new byte[4096],plain=new byte[4096],empty=new byte[0];
   int n=h.writeMessage(buf,0,empty,0,0);send(out,buf,n);
   n=recv(in,buf);if(h.readMessage(buf,0,n,plain,0)!=0)throw new IOException();
   n=h.writeMessage(buf,0,empty,0,0);send(out,buf,n);
   CipherStatePair state=h.split();
   byte[] ping="interop-ping".getBytes(StandardCharsets.US_ASCII);
   n=state.getSender().encryptWithAd(null,ping,0,buf,0,ping.length);send(out,buf,n);
   n=recv(in,buf);int m=state.getReceiver().decryptWithAd(null,buf,0,plain,0,n);
   if(!"interop-pong".equals(new String(plain,0,m,StandardCharsets.US_ASCII)))throw new IOException("encrypted reply mismatch");
   state.destroy();System.out.println("Java/Rust Noise XK interop PASS");
  }finally{h.destroy();}
 }
}
