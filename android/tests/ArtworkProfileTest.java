package org.tuyaserver.mobile;
public final class ArtworkProfileTest{
 public static void main(String[] args){
  String[][] cases={{"YG500A_SDK","smoke"},{"WATER SENSOR","water"},{"Switch of scene-2Key","scene2"},{"Switch of scene 3key","scene3"},{"1-Gang Touch Switch","wall_switch"},{"Temperature and humidity sensor","climate"},{"KWS-306WF","threephase"},{"TO-Q-SYS-JWT","meter"},{"TO-Q-SY1-JWT","breaker"},{"CKM-T","garage"},{"CYGW-ZG1","gateway"}};
  for(String[] c:cases)if(!c[1].equals(ArtworkProfile.match("climate",c[0],"")))throw new AssertionError(c[0]);
  if(!"smoke".equals(ArtworkProfile.match("climate","","ywbj")))throw new AssertionError("smoke category");
  if(!"water".equals(ArtworkProfile.match("climate","","sj")))throw new AssertionError("water category");
  if(ArtworkProfile.match("unknown","unknown","")!=null)throw new AssertionError("unknown");
  System.out.println("ARTWORK PROFILE PASS: all 11 registered models");
 }
}
