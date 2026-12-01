package org.tuyaserver.mobile;
import java.io.*;
import java.net.*;
import java.security.MessageDigest;
import java.security.cert.*;
import javax.net.ssl.*;

public final class PinnedTlsTest{
 static String hex(byte[] b){StringBuilder s=new StringBuilder();for(byte x:b)s.append(String.format("%02X",x&255));return s.toString();}
 static boolean connect(String host,String pin,int port)throws Exception{
  HttpsURLConnection c=(HttpsURLConnection)new URL("https://"+host+":"+port+"/").openConnection(Proxy.NO_PROXY);
  c.setConnectTimeout(3000);c.setReadTimeout(3000);
  if(!pin.isEmpty())c.setSSLSocketFactory(PinnedTls.factory(pin));
  try{return c.getResponseCode()==200;}catch(SSLException e){return false;}finally{c.disconnect();}
 }
 public static void main(String[] args)throws Exception{
  String pin;try(InputStream in=new FileInputStream(args[0])){pin=hex(MessageDigest.getInstance("SHA-256").digest(CertificateFactory.getInstance("X.509").generateCertificate(in).getEncoded()));}
  int port=Integer.parseInt(args[1]);
  if(!connect("localhost",pin,port))throw new AssertionError("correct pin rejected");
  if(connect("127.0.0.1",pin,port))throw new AssertionError("wrong hostname accepted");
  if(connect("localhost","0000000000000000000000000000000000000000000000000000000000000000",port))throw new AssertionError("wrong pin accepted");
  if(connect("localhost","",port))throw new AssertionError("unknown CA accepted by default");
  if(!PinnedTls.normalize(pin.toLowerCase()).equals(pin))throw new AssertionError("normalization");
  try{PinnedTls.normalize("invalid");throw new AssertionError("bad pin accepted");}catch(IllegalArgumentException expected){}
  System.out.println("TLS PASS: correct pin accepted; wrong pin, hostname and unknown CA rejected");
 }
}
