package org.tuyaserver.mobile;
import java.util.Arrays;
import javax.crypto.AEADBadTagException;
public final class PatternCodeTest{
 public static void main(String[] args)throws Exception{
  PatternCode p=new PatternCode();p.add(0);p.add(2);p.add(8);p.add(6);p.add(0);
  if(!p.value().equals("0125876")||!PatternCode.valid(p.value())||PatternCode.valid("0286")||PatternCode.valid("01221"))throw new AssertionError("pattern rules");
  byte[] data="fixture".getBytes("UTF-8"),blob=PinCrypto.seal("pattern:"+p.value(),data);
  if(!Arrays.equals(data,PinCrypto.open("pattern:"+p.value(),blob)))throw new AssertionError("roundtrip");
  try{PinCrypto.open("012587",blob);throw new AssertionError("PIN crossover");}catch(AEADBadTagException expected){}
  try{PinCrypto.open("pattern:01258",blob);throw new AssertionError("wrong pattern");}catch(AEADBadTagException expected){}
  System.out.println("PATTERN PASS: midpoint, unique nodes, minimum length, encryption and separation from PIN");
 }
}
