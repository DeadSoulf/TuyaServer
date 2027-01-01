package org.tuyaserver.mobile;
import java.io.FileInputStream;
import java.net.URL;
import java.security.MessageDigest;
import java.security.cert.CertificateFactory;
import java.security.cert.X509Certificate;
import javax.net.ssl.HttpsURLConnection;
import javax.net.ssl.SSLException;
import javax.net.ssl.SSLSocketFactory;
public final class ServerTlsTest {
 static String digest(String path)throws Exception{
  X509Certificate c;
  try(FileInputStream in=new FileInputStream(path)){c=(X509Certificate)CertificateFactory.getInstance("X.509").generateCertificate(in);}
  StringBuilder b=new StringBuilder();
  for(byte x:MessageDigest.getInstance("SHA-256").digest(c.getPublicKey().getEncoded()))b.append(String.format(java.util.Locale.ROOT,"%02x",x&255));
  return b.toString();
 }
 static void request(String host,String port,SSLSocketFactory factory,boolean expected)throws Exception{
  HttpsURLConnection c=(HttpsURLConnection)new URL("https://"+host+":"+port+"/").openConnection();
  c.setSSLSocketFactory(factory);c.setConnectTimeout(3000);c.setReadTimeout(3000);
  try{
   int status=c.getResponseCode();if(!expected||status!=200)throw new AssertionError("Unexpected success/status "+status);
  }catch(SSLException e){if(expected)throw e;}
  finally{c.disconnect();}
 }
 public static void main(String[] args)throws Exception{
  String port=args[0],pin=digest(args[1]),mode=args[2];
  SSLSocketFactory before=HttpsURLConnection.getDefaultSSLSocketFactory();
  String zero=new String(new char[64]).replace('\0','0');
  SSLSocketFactory f=ServerTls.factory(mode.equals("platform")?zero:pin);
  request("localhost",port,f,mode.equals("accept")||mode.equals("platform"));
  if(mode.equals("platform"))request("127.0.0.1",port,f,false);
  if(mode.equals("accept")){
   request("127.0.0.1",port,f,false);
   request("localhost",port,ServerTls.factory(new String(new char[64]).replace('\0','0')),false);
  }
  if(before!=HttpsURLConnection.getDefaultSSLSocketFactory())throw new AssertionError("global TLS changed");
  System.out.println("PINNED SERVER TLS "+mode+" PASS");
 }
}
