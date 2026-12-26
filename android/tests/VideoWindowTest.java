package org.tuyaserver.mobile;
public final class VideoWindowTest {
 static void check(boolean b){if(!b)throw new AssertionError();}
 public static void main(String[] args){
  VideoWindow w=new VideoWindow();byte[] a={3},b={5};
  w.begin(2);check(!w.offer(2,a));check(w.expect(2)&&w.take()==a&&a[0]==3);
  w.begin(3);check(w.expect(3)&&w.take()==null);check(w.offer(3,b)&&w.take()==b);
  w.begin(4);w.offer(4,b);w.clear();check(b[0]==0&&!w.expect(4));
  w.begin(5);check(!w.offer(4,a)&&a[0]==0);
  long[] ends={10,20,49};check(VideoWindow.find(ends,0)==0);
  check(VideoWindow.find(ends,10)==1&&VideoWindow.find(ends,30)==2);
  check(VideoWindow.find(ends,49)==-1&&VideoWindow.find(new long[0],1)==-1);
  long[] s={10,15,20,40}, e={20,17,30,50};
  check(VideoWindow.covers(s,e,10,30)&&VideoWindow.covers(s,e,18,29));
  check(!VideoWindow.covers(s,e,9,10)&&!VideoWindow.covers(s,e,29,41));
  check(!VideoWindow.covers(s,e,30,31)&&VideoWindow.covers(s,e,40,50));
  check(!VideoWindow.covers(s,e,41,41)&&!VideoWindow.covers(s,ends,10,12));
  System.out.println("Video window PASS");
 }
}
