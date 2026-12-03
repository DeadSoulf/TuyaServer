package org.tuyaserver.mobile;
import java.net.URI;
final class ServerAddress {
 static String normalize(String input) {
  try {
   String raw=input.trim();
   URI u = new URI(raw.contains("://")?raw:"https://"+raw);
   String path=u.getRawPath();
   boolean noise="noise".equalsIgnoreCase(u.getScheme());
   if ((!noise&&!"https".equalsIgnoreCase(u.getScheme())) || u.getHost()==null ||
       u.getRawUserInfo()!=null || u.getRawQuery()!=null || u.getRawFragment()!=null ||
       (path!=null && !path.isEmpty() && !path.equals("/")) ||
       u.getPort()==0 || u.getPort()>65535) throw new IllegalArgumentException();
   if(noise){
    if(u.getPort()<1||!u.getHost().matches("[a-zA-Z0-9.-]+"))throw new IllegalArgumentException();
    return "noise://"+u.getHost().toLowerCase(java.util.Locale.ROOT)+":"+u.getPort();
   }
   return "https://"+u.getHost()+":"+(u.getPort()<0?8080:u.getPort());
  } catch(Exception e) {throw new IllegalArgumentException("Введите имя или IP-адрес сервера без пути и параметров.");}
 }
}
