package org.tuyaserver.mobile;
public final class BiometricAttemptTest {
 public static void main(String[] args){
  BiometricAttempt gate=new BiometricAttempt();int[] count={0};Runnable finish=()->count[0]++;
  gate.begin(1,1);gate.complete(1,1,false,finish);if(count[0]!=0)throw new AssertionError("ran while paused");
  gate.complete(1,1,false,finish);gate.resume(1,1);gate.resume(1,1);if(count[0]!=1)throw new AssertionError("duplicate or lost result");
  gate.begin(1,2);gate.complete(1,2,false,finish);gate.cancel();gate.resume(1,2);if(count[0]!=1)throw new AssertionError("result survived stop");
  gate.begin(2,3);gate.complete(1,2,true,finish);if(count[0]!=1)throw new AssertionError("stale callback");
  gate.complete(2,3,true,finish);gate.complete(2,3,true,finish);if(count[0]!=2)throw new AssertionError("immediate result");
  System.out.println("BiometricAttempt PASS");
 }
}
