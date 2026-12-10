package org.tuyaserver.mobile;
import java.util.Locale;
/** Identity first: a stale climate reading or a relay bit must not change artwork. */
final class ArtworkProfile{
 static String match(String kind,String model,String category){
  String k=kind.toLowerCase(Locale.ROOT),m=model.trim().toUpperCase(Locale.ROOT),c=category.toLowerCase(Locale.ROOT);
  switch(m){
   case "YG500A_SDK":return "smoke";
   case "WATER SENSOR":return "water";
   case "SWITCH OF SCENE-2KEY":return "scene2";
   case "SWITCH OF SCENE 3KEY":return "scene3";
   case "1-GANG TOUCH SWITCH":return "wall_switch";
   case "TEMPERATURE AND HUMIDITY SENSOR":return "climate";
   case "KWS-306WF":return "threephase";
   case "TO-Q-SYS-JWT":return "meter";
   case "TO-Q-SY1-JWT":return "breaker";
   case "CKM-T":return "garage";
   case "CYGW-ZG1":return "gateway";
  }
  if(c.equals("ywbj")||k.equals("smoke"))return "smoke";
  if(c.equals("sj")||k.equals("water")||k.equals("leak"))return "water";
  if(k.equals("scene2"))return "scene2";
  if(k.equals("scene3"))return "scene3";
  return null;
 }
}
