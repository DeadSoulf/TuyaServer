package org.tuyaserver.mobile;

/** Wall-clock ranges use half-open intervals; gaps never masquerade as video. */
final class ArchiveRange {
 static int containing(long[] starts,long[] ends,long when){
  for(int i=0;i<starts.length;i++)if(starts[i]<=when&&when<ends[i])return i;
  return -1;
 }
 static int next(long[] starts,long when){for(int i=0;i<starts.length;i++)if(starts[i]>=when)return i;return -1;}
 static long position(long start,long end,float fraction){return start+(long)((end-start)*Math.max(0f,Math.min(1f,fraction)));}
 static boolean gap(long end,long next){return next>end+1;}
}
