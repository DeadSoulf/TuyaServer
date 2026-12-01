package org.tuyaserver.mobile;
import java.security.MessageDigest;
import java.security.cert.*;
import java.util.List;
import javax.net.ssl.*;

/** Explicit out-of-band leaf certificate trust, scoped to one Api instance.
 * HTTPS hostname verification remains enabled by HttpsURLConnection. */
final class PinnedTls {
 static String normalize(String input){
  String s=input.trim().replace(":","").replace(" ","").toUpperCase(java.util.Locale.ROOT);
  if(!s.isEmpty()&&!s.matches("[0-9A-F]{64}"))throw new IllegalArgumentException("Отпечаток SHA-256 должен содержать 64 шестнадцатеричных символа.");
  return s;
 }
 static byte[] decode(String pin){
  byte[] b=new byte[32];
  for(int i=0;i<32;i++)b[i]=(byte)Integer.parseInt(pin.substring(i*2,i*2+2),16);
  return b;
 }
 static SSLSocketFactory factory(String pin)throws Exception{return factoryPins(new String[]{pin});}
 static SSLSocketFactory factoryPins(String[] pins)throws Exception{
  if(pins.length==0||(pins.length==1&&pins[0].isEmpty()))return null;
  final byte[][] expected=new byte[pins.length][];
  for(int i=0;i<pins.length;i++){String p=normalize(pins[i]);if(p.isEmpty())throw new IllegalArgumentException("Empty pin");expected[i]=decode(p);}
  X509TrustManager manager=new X509TrustManager(){
   public X509Certificate[] getAcceptedIssuers(){return new X509Certificate[0];}
   public void checkClientTrusted(X509Certificate[] chain,String auth)throws CertificateException{throw new CertificateException("Client certificate not supported");}
   public void checkServerTrusted(X509Certificate[] chain,String auth)throws CertificateException{
    if(chain==null||chain.length==0||auth==null||auth.isEmpty())throw new CertificateException("Missing peer certificate");
    X509Certificate leaf=chain[0];leaf.checkValidity();
    try{
     byte[] actual=MessageDigest.getInstance("SHA-256").digest(leaf.getEncoded());
     boolean matched=false;for(byte[] p:expected)matched|=MessageDigest.isEqual(p,actual);
     if(!matched)throw new CertificateException("Certificate fingerprint mismatch");
     List<String> eku=leaf.getExtendedKeyUsage();
     if(eku!=null&&!eku.contains("1.3.6.1.5.5.7.3.1")&&!eku.contains("2.5.29.37.0"))throw new CertificateException("Not a TLS server certificate");
    }catch(CertificateException e){throw e;}catch(Exception e){throw new CertificateException("Certificate validation failed",e);}
   }
  };
  SSLContext context=SSLContext.getInstance("TLS");context.init(null,new TrustManager[]{manager},null);return context.getSocketFactory();
 }
}
