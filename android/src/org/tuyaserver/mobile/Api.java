package org.tuyaserver.mobile;
import java.net.*;
import javax.net.ssl.HttpsURLConnection;
import java.io.*;
import java.nio.charset.StandardCharsets;
import org.json.*;

final class Api {
 final String base;
 final javax.net.ssl.SSLSocketFactory pinned;
 Api(String address)throws Exception{base=ServerAddress.normalize(address);pinned=PinnedTls.factoryPins(TrustedServers.PINS);}
 static final class Failure extends Exception {
  final int status;
  Failure(int s){super(s==401?"Сессия истекла":s==403?"Недостаточно прав":s==409?"Состояние изменилось или сервер занят":s==429?"Слишком много запросов":"Ошибка сервера: "+s);status=s;}
 }
 JSONObject get(String path,String token)throws Exception{return request(path,token,null);}
 JSONObject post(String path,String token,JSONObject data)throws Exception{return request(path,token,data);}
 private JSONObject request(String path,String token,JSONObject body)throws Exception {
  if(!path.startsWith("/")||path.startsWith("//")||path.contains(".."))throw new IllegalArgumentException("Invalid endpoint");
  HttpsURLConnection c=(HttpsURLConnection)new URL(base+"/api/v1"+path).openConnection(Proxy.NO_PROXY);
  try{
   if(pinned!=null)c.setSSLSocketFactory(pinned);
   c.setInstanceFollowRedirects(false);c.setConnectTimeout(8000);c.setReadTimeout((path.equals("/devices/switch")||path.equals("/yandex/sync"))?35000:12000);c.setUseCaches(false);
   c.setRequestProperty("Accept","application/json");
   if(token!=null)c.setRequestProperty("Authorization","Bearer "+token);
   if(body!=null){
    byte[] b=body.toString().getBytes(StandardCharsets.UTF_8);
    c.setRequestMethod("POST");c.setDoOutput(true);c.setRequestProperty("Content-Type","application/json");
    c.setRequestProperty("X-Tuya-Request","1");c.setFixedLengthStreamingMode(b.length);
    try(OutputStream out=c.getOutputStream()){out.write(b);}
   }
   int status=c.getResponseCode();
   if(status!=200)throw new Failure(status);
   try(InputStream in=c.getInputStream();ByteArrayOutputStream out=new ByteArrayOutputStream()){
    byte[] b=new byte[8192];int n;long deadline=System.nanoTime()+20_000_000_000L;
    while((n=in.read(b))!=-1){if(out.size()+n>4*1024*1024||System.nanoTime()>deadline)throw new IOException("Response limit");out.write(b,0,n);}
    return new JSONObject(new String(out.toByteArray(),StandardCharsets.UTF_8));
   }
  }finally{c.disconnect();}
 }
}
