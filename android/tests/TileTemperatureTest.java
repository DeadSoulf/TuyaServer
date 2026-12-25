package org.tuyaserver.mobile;

public final class TileTemperatureTest {
 static void check(boolean v){if(!v)throw new AssertionError();}
 public static void main(String[] args){
  check(TileTemperature.isTemperature("zigbee","","103","°C"));
  check(!TileTemperature.isTemperature("zigbee","","101","%"));
  check(TileTemperature.isTemperature("yandex","temperature","","°C"));
  check(!TileTemperature.isTemperature("yandex","battery_level","","%"));
  check(!TileTemperature.isTemperature("yandex","humidity","","°C"));
  check(TileTemperature.isTemperature("esphome","123","","°C"));
  check(!TileTemperature.isTemperature("esphome","123","","°F"));
  check(TileTemperature.display(true,-5.25).equals("-5,25 °C"));
  check(TileTemperature.display(true,0).equals("0 °C"));
  check(TileTemperature.display(true,23.5).equals("23,5 °C"));
  check(TileTemperature.display(false,23.5).equals("— °C"));
  check(TileTemperature.display(true,null).equals("— °C"));
  check(TileTemperature.display(true,Double.NaN).equals("— °C"));
  check(TileTemperature.display(true,"23").equals("— °C"));
  check(TileTemperature.isActualTemperature("esphome","123","","°C","sensor","temperature"));
  check(!TileTemperature.isActualTemperature("esphome","123","","°C","number","temperature"));
  check(!TileTemperature.isActualTemperature("esphome","123","","°C","sensor","humidity"));
  check(TileTemperature.measurementFresh(true,"yandex",1800));
  check(!TileTemperature.measurementFresh(true,"yandex",1801));
  check(!TileTemperature.measurementFresh(true,"yandex",null));
  check(!TileTemperature.measurementFresh(true,"yandex",-1));
  check(!TileTemperature.measurementFresh(false,"zigbee",0));
  check(TileTemperature.measurementFresh(true,"zigbee",null));
  check(!TileTemperature.measurementFresh(true,"yandex",Double.NaN));
  check(!TileTemperature.measurementFresh(true,"yandex",Double.POSITIVE_INFINITY));
  check(!TileTemperature.measurementFresh(true,"yandex",1800.01));
  check(!TileTemperature.measurementFresh(true,"yandex","0"));
  check(!TileTemperature.measurementFresh(false,"yandex",0));
  check(TileTemperature.measurementFresh(true,"yandex",0));
  System.out.println("TileTemperature PASS");
 }
}
