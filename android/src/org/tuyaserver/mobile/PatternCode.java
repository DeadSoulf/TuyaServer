package org.tuyaserver.mobile;
/** Android-style 3x3 sequence with automatic inclusion of skipped midpoints. */
final class PatternCode{
 private final StringBuilder nodes=new StringBuilder();
 void reset(){nodes.setLength(0);}
 String value(){return nodes.toString();}
 void add(int n){
  if(n<0||n>8||nodes.indexOf(String.valueOf(n))>=0)return;
  if(nodes.length()>0){
   int p=nodes.charAt(nodes.length()-1)-'0';
   int x=p%3+n%3,y=p/3+n/3;
   if(x%2==0&&y%2==0){int mid=y/2*3+x/2;if(mid!=p&&mid!=n&&nodes.indexOf(String.valueOf(mid))<0)nodes.append(mid);}
  }nodes.append(n);
 }
 static boolean valid(String p){
  if(p==null||!p.matches("[0-8]{5,9}"))return false;
  PatternCode code=new PatternCode();for(int i=0;i<p.length();i++)code.add(p.charAt(i)-'0');
  return p.equals(code.value());
 }
}
