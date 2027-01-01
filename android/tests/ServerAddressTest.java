package org.tuyaserver.mobile;
public final class ServerAddressTest {
 public static void main(String[] args){
  if(!ServerAddress.normalize(" https://home.example:8443/ ").equals("https://home.example:8443"))throw new AssertionError();
  if(!ServerAddress.normalize("home.example").equals("https://home.example:8080"))throw new AssertionError("default scheme/port");
  if(!ServerAddress.normalize("192.0.2.10").equals("https://192.0.2.10:8080"))throw new AssertionError("IP");
  if(!ServerAddress.normalize("https://home.example").equals("https://home.example:8080"))throw new AssertionError("default port");
  for(String s:new String[]{"http://home.example","https://u:p@home.example","https://home.example/a","https://home.example?q=x","https://home.example#x","https://home.example:65536","https://home.example:0","file:///tmp/x","https://","https://home.example\\evil"}){
   try{ServerAddress.normalize(s);throw new AssertionError("accepted "+s);}catch(IllegalArgumentException expected){}
  }
  if(!ServerAddress.normalize("noise://home.example:8181").equals("noise://home.example:8181"))throw new AssertionError("noise URI");
  for(String s:new String[]{"noise://home.example","noise://home.example:0","noise://user@home.example:8181","noise://home.example:8181/path"}){
   try{ServerAddress.normalize(s);throw new AssertionError("accepted "+s);}catch(IllegalArgumentException expected){}
  }
  if(!ServerAddress.normalize("home.example").equals("https://home.example:8080"))throw new AssertionError("fresh login requires no pairing");
  if(!ServerAddress.normalize("home.example:9191").equals("https://home.example:9191"))throw new AssertionError("explicit HTTPS port");
  System.out.println("HTTPS direct login and legacy Noise address validation PASS");
 }
}
