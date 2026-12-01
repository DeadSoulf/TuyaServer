package org.tuyaserver.mobile;
import android.content.Context;
import android.content.pm.*;
import org.json.*;
import java.net.*;
import java.io.*;
import javax.net.ssl.HttpsURLConnection;
import java.security.MessageDigest;
import java.util.*;

final class AppUpdate{
 static final String VERSION="0.2.0";
 static final String REPO="DeadSoulf/TuyaServer",ASSET="TuyaServer.apk";
 static final long MAX_APK=32L*1024*1024;
 static final class Release{
  final String version,url,digest;final long size;
  Release(String v,String u,String d,long s){version=v;url=u;digest=d;size=s;}
 }
 static int compare(String a,String b){
  if(!a.matches("[0-9]{1,5}\\.[0-9]{1,5}\\.[0-9]{1,5}")||!b.matches("[0-9]{1,5}\\.[0-9]{1,5}\\.[0-9]{1,5}"))throw new IllegalArgumentException("version");
  String[] x=a.split("\\."),y=b.split("\\.");for(int i=0;i<3;i++){int c=Integer.compare(Integer.parseInt(x[i]),Integer.parseInt(y[i]));if(c!=0)return c;}return 0;
 }
 static HttpsURLConnection open(String address,boolean asset)throws Exception{
  URL u=new URL(address);
  for(int n=0;n<5;n++){
   String host=u.getHost();
   if(!u.getProtocol().equals("https")||u.getUserInfo()!=null||(u.getPort()!=-1&&u.getPort()!=443)||
      !(asset?Arrays.asList("github.com","release-assets.githubusercontent.com","objects.githubusercontent.com").contains(host):host.equals("api.github.com")))throw new SecurityException("Недопустимый адрес загрузки");
   HttpsURLConnection c=(HttpsURLConnection)u.openConnection(Proxy.NO_PROXY);c.setInstanceFollowRedirects(false);c.setConnectTimeout(8000);c.setReadTimeout(12000);c.setUseCaches(false);
   c.setRequestProperty("User-Agent","TuyaServer-Android/"+VERSION);c.setRequestProperty("Accept",asset?"application/octet-stream":"application/vnd.github+json");
   int code=c.getResponseCode();if(code==200)return c;
   String next=c.getHeaderField("Location");c.disconnect();if(!asset||code<300||code>=400||next==null)throw new IOException("HTTP "+code);u=new URL(u,next);
  }throw new IOException("Redirect limit");
 }
 static Release check()throws Exception{
  HttpsURLConnection c=open("https://api.github.com/repos/"+REPO+"/releases?per_page=100",false);
  JSONArray releases;
  try(InputStream in=c.getInputStream();ByteArrayOutputStream out=new ByteArrayOutputStream()){
   byte[] b=new byte[8192];int n;while((n=in.read(b))!=-1){if(out.size()+n>4*1024*1024)throw new IOException("response size");out.write(b,0,n);}
   releases=new JSONArray(out.toString("UTF-8"));
  }finally{c.disconnect();}
  Release best=null;
  for(int i=0;i<releases.length();i++){
   JSONObject r=releases.optJSONObject(i);if(r==null||r.optBoolean("draft",true)||r.optBoolean("prerelease",true))continue;
   String tag=r.optString("tag_name");if(!tag.matches("android-v[0-9]{1,5}\\.[0-9]{1,5}\\.[0-9]{1,5}"))continue;
   String v=tag.substring(9);if(compare(v,VERSION)<=0||(best!=null&&compare(v,best.version)<=0))continue;
   JSONArray assets=r.optJSONArray("assets");if(assets==null)continue;
   for(int j=0;j<assets.length();j++){JSONObject a=assets.optJSONObject(j);if(a==null||!ASSET.equals(a.optString("name")))continue;
    String url="https://github.com/"+REPO+"/releases/download/"+tag+"/"+ASSET;
    String digest=a.optString("digest");long size=a.optLong("size",-1);
    if(url.equals(a.optString("browser_download_url"))&&digest.matches("sha256:[a-fA-F0-9]{64}")&&size>0&&size<=MAX_APK)best=new Release(v,url,digest.substring(7).toLowerCase(Locale.ROOT),size);
   }
  }return best;
 }
 static String hex(byte[] b){StringBuilder s=new StringBuilder();for(byte x:b)s.append(String.format(Locale.ROOT,"%02x",x&255));return s.toString();}
 static File file(Context ctx){return new File(ctx.getCacheDir(),ASSET);}
 static void download(Context ctx,Release r)throws Exception{
  File target=file(ctx),tmp=new File(ctx.getCacheDir(),"update.tmp");target.delete();tmp.delete();
  try{
   MessageDigest md=MessageDigest.getInstance("SHA-256");HttpsURLConnection c=open(r.url,true);
   try(InputStream in=c.getInputStream();OutputStream out=new FileOutputStream(tmp)){
    byte[] b=new byte[8192];int n;long count=0,deadline=System.nanoTime()+120_000_000_000L;
    while((n=in.read(b))!=-1){count+=n;if(count>r.size||count>MAX_APK||System.nanoTime()>deadline)throw new IOException("download limit");md.update(b,0,n);out.write(b,0,n);}
    if(count!=r.size||!hex(md.digest()).equals(r.digest))throw new SecurityException("Контрольная сумма APK не совпадает");
   }finally{c.disconnect();}
   PackageManager pm=ctx.getPackageManager();
   PackageInfo installed=pm.getPackageInfo(ctx.getPackageName(),PackageManager.GET_SIGNATURES),next=pm.getPackageArchiveInfo(tmp.getAbsolutePath(),PackageManager.GET_SIGNATURES);
   if(next==null||!ctx.getPackageName().equals(next.packageName)||next.versionCode<=installed.versionCode||!r.version.equals(next.versionName)||next.signatures==null||installed.signatures==null||next.signatures.length!=1||installed.signatures.length!=1||!next.signatures[0].equals(installed.signatures[0]))throw new SecurityException("Подпись или версия APK не совпадает. Тестовую сборку нужно один раз заменить постоянной.");
   if(!tmp.renameTo(target))throw new IOException("rename");
  }finally{tmp.delete();}
 }
}
