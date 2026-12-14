package org.tuyaserver.mobile;
public final class LivePolicyTest{
 private static void check(boolean b){if(!b)throw new AssertionError();}
 public static void main(String[] args){
  LivePolicy p=new LivePolicy(false,true,true);
  check(!p.sub()&&!p.hevc());check(p.failed()==500);check(!p.sub()&&p.hevc());p.failed();check(p.sub()&&!p.hevc());
  p.failed();check(p.sub()&&p.hevc());p.failed();check(!p.sub());
  for(int i=0;i<30;i++)check(p.failed()<=15000);
  p.reset();check(!p.sub()&&!p.hevc());
  LivePolicy grid=new LivePolicy(true,true,false);check(grid.sub());grid.failed();check(!grid.sub());grid.failed();check(grid.sub());check(!grid.hevc());
  LivePolicy one=new LivePolicy(true,false,false);check(!one.sub());one.failed();check(!one.sub());
  check(LivePolicy.visible(50,100)&&!LivePolicy.visible(49,100)&&!LivePolicy.visible(0,0));
  System.out.println("LivePolicyTest PASS");
 }
}
