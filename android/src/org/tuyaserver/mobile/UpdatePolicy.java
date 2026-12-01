package org.tuyaserver.mobile;
import java.net.URL;
import java.util.Arrays;
final class UpdatePolicy{
 static int compare(String a,String b){
  if(!a.matches("[0-9]{1,5}\\.[0-9]{1,5}\\.[0-9]{1,5}")||!b.matches("[0-9]{1,5}\\.[0-9]{1,5}\\.[0-9]{1,5}"))throw new IllegalArgumentException("version");
  String[] x=a.split("\\."),y=b.split("\\.");for(int i=0;i<3;i++){int c=Integer.compare(Integer.parseInt(x[i]),Integer.parseInt(y[i]));if(c!=0)return c;}return 0;
 }

 static boolean allowed(URL u,boolean asset){
  String host=u.getHost();
  return u.getProtocol().equals("https")&&u.getUserInfo()==null&&(u.getPort()==-1||u.getPort()==443)&&
   (asset?Arrays.asList("github.com","release-assets.githubusercontent.com","objects.githubusercontent.com").contains(host):host.equals("api.github.com"));
 }
 static boolean validRelease(String tag,String current,String digest,long size,String url){
  return tag.matches("android-v[0-9]{1,5}\\.[0-9]{1,5}\\.[0-9]{1,5}")&&compare(tag.substring(9),current)>0&&
   digest.matches("sha256:[a-fA-F0-9]{64}")&&size>0&&size<=32L*1024*1024&&
   url.equals("https://github.com/DeadSoulf/TuyaServer/releases/download/"+tag+"/TuyaServer.apk");
 }
}
