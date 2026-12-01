package org.tuyaserver.mobile;
import java.net.URI;
final class ServerAddress {
 static String normalize(String input) {
  try {
   URI u = new URI(input.trim());
   String path=u.getRawPath();
   if (!"https".equalsIgnoreCase(u.getScheme()) || u.getHost()==null ||
       u.getRawUserInfo()!=null || u.getRawQuery()!=null || u.getRawFragment()!=null ||
       (path!=null && !path.isEmpty() && !path.equals("/")) ||
       u.getPort()==0 || u.getPort()>65535) throw new IllegalArgumentException();
   return "https://"+u.getRawAuthority();
  } catch(Exception e) {throw new IllegalArgumentException("Введите HTTPS-адрес сервера без пути, логина и параметров.");}
 }
}
