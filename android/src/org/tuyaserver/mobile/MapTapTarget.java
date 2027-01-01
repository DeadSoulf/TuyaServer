package org.tuyaserver.mobile;

import java.util.List;

/** Pick the closest visible marker in screen space, independent of map zoom. */
final class MapTapTarget {
 static final class Marker {
  final int index;
  final boolean camera;
  final float x,y;
  Marker(int index,boolean camera,float x,float y){this.index=index;this.camera=camera;this.x=x;this.y=y;}
 }
 static int nearest(List<Marker> markers,float x,float y,float ox,float oy,float scale,float density,boolean camerasOnly){
  if(!Float.isFinite(x)||!Float.isFinite(y)||!Float.isFinite(ox)||!Float.isFinite(oy)||!Float.isFinite(scale)||scale<=0||!Float.isFinite(density)||density<=0)return -1;
  double radius=Math.max(16*scale,24*density),best=Double.POSITIVE_INFINITY;
  Marker target=null;
  for(Marker m:markers){
   if(m==null||camerasOnly&&!m.camera||!Float.isFinite(m.x)||!Float.isFinite(m.y))continue;
   double d=Math.hypot(x-ox-m.x*scale,y-oy-m.y*scale);
   if(d<=radius&&(d<best||d==best&&(target==null||m.camera&&!target.camera||m.camera==target.camera))){
    target=m;best=d;
   }
  }
  return target==null?-1:target.index;
 }
 private MapTapTarget(){}
}
