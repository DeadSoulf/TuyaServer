package org.tuyaserver.mobile;

/** In-memory cursor for one authenticated retained-history stream. */
final class EventReplayCursor {
 long next, count;
 boolean gap;

 EventReplayCursor copy(){
  EventReplayCursor c=new EventReplayCursor();
  c.next=next;c.count=count;c.gap=gap;
  return c;
 }

 boolean accept(long end,long high,boolean more,boolean lost,boolean reset,long[] ids){
  if(end<0||high<end||ids==null||ids.length>50)return false;
  if(reset){
   if(next<=high||end!=0||ids.length!=0)return false;
   next=0;count=0;gap=true;
   return true;
  }
  if(end<next||end>high||(!more&&end!=high))return false;
  long last=next;
  boolean missing=lost;
  for(long id:ids){
   if(id<=last||id>end)return false;
   if(id-last>1)missing=true;
   last=id;
  }
  if(more&&(end!=last||end<=next||end>=high))return false;
  if(end>last)missing=true;
  next=end;
  count=count>Long.MAX_VALUE-ids.length?Long.MAX_VALUE:count+ids.length;
  gap|=missing;
  return true;
 }
}
