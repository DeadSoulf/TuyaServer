package org.tuyaserver.mobile;
public final class ArchiveRangeTest {
 private static void check(boolean b){if(!b)throw new AssertionError();}
 public static void main(String[] args){
  long[] s={10,30,40},e={20,40,50};
  check(ArchiveRange.containing(s,e,10)==0);
  check(ArchiveRange.containing(s,e,20)==-1);
  check(ArchiveRange.containing(s,e,40)==2);
  check(ArchiveRange.next(s,21)==1);
  check(ArchiveRange.next(s,51)==-1);
  check(ArchiveRange.containing(new long[0],new long[0],10)==-1);
  check(ArchiveRange.position(0,86400,.5f)==43200);
  check(ArchiveRange.position(0,86400,2f)==86400);
  check(ArchiveRange.gap(20,30));check(!ArchiveRange.gap(40,40));
  System.out.println("ArchiveRangeTest PASS");
 }
}
