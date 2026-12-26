package org.tuyaserver.mobile;

public final class EventReplayCursorTest {
 static void check(boolean ok){if(!ok)throw new AssertionError();}
 public static void main(String[] args){
  EventReplayCursor a=new EventReplayCursor(),b=new EventReplayCursor();
  check(a.accept(2,5,true,false,false,new long[]{1,2}));
  check(a.next==2&&a.count==2&&!a.gap&&b.next==0);
  check(!a.accept(2,5,true,false,false,new long[]{}));
  check(!a.accept(4,5,true,false,false,new long[]{2,4}));
  check(!a.accept(5,5,false,false,false,new long[]{4,3}));
  check(!a.accept(1,5,true,false,false,new long[]{1}));
  check(a.next==2&&a.count==2);
  check(a.accept(5,5,false,false,false,new long[]{4,5}));
  check(a.next==5&&a.count==4&&a.gap);
  check(a.accept(5,5,false,false,false,new long[]{}));
  check(a.count==4);
  check(!a.accept(0,6,true,false,true,new long[]{}));
  check(a.accept(0,2,true,false,true,new long[]{}));
  check(a.next==0&&a.count==0&&a.gap);
  check(a.accept(2,2,false,false,false,new long[]{1,2}));
  check(a.count==2);
  check(b.accept(10,10,false,true,false,new long[]{}));
  check(b.next==10&&b.count==0&&b.gap);
  check(!b.accept(100,100,false,false,false,new long[51]));
  check(b.next==10);
  // Rejected pages must not advance the cursor or lose previously detected gaps.
  check(!b.accept(15,20,false,false,false,new long[]{11,15}));
  check(!b.accept(12,20,true,false,false,new long[]{11,13}));
  check(!b.accept(0,9,false,false,true,new long[]{1}));
  check(b.next==10&&b.count==0&&b.gap);
  // The server can report a deleted table as reset with no further pages.
  check(b.accept(0,0,false,false,true,new long[]{}));
  check(b.next==0&&b.count==0&&b.gap);
  check(b.accept(1,1,false,false,false,new long[]{1}));
  check(b.next==1&&b.count==1&&b.gap);
  EventReplayCursor staged=b.copy();
  check(staged.accept(2,2,false,false,false,new long[]{2}));
  check(staged.gap&&staged.count==2&&b.next==1&&b.count==1);
  System.out.println("EventReplayCursor PASS");
 }
}
