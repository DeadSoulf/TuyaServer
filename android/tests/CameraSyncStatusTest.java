package org.tuyaserver.mobile;

final class CameraSyncStatusTest {
 private static void check(boolean condition){if(!condition)throw new AssertionError();}
 public static void main(String[] args){
  check(CameraSyncStatus.from(true,false,false)==CameraSyncStatus.State.PENDING);
  check(CameraSyncStatus.from(false,true,false)==CameraSyncStatus.State.RESTART_REQUIRED);
  check(CameraSyncStatus.from(false,false,true)==CameraSyncStatus.State.RESTART_REQUESTED);
  check(CameraSyncStatus.from(false,false,false)==CameraSyncStatus.State.SYNCHRONIZED);
  check(CameraSyncStatus.from(true,null,null)==CameraSyncStatus.State.LEGACY_PENDING);
  check(CameraSyncStatus.from(null,true,null)==CameraSyncStatus.State.LEGACY_RESTART_REQUIRED);
  check(CameraSyncStatus.from(null,null,null)==CameraSyncStatus.State.UNKNOWN);
  check(CameraSyncStatus.from(false,null,true)==CameraSyncStatus.State.UNKNOWN);
  // A contradictory response must not hide an unfinished operation.
  check(CameraSyncStatus.from(true,true,true)==CameraSyncStatus.State.PENDING);
  check(CameraSyncStatus.from(false,true,true)==CameraSyncStatus.State.RESTART_REQUIRED);
  String id="cam_0123456789abcdef0123456789abcdef";
  check(CameraSyncStatus.retryable(id,1,true,false));
  check(CameraSyncStatus.retryable(id,1,false,true));
  check(!CameraSyncStatus.retryable(id,1,false,false));
  check(!CameraSyncStatus.retryable(id,1,true,null)); // old Core has no auto-restart contract
  check(!CameraSyncStatus.retryable(id,0,true,false));
  check(!CameraSyncStatus.retryable("cam_bad",1,true,false));
  check(!CameraSyncStatus.retryable(null,1,true,false));
  for(String p:new String[]{"/cameras","/cameras/archive","/cameras/apply","/cameras/restart-frigate"}){
   check(CameraSyncStatus.extendedMutationTimeout(p,true));
   check(!CameraSyncStatus.extendedMutationTimeout(p,false));
  }
  for(String p:new String[]{"/devices","/auth/login","/cameras/verify-streams","/cameras/discover","/cameras/ptz","/cameras?x=1",null})
   check(!CameraSyncStatus.extendedMutationTimeout(p,true));
  System.out.println("CameraSyncStatusTest PASS");
 }
}
