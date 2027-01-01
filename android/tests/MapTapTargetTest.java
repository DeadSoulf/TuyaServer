package org.tuyaserver.mobile;
import java.util.Arrays;
final class MapTapTargetTest {
 static void check(boolean value){if(!value)throw new AssertionError();}
 public static void main(String[] args){
  MapTapTarget.Marker a=new MapTapTarget.Marker(0,true,100,50);
  MapTapTarget.Marker b=new MapTapTarget.Marker(1,false,120,50);
  MapTapTarget.Marker c=new MapTapTarget.Marker(2,false,100,50);
  check(MapTapTarget.nearest(Arrays.asList(a,b),111,58,10,8,1,1,false)==0);
  check(MapTapTarget.nearest(Arrays.asList(a,b),130,58,10,8,1,1,false)==1);
  check(MapTapTarget.nearest(Arrays.asList(a,c),110,58,10,8,1,1,false)==0);
  check(MapTapTarget.nearest(Arrays.asList(a,b),130,58,10,8,1,1,true)==0);
  check(MapTapTarget.nearest(Arrays.asList(a),72,20,0,0,.25f,2,false)==0);
  check(MapTapTarget.nearest(Arrays.asList(a),300,300,0,0,1,1,false)==-1);
  check(MapTapTarget.nearest(Arrays.asList(a),100,50,0,0,0,1,false)==-1);
  System.out.println("MAP TAP TARGET PASS: nearest marker, camera overlap, edit mode, magnification, outside and invalid transform");
 }
}
