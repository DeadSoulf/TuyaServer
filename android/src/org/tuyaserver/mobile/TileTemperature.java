package org.tuyaserver.mobile;

import java.text.NumberFormat;
import java.util.Locale;

/** Only actual Celsius measurements; no inference from battery or setpoint. */
final class TileTemperature {
 static boolean isTemperature(String transport,String id,String dp,String unit){
  if(!("°C".equals(unit)||"℃".equals(unit)||"C".equals(unit)))return false;
  if("yandex".equals(transport))return "temperature".equals(id);
  if("zigbee".equals(transport))return "103".equals(dp)||"103".equals(id)||"temperature".equals(id);
  return true; // ESPHome keys are opaque; the reported Celsius unit identifies the measurement.
 }
 static boolean isActualTemperature(String transport,String id,String dp,String unit,String kind,String deviceClass){
  if(!isTemperature(transport,id,dp,unit))return false;
  // Metadata is available on Core >=1.1.22. A number/setpoint is not a sensor.
  if("esphome".equals(transport)&&(!kind.isEmpty()||!deviceClass.isEmpty()))
   return "sensor".equals(kind)&&"temperature".equals(deviceClass);
  return true;
 }
 static boolean measurementFresh(boolean deviceFresh,String transport,Object age){
  if(!deviceFresh)return false;
  if(!"yandex".equals(transport))return true;
  // Provider sample age is independent of the time the cloud cache was downloaded.
  if(!(age instanceof Number))return false;
  double seconds=((Number)age).doubleValue();
  return Double.isFinite(seconds)&&seconds>=0&&seconds<=1800;
 }
 static String display(boolean fresh,Object value){
  if(!fresh||!(value instanceof Number)||!Double.isFinite(((Number)value).doubleValue()))return "— °C";
  NumberFormat f=NumberFormat.getNumberInstance(new Locale("ru"));
  f.setGroupingUsed(false);f.setMaximumFractionDigits(2);
  return f.format(value)+" °C";
 }
}
