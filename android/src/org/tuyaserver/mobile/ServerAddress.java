package org.tuyaserver.mobile;
import java.net.URI;
final class ServerAddress {
 static String normalize(String input) {
  try {
   String raw=input.trim();
   URI u = new URI(raw.contains("://")?raw:"https://"+raw);
   String path=u.getRawPath();
   if (!"https".equalsIgnoreCase(u.getScheme()) || u.getHost()==null ||
       u.getRawUserInfo()!=null || u.getRawQuery()!=null || u.getRawFragment()!=null ||
       (path!=null && !path.isEmpty() && !path.equals("/")) ||
       u.getPort()==0 || u.getPort()>65535) throw new IllegalArgumentException();
   return "https://"+u.getHost()+":"+(u.getPort()<0?8080:u.getPort());
  } catch(Exception e) {throw new IllegalArgumentException("Введите имя или IP-адрес сервера без пути и параметров.");}
 }
}
