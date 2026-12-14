package org.tuyaserver.mobile;
/** Only an explicit credential rejection invalidates saved login. */
final class AuthAttempt {
 static final int HEALTH=0, LOGIN=1, SESSION=2;
 static boolean discardSaved(boolean saved,int phase,int code){return saved&&phase==LOGIN&&code==401;}
 static boolean retryHealth(Exception e){
  return e instanceof java.net.ConnectException||e instanceof java.io.EOFException||
    (e instanceof java.net.SocketException&&!(e instanceof java.net.NoRouteToHostException));
 }
 static String label(int phase){return phase==LOGIN?"Авторизация":phase==SESSION?"Проверка сессии":"Подключение";}
}
