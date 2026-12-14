package org.tuyaserver.mobile;

import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.util.Arrays;
import java.util.concurrent.TimeUnit;

public final class NoiseFrameReaderTest {
 public static void main(String[] args)throws Exception{
  try(ServerSocket listener=new ServerSocket(0,1,InetAddress.getLoopbackAddress());
      Socket client=new Socket(InetAddress.getLoopbackAddress(),listener.getLocalPort());
      Socket peer=listener.accept()){
   byte[] data=new byte[3];
   peer.getOutputStream().write(new byte[]{1,2,3});peer.getOutputStream().flush();
   NoiseFrameReader.readFully(client,client.getInputStream(),data,0,3,System.nanoTime()+TimeUnit.SECONDS.toNanos(2));
   if(!Arrays.equals(data,new byte[]{1,2,3}))throw new AssertionError("frame mismatch");
   peer.getOutputStream().write(1);peer.getOutputStream().flush();
   try{
    NoiseFrameReader.readFully(client,client.getInputStream(),data,0,3,System.nanoTime()+TimeUnit.MILLISECONDS.toNanos(100));
    throw new AssertionError("partial read escaped deadline");
   }catch(SocketTimeoutException expected){}
   try{
    NoiseFrameReader.readFully(client,client.getInputStream(),data,0,1,System.nanoTime()-1);
    throw new AssertionError("expired deadline accepted");
   }catch(SocketTimeoutException expected){}
  }
  // WAN-like split response: a pause longer than the media polling interval.
  for(boolean media:new boolean[]{false,true}){
   try(ServerSocket listener=new ServerSocket(0,1,InetAddress.getLoopbackAddress());
       Socket client=new Socket(InetAddress.getLoopbackAddress(),listener.getLocalPort());
       Socket peer=listener.accept()){
    peer.getOutputStream().write(1);peer.getOutputStream().flush();
    Thread sender=new Thread(()->{try{Thread.sleep(750);peer.getOutputStream().write(new byte[]{2,3});peer.getOutputStream().flush();}catch(Exception e){throw new RuntimeException(e);}});
    sender.start();byte[] data=new byte[3];long deadline=System.nanoTime()+TimeUnit.SECONDS.toNanos(3);
    if(media)NoiseFrameReader.readMediaFully(client,client.getInputStream(),data,0,3,deadline);
    else NoiseFrameReader.readFully(client,client.getInputStream(),data,0,3,deadline);
    sender.join();if(!Arrays.equals(data,new byte[]{1,2,3}))throw new AssertionError("Delayed fragmented frame mismatch");
   }
  }
  System.out.println("NoiseFrameReader PASS");
 }
}
