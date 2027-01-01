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
 static final String VERSION="0.5.98";
 static final String REPO="DeadSoulf/TuyaServer",ASSET="TuyaServer.apk";
 static final long MAX_APK=32L*1024*1024;
 static final class Release{
  final String version,url,digest,notes;final long size;
  Release(String v,String u,String d,long s,String notes){version=v;url=u;digest=d;size=s;this.notes=notes;}
 }
 static HttpsURLConnection open(String address,boolean asset)throws Exception{
  URL u=new URL(address);
  for(int n=0;n<5;n++){
   if(!UpdatePolicy.allowed(u,asset))throw new SecurityException("Недопустимый адрес загрузки");
   HttpsURLConnection c=(HttpsURLConnection)u.openConnection(Proxy.NO_PROXY);c.setInstanceFollowRedirects(false);c.setConnectTimeout(8000);c.setReadTimeout(12000);c.setUseCaches(false);
   c.setRequestProperty("User-Agent","TuyaServer-Android/"+VERSION);c.setRequestProperty("Accept",asset?"application/octet-stream":"application/vnd.github+json");
   int code=c.getResponseCode();if(code==200)return c;
   String next=c.getHeaderField("Location");c.disconnect();if(!asset||code<300||code>=400||next==null)throw new IOException("HTTP "+code);u=new URL(u,next);
  }throw new IOException("Redirect limit");
 }
 static Release check()throws Exception{
  long deadline=System.nanoTime()+25_000_000_000L;
  HttpsURLConnection c=open("https://api.github.com/repos/"+REPO+"/releases?per_page=100",false);
  JSONArray releases;
  try(InputStream in=c.getInputStream();ByteArrayOutputStream out=new ByteArrayOutputStream()){
   byte[] b=new byte[8192];int n;while((n=in.read(b))!=-1){if(out.size()+n>4*1024*1024||System.nanoTime()>deadline)throw new IOException("response limit");out.write(b,0,n);}
   releases=new JSONArray(out.toString("UTF-8"));
  }finally{c.disconnect();}
  Release best=null;
  for(int i=0;i<releases.length();i++){
   JSONObject r=releases.optJSONObject(i);if(r==null||r.optBoolean("draft",true)||r.optBoolean("prerelease",true))continue;
   String tag=r.optString("tag_name");if(!tag.matches("android-v[0-9]{1,5}\\.[0-9]{1,5}\\.[0-9]{1,5}"))continue;
   String v=tag.substring(9);if(UpdatePolicy.compare(v,VERSION)<=0||(best!=null&&UpdatePolicy.compare(v,best.version)<=0))continue;
   JSONArray assets=r.optJSONArray("assets");if(assets==null)continue;
   for(int j=0;j<assets.length();j++){JSONObject a=assets.optJSONObject(j);if(a==null||!ASSET.equals(a.optString("name")))continue;
    String url="https://github.com/"+REPO+"/releases/download/"+tag+"/"+ASSET;
    String digest=a.optString("digest");long size=a.optLong("size",-1);
    if(UpdatePolicy.validRelease(tag,VERSION,digest,size,a.optString("browser_download_url"))){String notes=r.optString("body","");if(notes.length()>4000)notes=notes.substring(0,4000);best=new Release(v,url,digest.substring(7).toLowerCase(Locale.ROOT),size,notes);}
   }
  }return best;
 }
 static String hex(byte[] b){StringBuilder s=new StringBuilder();for(byte x:b)s.append(String.format(Locale.ROOT,"%02x",x&255));return s.toString();}
 static File file(Context ctx){return new File(ctx.getCacheDir(),ASSET);}
 interface Progress{void changed(int percent);}
 static void download(Context ctx,Release r,Progress progress)throws Exception{
  File target=file(ctx),tmp=new File(ctx.getCacheDir(),"update-pending.apk");target.delete();tmp.delete();
  try{
   MessageDigest md=MessageDigest.getInstance("SHA-256");HttpsURLConnection c=open(r.url,true);
   try(InputStream in=c.getInputStream();OutputStream out=new FileOutputStream(tmp)){
    byte[] b=new byte[8192];int n,last=-1;long count=0,deadline=System.nanoTime()+120_000_000_000L;
    while((n=in.read(b))!=-1){count+=n;if(count>r.size||count>MAX_APK||System.nanoTime()>deadline)throw new IOException("download limit");md.update(b,0,n);out.write(b,0,n);int percent=(int)(count*100/r.size);if(percent!=last){last=percent;progress.changed(percent);}}
    if(count!=r.size||!hex(md.digest()).equals(r.digest))throw new SecurityException("Контрольная сумма APK не совпадает");
   }finally{c.disconnect();}
   PackageManager pm=ctx.getPackageManager();
   PackageInfo installed=pm.getPackageInfo(ctx.getPackageName(),PackageManager.GET_SIGNATURES),next=pm.getPackageArchiveInfo(tmp.getAbsolutePath(),PackageManager.GET_SIGNATURES);
   if(next==null||!ctx.getPackageName().equals(next.packageName)||next.versionCode<=installed.versionCode||!r.version.equals(next.versionName)||next.signatures==null||installed.signatures==null||next.signatures.length!=1||installed.signatures.length!=1||!next.signatures[0].equals(installed.signatures[0]))throw new SecurityException("Подпись или версия APK не совпадает. Тестовую сборку нужно один раз заменить постоянной.");
   if(!tmp.renameTo(target))throw new IOException("rename");
  }finally{tmp.delete();}
 }
}
