package org.tuyaserver.mobile;

import android.app.AlertDialog;
import android.graphics.Bitmap;
import android.view.Gravity;
import android.view.TextureView;
import android.view.WindowManager;
import android.widget.*;

/** Focused live view uses the same controller and recovery policy as the grid. */
final class LiveCameraDialog {
 private final MainActivity a;
 private final AlertDialog dialog;
 private final GridStream stream;
 private boolean closed,playing=true,sub;
 LiveCameraDialog(MainActivity a,String id,String name,boolean sub,boolean hasSub,Bitmap seed){
  this.a=a;this.sub=sub;
  LinearLayout panel=a.vertical();panel.setPadding(a.dp(8),a.dp(8),a.dp(8),a.dp(8));
  FrameLayout frame=new FrameLayout(a);android.graphics.drawable.GradientDrawable rounded=new android.graphics.drawable.GradientDrawable();rounded.setColor(0xff000000);rounded.setCornerRadius(a.dp(16));frame.setBackground(rounded);frame.setClipToOutline(true);
  TextureView video=new TextureView(a);frame.addView(video,new FrameLayout.LayoutParams(-1,-1));
  ImageView cover=new ImageView(a);cover.setScaleType(ImageView.ScaleType.FIT_CENTER);cover.setBackgroundColor(0xff000000);frame.addView(cover,new FrameLayout.LayoutParams(-1,-1));
  TextView info=a.text("Подключение…",14,MainActivity.TEXT);info.setBackgroundColor(0xaa10181e);info.setPadding(a.dp(5),a.dp(3),a.dp(5),a.dp(3));frame.addView(info,new FrameLayout.LayoutParams(-2,-2,Gravity.TOP|Gravity.START));
  panel.addView(frame,new LinearLayout.LayoutParams(-1,0,1));
  LinearLayout actions=new LinearLayout(a);
  Button quality=a.button(sub?"HD":"SD",()->switchQuality());quality.setEnabled(hasSub);actions.addView(quality,new LinearLayout.LayoutParams(0,-2,1));
  Button toggle=a.button("Пауза",()->{});
  actions.addView(toggle,new LinearLayout.LayoutParams(0,-2,1));
  actions.addView(a.button("Архив",()->a.openCameraVideo(id,name,false,false)),new LinearLayout.LayoutParams(0,-2,1));panel.addView(actions);
  org.json.JSONArray rows=a.arr(a.extra,"cameras");for(int i=0;i<rows.length();i++){org.json.JSONObject row=rows.optJSONObject(i);if(row!=null&&id.equals(row.optString("id"))&&a.admin()&&a.extra!=null&&a.extra.optBoolean("ptz_control_enabled")&&!row.optBoolean("pending")&&row.optString("transport").startsWith("rtsp_")){panel.addView(a.button("Управление PTZ · ↑ ↓ ← →",()->a.cameraPtzFromLive(row)));break;}}
  dialog=new AlertDialog.Builder(a).setTitle(name).setView(panel).setNegativeButton("Закрыть",null).create();
  stream=new GridStream(a,video,cover,info,id,sub,hasSub,a.cameraWall.focused,a.cameraWall.frames,()->!closed&&a.livePreview==this&&a.cameraDialog==dialog&&dialog.isShowing(),()->{close();a.entryScreen("Сессия или доступ к камере изменились.");});
  // Listener installed after final fields are initialized.
  quality.setOnClickListener(v->{switchQuality();quality.setText(this.sub?"HD":"SD");});
  toggle.setOnClickListener(v->{playing=!playing;stream.setWanted(playing);toggle.setText(playing?"Пауза":"Продолжить");});
  stream.seed(seed);dialog.setOnDismissListener(d->close());
 }
 private void switchQuality(){sub=!sub;stream.selectQuality(sub);}
 void show(){a.cameraDialog=dialog;dialog.show();dialog.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE|WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);dialog.getWindow().setBackgroundDrawable(new android.graphics.drawable.ColorDrawable(android.graphics.Color.TRANSPARENT));dialog.getWindow().setLayout(-1,-1);stream.setWanted(true);}
 void close(){if(closed)return;closed=true;stream.close();if(a.livePreview==this)a.livePreview=null;if(a.cameraDialog==dialog)a.cameraDialog=null;if(dialog.isShowing())dialog.dismiss();}
}
