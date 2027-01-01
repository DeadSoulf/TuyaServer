package org.tuyaserver.mobile;
import java.net.URI;
final class ServerAddress {
 /** Fresh login: use the existing authenticated Noise channel unless HTTPS is explicit.
  * Stored, already authenticated addresses are still normalized by normalize().
  * An address is a route, never a source of a trusted server key.
  */
 static String loginAddress(String input,String paired) {
  String raw=input.trim();
  String normalized=normalize(raw);
  if(raw.contains("://"))return normalized;
  URI requested=URI.create("https://"+raw);
  String name=requested.getHost().toLowerCase(java.util.Locale.ROOT);
  int port=requested.getPort();
  if(paired!=null){
   URI known=URI.create(normalize(paired));
   if("noise".equals(known.getScheme())&&name.equalsIgnoreCase(known.getHost())&&
      (port<0||port==8080||port==known.getPort()))return known.toString();
  }
  return normalize("noise://"+name+":"+(port<0||port==8080?8181:port));
 }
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
