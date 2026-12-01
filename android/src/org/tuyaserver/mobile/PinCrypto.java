package org.tuyaserver.mobile;
import java.nio.charset.StandardCharsets;
import java.security.SecureRandom;
import java.util.Arrays;
import javax.crypto.*;
import javax.crypto.spec.*;
/** PIN envelope. Outer device-bound Keystore encryption is in LoginVault. */
final class PinCrypto {
 static final int ITERATIONS=600000;
 static final byte[] AAD="TuyaServer local login v1".getBytes(StandardCharsets.UTF_8);
 static final int MIN_LENGTH=4,MAX_LENGTH=8,LEGACY_LENGTH=6;
 static boolean valid(String pin){return pin!=null&&pin.matches("[0-9]{4,8}");}
 static int pinLength(int stored){return stored>=MIN_LENGTH&&stored<=MAX_LENGTH?stored:LEGACY_LENGTH;}
 static boolean complete(String pin,int length){return valid(pin)&&pin.length()==pinLength(length);}
 static byte[] random(int n){byte[] b=new byte[n];new SecureRandom().nextBytes(b);return b;}
 // PBKDF2-HMAC-SHA256 implemented with standard Mac for Android API 24/25.
 static byte[] key(String pin,byte[] salt)throws Exception{
  if(!(valid(pin)||pin!=null&&pin.startsWith("pattern:")&&PatternCode.valid(pin.substring(8)))||salt.length!=16)throw new IllegalArgumentException("PIN");
  Mac mac=Mac.getInstance("HmacSHA256");mac.init(new SecretKeySpec(pin.getBytes(StandardCharsets.US_ASCII),"HmacSHA256"));
  byte[] block=Arrays.copyOf(salt,20);block[19]=1;
  byte[] u=mac.doFinal(block),out=u.clone();
  for(int i=1;i<ITERATIONS;i++){byte[] next=mac.doFinal(u);Arrays.fill(u,(byte)0);u=next;for(int j=0;j<out.length;j++)out[j]^=u[j];}
  Arrays.fill(u,(byte)0);return out;
 }
 static byte[] seal(String pin,byte[] plain)throws Exception{
  if(plain.length<1||plain.length>4096)throw new IllegalArgumentException();
  byte[] salt=random(16),iv=random(12),key=key(pin,salt);
  try{
   Cipher c=Cipher.getInstance("AES/GCM/NoPadding");c.init(Cipher.ENCRYPT_MODE,new SecretKeySpec(key,"AES"),new GCMParameterSpec(128,iv));c.updateAAD(AAD);
   byte[] encrypted=c.doFinal(plain),result=new byte[28+encrypted.length];
   System.arraycopy(salt,0,result,0,16);System.arraycopy(iv,0,result,16,12);System.arraycopy(encrypted,0,result,28,encrypted.length);return result;
  }finally{Arrays.fill(key,(byte)0);}
 }
 static byte[] open(String pin,byte[] blob)throws Exception{
  if(blob.length<45||blob.length>4140)throw new IllegalArgumentException();
  byte[] key=key(pin,Arrays.copyOfRange(blob,0,16));
  try{Cipher c=Cipher.getInstance("AES/GCM/NoPadding");c.init(Cipher.DECRYPT_MODE,new SecretKeySpec(key,"AES"),new GCMParameterSpec(128,Arrays.copyOfRange(blob,16,28)));c.updateAAD(AAD);return c.doFinal(blob,28,blob.length-28);}
  finally{Arrays.fill(key,(byte)0);}
 }
}
