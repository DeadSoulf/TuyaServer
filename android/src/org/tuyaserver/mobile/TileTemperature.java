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
 static String display(boolean fresh,Object value){
  if(!fresh||!(value instanceof Number)||!Double.isFinite(((Number)value).doubleValue()))return "— °C";
  NumberFormat f=NumberFormat.getNumberInstance(new Locale("ru"));
  f.setGroupingUsed(false);f.setMaximumFractionDigits(2);
  return f.format(value)+" °C";
 }
}
