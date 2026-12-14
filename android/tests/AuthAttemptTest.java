package org.tuyaserver.mobile;
public final class AuthAttemptTest {
 private static void check(boolean b){if(!b)throw new AssertionError();}
 public static void main(String[] args){
  check(AuthAttempt.discardSaved(true,AuthAttempt.LOGIN,401));
  check(!AuthAttempt.discardSaved(true,AuthAttempt.SESSION,401));
  check(!AuthAttempt.discardSaved(true,AuthAttempt.HEALTH,401));
  check(!AuthAttempt.discardSaved(false,AuthAttempt.LOGIN,401));
  check(!AuthAttempt.discardSaved(true,AuthAttempt.LOGIN,503));
  check(AuthAttempt.retryHealth(new java.net.ConnectException()));
  check(AuthAttempt.retryHealth(new java.io.EOFException()));
  check(!AuthAttempt.retryHealth(new java.net.UnknownHostException()));
  check(!AuthAttempt.retryHealth(new javax.net.ssl.SSLException("fixture")));
  System.out.println("AuthAttemptTest PASS");
 }
}
