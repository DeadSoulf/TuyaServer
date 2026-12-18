package org.tuyaserver.mobile;
public final class RefreshSwipeTest {
 private static void check(boolean b){if(!b)throw new AssertionError();}
 private static void start(RefreshSwipe s,boolean eligible){s.begin(100,300,120,8,eligible);}
 public static void main(String[] args){
  RefreshSwipe s=new RefreshSwipe();
  check(!s.tracking()&&!s.finish());
  start(s,true);s.move(102,297);check(!s.consuming()&&!s.finish()); // tap
  start(s,true);s.move(100,290);check(s.consuming());s.move(100,181);check(!s.finish()); // short
  start(s,true);s.move(100,180);check(s.consuming()&&s.finish()&&!s.finish()); // exact boundary, one action
  start(s,true);s.move(130,150);check(s.finish()); // primarily vertical
  start(s,true);s.move(200,170);check(s.consuming()&&!s.finish()); // diagonal
  start(s,true);s.move(130,299);s.move(100,100);check(!s.finish()); // initially sideways
  start(s,true);s.move(100,320);s.move(100,100);check(!s.finish()); // initially down
  start(s,true);s.move(100,100);s.move(100,290);check(s.consuming()&&!s.finish()); // returned below threshold
  start(s,true);s.move(100,100);s.invalidate();check(s.consuming()&&!s.finish()); // multitouch or screen changes
  start(s,true);s.invalidate();check(s.consuming());s.move(100,100);check(!s.finish());
  start(s,true);s.move(100,100);s.reset();check(!s.tracking()&&!s.finish()); // cancel/pause
  start(s,false);s.move(100,100);check(s.consuming()&&!s.finish()); // busy at down
  System.out.println("RefreshSwipeTest PASS");
 }
}
