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
  org.json.JSONArray rows=a.arr(a.extra,"cameras");for(int i=0;i<rows.length();i++){org.json.JSONObject row=rows.optJSONObject(i);if(row!=null&&id.equals(row.optString("id"))&&supportsPtz(a,row)){addPtz(panel,actions,row);break;}}
  dialog=new AlertDialog.Builder(a).setView(panel).setNegativeButton("Закрыть",null).create();
  stream=new GridStream(a,video,cover,info,id,sub,hasSub,a.cameraWall.focused,a.cameraWall.frames,()->!closed&&a.livePreview==this&&a.cameraDialog==dialog&&dialog.isShowing(),()->{close();a.entryScreen("Сессия или доступ к камере изменились.");});
  // Listener installed after final fields are initialized.
  quality.setOnClickListener(v->{switchQuality();quality.setText(this.sub?"HD":"SD");});
  toggle.setOnClickListener(v->{playing=!playing;stream.setWanted(playing);toggle.setText(playing?"Пауза":"Продолжить");});
  stream.seed(seed);dialog.setOnDismissListener(d->close());
 }
 static boolean supportsPtz(MainActivity a,org.json.JSONObject row){
  return a.admin()&&a.extra!=null&&a.extra.optBoolean("ptz_control_enabled")&&!row.optBoolean("pending")&&row.optString("transport").startsWith("rtsp_")&&(row.optBoolean("ptz_supported")||(!row.has("ptz_supported")&&"DS-2DE2C400MWG-E".equalsIgnoreCase(row.optString("name").trim())));
 }
 private void addPtz(LinearLayout panel,LinearLayout actions,org.json.JSONObject row){
  LinearLayout controls=a.vertical();controls.setVisibility(android.view.View.GONE);
  Button expand=a.button("PTZ",()->controls.setVisibility(controls.getVisibility()==android.view.View.VISIBLE?android.view.View.GONE:android.view.View.VISIBLE));actions.addView(expand,new LinearLayout.LayoutParams(0,-2,1));
  LinearLayout credentials=new LinearLayout(a);
  EditText port=new EditText(a),login=new EditText(a),password=new EditText(a);
  port.setInputType(android.text.InputType.TYPE_CLASS_NUMBER);port.setText("80");port.setHint("Порт");login.setSingleLine(true);login.setHint("ONVIF логин");password.setSingleLine(true);password.setHint("Пароль");password.setInputType(129);
  credentials.addView(port,new LinearLayout.LayoutParams(0,-2,1));credentials.addView(login,new LinearLayout.LayoutParams(0,-2,2));credentials.addView(password,new LinearLayout.LayoutParams(0,-2,2));controls.addView(credentials);credentials.setVisibility(android.view.View.GONE);
  TextView status=a.text("hcnetsdk".equals(row.optString("ptz_protocol"))?"Hikvision · управление через сервер":"PTZ · сохранённые данные камеры",12,MainActivity.TEXT);controls.addView(status);
  final Api client=a.api;final String auth=a.token;final int generation=a.generation;
  java.util.ArrayList<Button> buttons=new java.util.ArrayList<>();boolean[] busy={false};
  String[][] directions={{"","up","zoom_in"},{"left","down","right"},{"","","zoom_out"}};
  String[][] labels={{"","↑","+"},{"←","↓","→"},{"","","−"}};
  for(int i=0;i<directions.length;i++){LinearLayout line=new LinearLayout(a);for(int j=0;j<3;j++){
   String direction=directions[i][j];if(direction.isEmpty()){line.addView(new android.view.View(a),new LinearLayout.LayoutParams(0,a.dp(42),1));continue;}
   Button b=a.button(labels[i][j],()->{
    if(closed||busy[0]||!a.visible||!a.admin()||a.generation!=generation||!auth.equals(a.token)||a.livePreview!=this)return;
    int pn;try{pn=Integer.parseInt(port.getText().toString());if(pn<1||pn>65535)throw new Exception();}catch(Exception e){status.setText("Проверьте порт");return;}
    org.json.JSONObject body=new org.json.JSONObject();try{body.put("id",row.optString("id")).put("revision",row.optLong("revision")).put("onvif_port",pn).put("username",login.getText().toString()).put("password",password.getText().toString()).put("direction",direction).put("confirmed",true);}catch(org.json.JSONException e){return;}
    busy[0]=true;for(Button x:buttons)x.setEnabled(false);status.setText("Выполнение…");
    a.executor.execute(()->{String message;try{message=client.post("/cameras/ptz",auth,body).optBoolean("acknowledged")?"Команда подтверждена. Проверьте положение камеры.":"Проверьте положение камеры";}catch(Exception e){message="Нет подтверждения. Проверьте, остановилась ли камера. Не повторяйте команду сразу.";}finally{body.remove("password");}final String result=message;a.handler.post(()->{if(!closed&&a.livePreview==this&&a.generation==generation&&auth.equals(a.token)){busy[0]=false;for(Button x:buttons)x.setEnabled(true);status.setText(result);}});});
   });buttons.add(b);line.addView(b,new LinearLayout.LayoutParams(0,a.dp(42),1));
  }controls.addView(line);}panel.addView(controls);
 }
 private void switchQuality(){sub=!sub;stream.selectQuality(sub);}
 void show(){a.cameraDialog=dialog;dialog.show();dialog.getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);dialog.getWindow().setBackgroundDrawable(new android.graphics.drawable.ColorDrawable(android.graphics.Color.TRANSPARENT));dialog.getWindow().setLayout(-1,-1);stream.setWanted(true);}
 void close(){if(closed)return;closed=true;stream.close();if(a.livePreview==this)a.livePreview=null;if(a.cameraDialog==dialog)a.cameraDialog=null;if(dialog.isShowing())dialog.dismiss();}
}
