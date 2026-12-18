package org.tuyaserver.mobile;

/** One single-finger upward swipe from the app navigation, at most one action. */
final class RefreshSwipe {
 private float x,y,dx,up,minimum,slop;
 private boolean tracking,consuming,eligible;
 void begin(float x,float y,float minimum,float slop,boolean eligible){
  reset();this.x=x;this.y=y;this.minimum=minimum;this.slop=slop;this.eligible=eligible;tracking=true;
 }
 boolean tracking(){return tracking;}
 boolean consuming(){return consuming;}
 void move(float x,float y){
  if(!tracking)return;
  dx=x-this.x;up=this.y-y;
  if(!consuming&&Math.hypot(dx,up)>=slop){
   consuming=true;
   // A clearly sideways or downward initial drag is not an upward swipe.
   if(up<=0||Math.abs(dx)>up)eligible=false;
  }
 }
 void invalidate(){if(tracking){consuming=true;eligible=false;}}
 boolean finish(){
  boolean fire=tracking&&consuming&&eligible&&up>=minimum&&up>=1.5f*Math.abs(dx);
  reset();return fire;
 }
 void reset(){tracking=consuming=eligible=false;dx=up=0;}
}
