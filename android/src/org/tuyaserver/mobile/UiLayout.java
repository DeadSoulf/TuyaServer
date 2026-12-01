package org.tuyaserver.mobile;
final class UiLayout {
 static int columns(int widthDp,float fontScale){
  if(widthDp<360||!Float.isFinite(fontScale)||fontScale>=1.30f)return 1;
  if(widthDp>=1000)return 4;
  if(widthDp>=720)return 3;
  return 2;
 }
}
