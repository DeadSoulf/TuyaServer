package org.tuyaserver.mobile;
import android.content.Context;
import android.widget.ImageView;
import org.json.JSONObject;
import java.util.Locale;
final class DeviceArtwork{
 static String type(JSONObject d){
  String kind=d.optString("kind").toLowerCase(Locale.ROOT),name=d.optString("name").toLowerCase(Locale.ROOT);
  if(kind.equals("three_phase_meter"))return "threephase";
  if(kind.equals("smart_meter"))return "meter";
  if(kind.equals("metering_breaker"))return "breaker";
  if(name.contains("ворота")||name.contains("garage door"))return "garage";
  if(kind.contains("contact")||kind.contains("door"))return "door";
  if(kind.contains("climate")||kind.contains("temperature")||kind.contains("humidity"))return "climate";
  if(kind.contains("camera")||name.contains("камера"))return "camera";
  if(kind.contains("smart_speaker"))return "gateway";
  if(kind.contains("gateway")||kind.contains("hub")||name.contains("шлюз")||name.equals("хаб"))return "gateway";
  if(d.opt("relay") instanceof Boolean)return "switch";
  return "generic";
 }
 static ImageView view(Context c,JSONObject d){
  ImageView v=new ImageView(c);v.setScaleType(ImageView.ScaleType.FIT_CENTER);
  int id=c.getResources().getIdentifier("device_"+type(d),"drawable",c.getPackageName());
  if(id==0)id=c.getResources().getIdentifier("device_generic","drawable",c.getPackageName());
  v.setImageResource(id);v.setImportantForAccessibility(android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO);return v;
 }
}
