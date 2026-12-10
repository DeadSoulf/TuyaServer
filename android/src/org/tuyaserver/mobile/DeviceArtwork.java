package org.tuyaserver.mobile;
import android.content.Context;
import android.widget.ImageView;
import org.json.JSONArray;
import org.json.JSONObject;
import java.util.Locale;
final class DeviceArtwork{
 static String type(JSONObject d){
  if(d==null)return "generic";
  String kind=d.optString("kind").toLowerCase(Locale.ROOT),name=d.optString("name").toLowerCase(Locale.ROOT),model=d.optString("model").toUpperCase(Locale.ROOT);
  String category=d.optString("category").toLowerCase(Locale.ROOT);
  String exact=ArtworkProfile.match(kind,model,category);if(exact!=null)return exact;
  if(kind.equals("three_phase_meter")||model.equals("KWS-306WF"))return "threephase";
  if(kind.equals("smart_meter")||model.equals("TO-Q-SYS-JWT"))return "meter";
  if(kind.equals("metering_breaker")||model.equals("TO-Q-SY1-JWT"))return "breaker";
  if(kind.equals("gate_candidate")||kind.contains("garage")||model.equals("CKM-T")||name.contains("ворота")||name.contains("garage door"))return "garage";
  if(kind.contains("contact")||kind.contains("door")||kind.endsWith(".open"))return "door";
  if(kind.contains("climate")||kind.contains("temperature")||kind.contains("humidity")||kind.equals("wsdcg"))return "climate";
  if("esphome".equals(d.optString("transport"))){
   JSONArray readings=d.optJSONArray("metrics");
   if(readings!=null)for(int i=0;i<readings.length();i++){JSONObject m=readings.optJSONObject(i);if(m!=null&&TileTemperature.isTemperature("esphome",m.optString("id"),m.optString("dp"),m.optString("unit")))return "climate";}
  }
  if(kind.contains("camera")||name.contains("камера"))return "camera";
  if(kind.contains("speaker"))return "generic";
  if(kind.contains("gateway")||kind.contains("hub")||model.equals("CYGW-ZG1")||name.contains("шлюз")||name.equals("хаб"))return "gateway";
  if(kind.equals("relay")||kind.equals("kg")||kind.equals("wxkg")||kind.startsWith("scene")||kind.contains("switch")||d.opt("relay") instanceof Boolean)return "switch";
  return "generic";
 }
 static int resource(Context c,String type){
  int id=c.getResources().getIdentifier("device_"+type,"drawable",c.getPackageName());
  return id!=0?id:c.getResources().getIdentifier("device_generic","drawable",c.getPackageName());
 }
 static ImageView view(Context c,JSONObject d){
  ImageView v=new ImageView(c);v.setScaleType(ImageView.ScaleType.FIT_CENTER);
  int id=resource(c,type(d));
  v.setImageResource(id);v.setImportantForAccessibility(android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO);return v;
 }
}
