package org.tuyaserver.mobile;
import java.util.Arrays;
import javax.crypto.AEADBadTagException;
public final class PinCryptoTest{
 public static void main(String[] args)throws Exception{
  byte[] p="fixture password only".getBytes("UTF-8"),a=PinCrypto.seal("123456",p),b=PinCrypto.seal("123456",p);
  if(Arrays.equals(a,b)||!Arrays.equals(p,PinCrypto.open("123456",a)))throw new AssertionError();
  try{PinCrypto.open("654321",a);throw new AssertionError("wrong PIN accepted");}catch(AEADBadTagException expected){}
  a[a.length-1]^=1;try{PinCrypto.open("123456",a);throw new AssertionError("tampering accepted");}catch(AEADBadTagException expected){}
  for(String pin:new String[]{"0123","12345","123456","1234567","12345678"}){if(!PinCrypto.valid(pin)||!PinCrypto.complete(pin,pin.length()))throw new AssertionError("valid length");}
  for(String pin:new String[]{"123","123456789","abcdef","12a4","１２３４"})if(PinCrypto.valid(pin))throw new AssertionError("invalid PIN");
  if(PinCrypto.complete("1234",6)||PinCrypto.complete("123456",4)||PinCrypto.pinLength(0)!=6||PinCrypto.pinLength(4)!=4)throw new AssertionError("length/migration");
  byte[] four=PinCrypto.seal("0123",p);if(!Arrays.equals(p,PinCrypto.open("0123",four)))throw new AssertionError("four digit round trip");
  try{PinCrypto.open("0124",four);throw new AssertionError("wrong short PIN accepted");}catch(AEADBadTagException expected){}
  System.out.println("PIN CRYPTO PASS: randomized encryption, round trip, wrong PIN and tamper rejected");
 }
}
