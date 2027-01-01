package org.tuyaserver.mobile;

import java.net.Proxy;
import java.net.URL;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.security.MessageDigest;
import java.security.cert.CertificateException;
import java.security.cert.X509Certificate;
import java.util.List;
import javax.net.ssl.HttpsURLConnection;
import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLSocketFactory;
import javax.net.ssl.TrustManager;
import javax.net.ssl.TrustManagerFactory;
import javax.net.ssl.X509TrustManager;

/** Automatic server identity verification for TuyaServer API only.
 * Platform CA trust remains the first path. A self-signed deployment is
 * accepted only if its independently verified SPKI digest matches the
 * public identity provisioned in this signed app. No TOFU, hostname bypass,
 * global SSL changes, credentials in trust decisions, or HTTP fallback.
 */
final class ServerTls {
 private static final String DEPLOYMENT_SPKI_SHA256="da255223b0cfaed45b31df27f3ae8c46c4bdf307cd290c3f6556eeb0071882f4";
 private static SSLSocketFactory cached;
 private ServerTls(){}
 static synchronized SSLSocketFactory serverFactory()throws Exception{
  if(cached==null)cached=factory(DEPLOYMENT_SPKI_SHA256);
  return cached;
 }
 static HttpsURLConnection open(String address)throws Exception{
  URL url=new URL(address);
  if(!"https".equals(url.getProtocol())||url.getHost().isEmpty()||url.getUserInfo()!=null)
   throw new SecurityException("Invalid secure endpoint");
  HttpsURLConnection c=(HttpsURLConnection)url.openConnection(Proxy.NO_PROXY);
  c.setSSLSocketFactory(serverFactory());
  // HttpsURLConnection retains the platform hostname verifier. The
  // updater is intentionally outside this per-connection trust policy.
  return c;
 }
 static X509TrustManager trustManager(KeyStore keys)throws GeneralSecurityException{
  TrustManagerFactory f=TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm());
  f.init(keys);
  for(TrustManager t:f.getTrustManagers())if(t instanceof X509TrustManager)return (X509TrustManager)t;
  throw new GeneralSecurityException("No platform X509 trust manager");
 }
 static byte[] pinBytes(String hex){
  if(hex==null||!hex.matches("[0-9a-fA-F]{64}"))throw new IllegalArgumentException("Invalid SPKI digest");
  byte[] b=new byte[32];for(int i=0;i<b.length;i++)b[i]=(byte)Integer.parseInt(hex.substring(i*2,i*2+2),16);
  return b;
 }
 static SSLSocketFactory factory(String digest)throws Exception{
  final byte[] pin=pinBytes(digest);
  final X509TrustManager platform=trustManager(null);
  X509TrustManager verifier=new X509TrustManager(){
   @Override public X509Certificate[] getAcceptedIssuers(){return platform.getAcceptedIssuers();}
   @Override public void checkClientTrusted(X509Certificate[] chain,String authType)throws CertificateException{
    platform.checkClientTrusted(chain,authType);
   }
   @Override public void checkServerTrusted(X509Certificate[] chain,String authType)throws CertificateException{
    try{platform.checkServerTrusted(chain,authType);return;}
    catch(CertificateException untrusted){
     try{
      if(chain==null||chain.length!=1||chain[0]==null||authType==null||authType.isEmpty())throw untrusted;
      X509Certificate leaf=chain[0];
      if(!MessageDigest.isEqual(pin,MessageDigest.getInstance("SHA-256").digest(leaf.getPublicKey().getEncoded())))throw untrusted;
      leaf.checkValidity();
      if(!leaf.getSubjectX500Principal().equals(leaf.getIssuerX500Principal()))throw untrusted;
      leaf.verify(leaf.getPublicKey());
      List<String> eku=leaf.getExtendedKeyUsage();
      if(eku==null||!eku.contains("1.3.6.1.5.5.7.3.1"))throw untrusted;
      // Treat only the verified self-signed certificate as an in-memory
      // trust anchor. Keep the standard X509 server usage checks.
      KeyStore local=KeyStore.getInstance(KeyStore.getDefaultType());local.load(null,null);
      local.setCertificateEntry("verified-deployment",leaf);
      trustManager(local).checkServerTrusted(chain,authType);
     }catch(CertificateException e){throw e;}
     catch(Exception e){throw new CertificateException("Server key validation failed",e);}
    }
   }
  };
  SSLContext context=SSLContext.getInstance("TLS");
  context.init(null,new TrustManager[]{verifier},null);
  return context.getSocketFactory();
 }
}
