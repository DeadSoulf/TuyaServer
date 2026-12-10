package org.tuyaserver.mobile;

import java.util.ArrayList;
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;

/** Stable device order; a move in a filtered grid only rearranges its visible slots. */
final class TileOrder {
 static List<String> merge(List<String> saved,List<String> current){
  LinkedHashSet<String> result=new LinkedHashSet<>();
  for(String id:saved)if(id!=null&&!id.isEmpty())result.add(id);
  for(String id:current)if(id!=null&&!id.isEmpty())result.add(id);
  return new ArrayList<>(result);
 }
 static List<String> visible(List<String> global,List<String> current){
  Set<String> ids=new HashSet<>(current);List<String> result=new ArrayList<>();
  for(String id:merge(global,current))if(ids.contains(id))result.add(id);
  return result;
 }
 static List<String> move(List<String> global,List<String> shown,String source,String target){
  List<String> all=merge(global,shown);
  List<String> ordered=visible(all,shown);
  int from=ordered.indexOf(source),to=ordered.indexOf(target);
  if(from<0||to<0||from==to)return all;
  ordered.remove(from);ordered.add(to,source);
  Set<String> visible=new HashSet<>(shown);int next=0;
  for(int i=0;i<all.size();i++)if(visible.contains(all.get(i)))all.set(i,ordered.get(next++));
  return all;
 }
}
