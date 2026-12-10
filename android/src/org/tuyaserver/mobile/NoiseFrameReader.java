package org.tuyaserver.mobile;

import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.util.concurrent.TimeUnit;

/** A single monotonic deadline across all fragments of a Noise response phase. */
final class NoiseFrameReader {
 static void readFully(Socket socket,InputStream input,byte[] target,int offset,int length,long deadline)throws IOException {
  if(offset<0||length<0||offset>target.length-length)throw new IndexOutOfBoundsException();
  while(length>0){
   long remaining=deadline-System.nanoTime();
   if(remaining<=0)throw new SocketTimeoutException("Noise read deadline exceeded");
   long ms=TimeUnit.NANOSECONDS.toMillis(remaining);
   socket.setSoTimeout((int)Math.max(1,Math.min(Integer.MAX_VALUE,ms)));
   int n=input.read(target,offset,length);
   if(n<0)throw new EOFException("Noise peer closed");
   if(n==0)continue;
   offset+=n;length-=n;
  }
  if(deadline-System.nanoTime()<=0)throw new SocketTimeoutException("Noise read deadline exceeded");
 }
}
