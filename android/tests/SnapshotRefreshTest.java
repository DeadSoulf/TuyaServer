package org.tuyaserver.mobile;

public final class SnapshotRefreshTest {
 static void check(boolean condition){if(!condition)throw new AssertionError();}
 public static void main(String[] args){
  SnapshotRefresh r=new SnapshotRefresh();
  check(r.begin()&&!r.begin()&&r.loading());
  check(r.complete(true,200)==0&&!r.loading());
  r.setAutomatic(true);
  check(r.begin()&&r.complete(true,200)==3000);
  check(r.begin()&&r.complete(false,429)==6000);
  check(r.begin()&&r.complete(false,502)==12000);
  check(r.begin()&&r.complete(true,200)==3000);
  for(int i=0;i<3;i++)check(r.begin()&&(r.complete(false,0)>0)==(i<2));
  check(!r.automatic());
  for(int code:new int[]{401,403,404}){
   r.setAutomatic(true);
   check(r.begin()&&r.complete(false,code)==0&&!r.automatic());
  }
  r.setAutomatic(true);
  check(r.begin());
  r.setAutomatic(false);
  check(r.complete(true,200)==0);
  r.setAutomatic(true);
  check(r.begin());
  r.close();
  r.setAutomatic(true);
  check(!r.automatic()&&!r.loading()&&r.complete(true,200)==0&&!r.begin());
 }
}
