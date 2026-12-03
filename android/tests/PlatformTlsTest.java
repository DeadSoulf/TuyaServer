package org.tuyaserver.mobile;
import java.net.URL;
import javax.net.ssl.HttpsURLConnection;
import javax.net.ssl.SSLException;

public final class PlatformTlsTest {
 static void request(String host,String port,boolean expected)throws Exception{
  HttpsURLConnection c=(HttpsURLConnection)new URL("https://"+host+":"+port+"/").openConnection();
  c.setConnectTimeout(3000);c.setReadTimeout(3000);
  try{
   int status=c.getResponseCode();
   if(!expected||status!=200)throw new AssertionError("Unexpected TLS success/status: "+status);
  }catch(SSLException e){if(expected)throw e;}
  finally{c.disconnect();}
 }
 public static void main(String[] args)throws Exception{
  boolean trusted=args[1].equals("trusted");
  request("localhost",args[0],trusted);
  if(trusted)request("127.0.0.1",args[0],false);
  System.out.println("Platform TLS checks passed: "+args[1]);
 }
}
