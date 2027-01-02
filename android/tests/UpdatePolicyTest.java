package org.tuyaserver.mobile;
import java.net.URL;
public final class UpdatePolicyTest {
 static void check(boolean b){if(!b)throw new AssertionError();}
 public static void main(String[] args)throws Exception{
  check(UpdatePolicy.compare("0.10.0","0.2.0")>0);
  check(UpdatePolicy.compare("0.2.0","0.2.0")==0);
  check(UpdatePolicy.allowed(new URL("https://api.github.com/repos/test"),false));
  check(UpdatePolicy.allowed(new URL("https://release-assets.githubusercontent.com/file"),true));
  for(String s:new String[]{"http://github.com/file","https://github.com.evil.example/file","https://github.com@evil.example/file","https://github.com:8443/file","https://user@github.com/file"}){
   check(!UpdatePolicy.allowed(new URL(s),true));
  }
  String tag="android-v0.2.1",digest="sha256:"+"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",url="https://github.com/DeadSoulf/TuyaServer/releases/download/"+tag+"/TuyaServer.apk";
  check(UpdatePolicy.validRelease(tag,"0.2.0",digest,100,url));
  check(UpdatePolicy.RELEASE_API.equals("https://api.github.com/repositories/1475212160/releases?per_page=100"));
  for(String repo:new String[]{"TuyaServer","HomeAiServer"})for(String asset:new String[]{"TuyaServer.apk","HomeAiServer.apk"})
   check(UpdatePolicy.validRelease(tag,"0.2.0",digest,100,"https://github.com/DeadSoulf/"+repo+"/releases/download/"+tag+"/"+asset));
  for(String invalid:new String[]{url+"?extra=1",url+"/",url.replace("DeadSoulf","OtherOwner"),url.replace("TuyaServer/releases","OtherRepo/releases"),url.replace(tag,"android-v0.2.2"),url.replace("TuyaServer.apk","Other.apk")})
   check(!UpdatePolicy.validRelease(tag,"0.2.0",digest,100,invalid));
  check(!UpdatePolicy.validRelease("v1.2.0","0.2.0",digest,100,url));
  check(!UpdatePolicy.validRelease(tag,"0.2.1",digest,100,url));
  check(!UpdatePolicy.validRelease(tag,"0.2.0","",100,url));
  check(!UpdatePolicy.validRelease(tag,"0.2.0",digest,0,url));
  check(!UpdatePolicy.validRelease(tag,"0.2.0",digest,40L*1024*1024,url));
  check(!UpdatePolicy.validRelease(tag,"0.2.0",digest,100,"https://example.com/TuyaServer.apk"));
  // Startup gate survives canceled installation, process death and offline checks.
  check(UpdatePolicy.canEnter("0.5.93","",null));
  check(UpdatePolicy.canEnter("0.5.93","0.5.92",null));
  check(!UpdatePolicy.canEnter("0.5.93","","0.5.94"));
  check(!UpdatePolicy.canEnter("0.5.93","0.5.94",null));
  check(!UpdatePolicy.canEnter("0.5.93","0.5.95","0.5.94"));
  check(UpdatePolicy.requiredVersion("0.5.93","0.5.94","0.6.0").equals("0.6.0"));
  check(UpdatePolicy.requiredVersion("0.5.93","0.5.95","0.5.94").equals("0.5.95"));
  check(UpdatePolicy.canEnter("0.5.94","0.5.94",null));
  check(UpdatePolicy.canEnter("0.5.95","0.5.94",null));
  check(UpdatePolicy.canEnter("0.5.93","invalid",null));
  System.out.println("MANDATORY UPDATE PASS: cached release, offline, lower/withdrawn result, cancellation/restart, installed version");
  System.out.println("UPDATE POLICY PASS: version ordering, stable Android tag, fixed asset, size/digest, redirect hosts");
 }
}
