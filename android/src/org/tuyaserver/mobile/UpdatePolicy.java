package org.tuyaserver.mobile;
import java.net.URL;
import java.util.Arrays;
final class UpdatePolicy{
 static int compare(String a,String b){
  if(!a.matches("[0-9]{1,5}\\.[0-9]{1,5}\\.[0-9]{1,5}")||!b.matches("[0-9]{1,5}\\.[0-9]{1,5}\\.[0-9]{1,5}"))throw new IllegalArgumentException("version");
  String[] x=a.split("\\."),y=b.split("\\.");for(int i=0;i<3;i++){int c=Integer.compare(Integer.parseInt(x[i]),Integer.parseInt(y[i]));if(c!=0)return c;}return 0;
 }

 // A previously observed newer release remains required even if the endpoint is offline
 // or temporarily omits that release. Only an equal/newer installed version clears it.
 static String requiredVersion(String current,String cached,String observed){
  String best="";
  for(String v:new String[]{cached,observed}){
   if(v==null||!v.matches("[0-9]{1,5}\\.[0-9]{1,5}\\.[0-9]{1,5}"))continue;
   if(compare(v,current)>0&&(best.isEmpty()||compare(v,best)>0))best=v;
  }
  return best;
 }
 static boolean canEnter(String current,String cached,String observed){return requiredVersion(current,cached,observed).isEmpty();}
 static boolean allowed(URL u,boolean asset){
  String host=u.getHost();
  return u.getProtocol().equals("https")&&u.getUserInfo()==null&&(u.getPort()==-1||u.getPort()==443)&&
   (asset?Arrays.asList("github.com","release-assets.githubusercontent.com","objects.githubusercontent.com").contains(host):host.equals("api.github.com"));
 }
 // Stable GitHub repository ID survives an owner-approved repository rename.
 static final String RELEASE_API="https://api.github.com/repositories/1475212160/releases?per_page=100";
 static boolean releaseAsset(String name){return "TuyaServer.apk".equals(name)||"HomeAiServer.apk".equals(name);}
 static boolean validRelease(String tag,String current,String digest,long size,String url){
  return tag.matches("android-v[0-9]{1,5}\\.[0-9]{1,5}\\.[0-9]{1,5}")&&compare(tag.substring(9),current)>0&&
   digest.matches("sha256:[a-fA-F0-9]{64}")&&size>0&&size<=32L*1024*1024&&
   validAssetUrl(tag,url);
 }
 static boolean validAssetUrl(String tag,String url){
  if(url==null)return false;
  for(String repo:new String[]{"TuyaServer","HomeAiServer"}){
   String prefix="https://github.com/DeadSoulf/"+repo+"/releases/download/"+tag+"/";
   if(url.startsWith(prefix)&&releaseAsset(url.substring(prefix.length())))return true;
  }
  return false;
 }
}
