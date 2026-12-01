package org.tuyaserver.mobile;
import java.util.Arrays;
import javax.crypto.AEADBadTagException;
public final class PinCryptoTest{
 public static void main(String[] args)throws Exception{
  byte[] p="fixture password only".getBytes("UTF-8"),a=PinCrypto.seal("123456",p),b=PinCrypto.seal("123456",p);
  if(Arrays.equals(a,b)||!Arrays.equals(p,PinCrypto.open("123456",a)))throw new AssertionError();
  try{PinCrypto.open("654321",a);throw new AssertionError("wrong PIN accepted");}catch(AEADBadTagException expected){}
  a[a.length-1]^=1;try{PinCrypto.open("123456",a);throw new AssertionError("tampering accepted");}catch(AEADBadTagException expected){}
  if(PinCrypto.valid("12345")||PinCrypto.valid("1234567")||PinCrypto.valid("abcdef"))throw new AssertionError();
  System.out.println("PIN CRYPTO PASS: randomized encryption, round trip, wrong PIN and tamper rejected");
 }
}
