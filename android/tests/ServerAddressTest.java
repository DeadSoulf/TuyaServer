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
  String paired="noise://home.example:8181";
  if(!ServerAddress.loginAddress("home.example",null).equals(paired))throw new AssertionError("fresh login must not default to TLS");
  if(!ServerAddress.loginAddress("home.example:8080",null).equals(paired))throw new AssertionError("legacy bare endpoint migrates to Noise");
  if(!ServerAddress.loginAddress(" HOME.EXAMPLE ",paired).equals(paired))throw new AssertionError("paired case-insensitive host");
  if(!ServerAddress.loginAddress("192.0.2.10",null).equals("noise://192.0.2.10:8181"))throw new AssertionError("default Noise IPv4");
  if(!ServerAddress.loginAddress("home.example", "noise://home.example:9191").equals("noise://home.example:9191"))throw new AssertionError("preserve paired port");
  if(!ServerAddress.loginAddress("home.example:9191",null).equals("noise://home.example:9191"))throw new AssertionError("explicit Noise port");
  if(!ServerAddress.loginAddress("other.example",paired).equals("noise://other.example:8181"))throw new AssertionError("do not reuse another server");
  if(!ServerAddress.loginAddress("https://home.example:8080",paired).equals("https://home.example:8080"))throw new AssertionError("explicit verified HTTPS");
  if(!ServerAddress.loginAddress(paired,paired).equals(paired))throw new AssertionError("explicit Noise");
  for(String s:new String[]{"http://home.example","home.example/path","home.example?q=x","user@home.example","home.example:0","home.example:65536"}){
   try{ServerAddress.loginAddress(s,paired);throw new AssertionError("accepted "+s);}catch(IllegalArgumentException expected){}
  }
  System.out.println("HTTPS and Noise address validation and certificate-free login PASS");
 }
}
