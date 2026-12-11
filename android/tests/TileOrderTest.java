package org.tuyaserver.mobile;

import java.util.Arrays;
import java.util.List;

public final class TileOrderTest {
 static List<String> ids(String... values){return Arrays.asList(values);}
 static void equal(List<String> actual,List<String> expected){if(!actual.equals(expected))throw new AssertionError(actual+" != "+expected);}
 public static void main(String[] args){
  List<String> all=ids("a","b","c","d","e");
  equal(TileOrder.merge(ids("b","a","b",""),ids("a","b","c")),ids("b","a","c"));
  equal(TileOrder.visible(all,ids("e","c","a")),ids("a","c","e"));
  equal(TileOrder.move(all,all,"a","d"),ids("b","c","d","a","e"));
  equal(TileOrder.move(all,all,"d","a"),ids("d","a","b","c","e"));
  equal(TileOrder.move(all,ids("a","c","e"),"a","e"),ids("c","b","e","d","a"));
  equal(TileOrder.move(all,ids("a","c","e"),"b","e"),all);
  equal(TileOrder.move(all,ids("a","c","e"),"a","a"),all);
  equal(TileOrder.visible(ids("old","b","a"),ids("a","b","new")),ids("b","a","new"));
  equal(TileOrder.sharedOrder(ids("wifi:a","esphome:x","zigbee:h/n","yandex:b")),ids("wifi:a","zigbee:h/n","yandex:b"));
  equal(TileOrder.combineRemote(ids("wifi:a","esphome:x","wifi:b"),ids("wifi:a","wifi:b","esphome:x"),ids("wifi:b","wifi:a")),ids("wifi:b","esphome:x","wifi:a"));
  equal(TileOrder.combineRemote(ids("wifi:b","wifi:a"),ids("wifi:a","wifi:b"),ids()),ids("wifi:a","wifi:b"));
  // Move across several rows in a filtered grid; invisible slots must not change.
  List<String> mixed=ids("wifi:a","zigbee:h/n","esphome:x","wifi:b","yandex:c");
  equal(TileOrder.move(mixed,ids("wifi:a","esphome:x","yandex:c"),"wifi:a","yandex:c"),ids("esphome:x","zigbee:h/n","yandex:c","wifi:b","wifi:a"));
  equal(TileOrder.move(mixed,ids("wifi:a","esphome:x","yandex:c"),"yandex:c","wifi:a"),ids("yandex:c","zigbee:h/n","wifi:a","wifi:b","esphome:x"));
  equal(TileOrder.move(mixed,ids("wifi:a","esphome:x"),"wifi:a","missing"),mixed);
  equal(TileOrder.move(mixed,ids("wifi:a","esphome:x"),"wifi:a","wifi:a"),mixed);
  System.out.println("TileOrder PASS");
 }
}
