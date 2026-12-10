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
  System.out.println("TileOrder PASS");
 }
}
