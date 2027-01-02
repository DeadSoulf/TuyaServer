package org.tuyaserver.mobile;
import android.app.AlertDialog;
import android.content.Intent;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Build;
import android.view.*;
import android.widget.*;
import static org.tuyaserver.mobile.MainActivity.*;

final class UpdateScreen{
 final MainActivity a;
 AlertDialog dialog;
 AppUpdate.Release available,permissionRelease,downloaded;
 boolean started=false,entryPending=false;
 String required="",pendingMessage="";
 long lastCheck=0;
 LinearLayout gate;
 final Runnable pendingOffer=()->offerWhenSafe();
 final Runnable periodic=new Runnable(){public void run(){if(a.visible&&started){check(false);a.handler.postDelayed(this,15*60*1000);}}};
 UpdateScreen(MainActivity a){this.a=a;}
 boolean alive(){return !a.isFinishing()&&!a.isDestroyed();}
 boolean entryAllowed(){return started&&UpdatePolicy.canEnter(AppUpdate.VERSION,required,null);}
 void remember(String observed){
  required=UpdatePolicy.requiredVersion(AppUpdate.VERSION,required,observed);
  // Persist the gate before showing any update UI; a canceled install/restart must not bypass it.
  a.getSharedPreferences("app-update",0).edit().putString("required-version",required).commit();
 }
 void prepare(){
  required=UpdatePolicy.requiredVersion(AppUpdate.VERSION,a.getSharedPreferences("app-update",0).getString("required-version",""),null);
  showGate("Проверка обновлений…",false);
 }
 void showGate(String message,boolean retry){
  gate=panel();gate.setBackgroundColor(BG);gate.setGravity(Gravity.CENTER_VERTICAL);
  line(gate,"HomeAiServer",28,GOLD);line(gate,message,17,TEXT);
  if(retry)button(gate,"Повторить проверку",true,()->check(true));
  else {ProgressBar bar=new ProgressBar(a);gate.addView(bar,new LinearLayout.LayoutParams(a.dp(40),a.dp(40)));}
  button(gate,"Выйти",false,a::finish);
  a.setContentView(gate);
 }
 void allowEntry(String message){
  if(started||!required.isEmpty()||!alive())return;
  if(!a.visible){entryPending=true;pendingMessage=message;return;}
  closeDialog();started=true;entryPending=false;gate=null;
  a.startAfterUpdateCheck(message);
  a.handler.removeCallbacks(periodic);a.handler.postDelayed(periodic,15*60*1000);
 }
 void onResume(){
  a.handler.removeCallbacks(periodic);
  if(started)a.handler.postDelayed(periodic,1000);
  if(entryPending){allowEntry(pendingMessage);return;}
  if(a.updateBusy||!alive())return;
  if(permissionRelease!=null){
   AppUpdate.Release r=permissionRelease;permissionRelease=null;
   if(Build.VERSION.SDK_INT<26||a.getPackageManager().canRequestPackageInstalls()){download(r);return;}
  }
  if(downloaded!=null){
   if(AppUpdate.file(a).isFile()){if(dialog==null)showReady();return;}
   downloaded=null;
  }
  if(!required.isEmpty()&&available!=null&&UpdatePolicy.compare(available.version,required)>=0){
   if(dialog==null)offerWhenSafe();return;
  }
  if(!started)check(true);else if(!required.isEmpty()&&dialog==null)blocked("Требуется HomeAiServer v"+required+". Проверьте подключение.");
 }
 void onPause(){a.handler.removeCallbacks(periodic);a.handler.removeCallbacks(pendingOffer);}
 void close(){onPause();closeDialog();}
 LinearLayout panel(){LinearLayout p=a.vertical();p.setPadding(a.dp(24),a.dp(18),a.dp(24),a.dp(16));p.setBackgroundColor(CARD);return p;}
 void line(LinearLayout p,String s,int size,int color){TextView t=a.text(s,size,color);t.setPadding(0,a.dp(6),0,a.dp(6));p.addView(t);}
 Button button(LinearLayout p,String s,boolean primary,Runnable action){Button b=a.button(s,action);GradientDrawable bg=new GradientDrawable();bg.setColor(primary?GOLD:0xff262629);bg.setCornerRadius(a.dp(14));b.setBackgroundTintList(null);b.setBackground(bg);b.setTextColor(primary?BG:TEXT);LinearLayout.LayoutParams lp=new LinearLayout.LayoutParams(-1,-2);lp.topMargin=a.dp(8);p.addView(b,lp);return b;}
 void show(LinearLayout p){closeDialog();AlertDialog next=new AlertDialog.Builder(a).setView(p).setCancelable(false).create();dialog=next;next.setCanceledOnTouchOutside(false);next.setOnDismissListener(d->{if(dialog==next)dialog=null;});next.show();if(next.getWindow()!=null)next.getWindow().setBackgroundDrawableResource(android.R.color.transparent);}
 void closeDialog(){if(dialog!=null){AlertDialog old=dialog;dialog=null;old.dismiss();}}
 void status(String message){if(started&&a.status!=null)a.status.setText(message);}
 void blocked(String message){
  if(!alive()||!a.visible)return;
  if(!started){closeDialog();showGate(message,true);return;}
  LinearLayout p=panel();line(p,"Требуется обновление",22,TEXT);line(p,message,14,MUTED);
  button(p,"Повторить проверку",true,()->{closeDialog();check(true);});button(p,"Выйти",false,a::finish);show(p);
 }
 void check(boolean manual){
  if(a.updateBusy||!alive()||!a.visible)return;
  if(started&&!manual&&System.currentTimeMillis()-lastCheck<15*60*1000)return;
  if(dialog!=null)return;
  a.updateBusy=true;lastCheck=System.currentTimeMillis();
  if(!started)showGate("Проверка обновлений…",false);
  else if(!required.isEmpty()){
   LinearLayout p=panel();line(p,"Проверка обязательного обновления…",22,TEXT);p.addView(new ProgressBar(a));button(p,"Выйти",false,a::finish);show(p);
  }else if(manual)status("Проверка обновлений…");
  a.updateExecutor.execute(()->{try{
   AppUpdate.Release r=AppUpdate.check();
   a.handler.post(()->{
    a.updateBusy=false;if(!alive())return;if(started&&!required.isEmpty())closeDialog();
    remember(r==null?null:r.version);
    if(required.isEmpty()){
     available=null;
     if(!started)allowEntry("");else if(manual&&a.visible)status("Установлена последняя версия");
     return;
    }
    if(r==null||UpdatePolicy.compare(r.version,required)<0){
     available=null;blocked("Требуется HomeAiServer v"+required+". Выпуск пока недоступен. Проверьте связь.");return;
    }
    available=r;
    offerWhenSafe();
   });
  }catch(Exception ex){a.handler.post(()->{
   a.updateBusy=false;if(!alive())return;if(started&&!required.isEmpty())closeDialog();
   if(!required.isEmpty())blocked("Требуется HomeAiServer v"+required+". Не удалось проверить обновления. Проверьте связь.");
   else if(!started){lastCheck=0;allowEntry("Не удалось проверить обновления. Проверка повторится позже.");}
   else if(manual)status("Не удалось проверить обновления. Проверьте связь.");
  });}});
 }
 void offerWhenSafe(){
  a.handler.removeCallbacks(pendingOffer);
  if(!alive()||!a.visible||available==null||dialog!=null||a.updateBusy)return;
  if(started&&(a.busy||a.unlockMethods.dialog!=null||a.unlockMethods.cancellation!=null)){
   a.handler.postDelayed(pendingOffer,1000);return;
  }
  offer(available);
 }
 void offer(AppUpdate.Release r){
  if(!alive()||!a.visible)return;
  LinearLayout p=panel();line(p,"Требуется обновление",22,TEXT);line(p,"HomeAiServer v"+r.version,16,GOLD);line(p,"Чтобы продолжить работу, установите новую версию.",14,MUTED);line(p,"Что нового",16,TEXT);
  ScrollView scroll=new ScrollView(a);TextView notes=a.text(r.notes.trim().isEmpty()?"Новая стабильная версия HomeAiServer.":r.notes,14,MUTED);scroll.addView(notes);p.addView(scroll,new LinearLayout.LayoutParams(-1,Math.min(a.dp(180),a.dp(60)+a.dp(18)*(1+r.notes.length()/38))));
  line(p,String.format(java.util.Locale.forLanguageTag("ru-RU"),"Размер: %.1f МБ",r.size/1048576.0),14,MUTED);
  button(p,"Обновить",true,()->{closeDialog();download(r);});button(p,"Выйти",false,a::finish);show(p);
 }
 void download(AppUpdate.Release r){
  if(a.updateBusy||!alive()||!a.visible)return;
  if(Build.VERSION.SDK_INT>=26&&!a.getPackageManager().canRequestPackageInstalls()){
   LinearLayout p=panel();line(p,"Разрешение Android",20,TEXT);line(p,"Разрешите установку обновлений HomeAiServer из этого источника.",14,MUTED);
   button(p,"Открыть настройки",true,()->{
    permissionRelease=r;closeDialog();
    try{a.startActivity(new Intent(android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,Uri.parse("package:"+a.getPackageName())));}
    catch(Exception e){permissionRelease=null;blocked("Не удалось открыть настройки Android.");}
   });
   button(p,"Выйти",false,a::finish);show(p);return;
  }
  a.updateBusy=true;
  LinearLayout p=panel();line(p,"Загрузка обновления",22,TEXT);line(p,"HomeAiServer v"+r.version,16,GOLD);
  ProgressBar bar=new ProgressBar(a,null,android.R.attr.progressBarStyleHorizontal);bar.setMax(100);bar.setProgressTintList(android.content.res.ColorStateList.valueOf(GOLD));p.addView(bar,new LinearLayout.LayoutParams(-1,a.dp(12)));TextView percent=a.text("0%",14,MUTED);p.addView(percent);line(p,"Данные и настройки сохраняются.",14,MUTED);show(p);
  a.updateExecutor.execute(()->{
   try{
    AppUpdate.download(a,r,n->a.handler.post(()->{if(alive()){bar.setProgress(n);percent.setText(n==100?"Проверка обновления…":n+"%");}}));
    a.handler.post(()->{a.updateBusy=false;if(!alive())return;downloaded=r;closeDialog();if(a.visible)showReady();});
   }catch(Exception e){a.handler.post(()->{
    a.updateBusy=false;if(!alive())return;closeDialog();if(!a.visible)return;
    LinearLayout err=panel();line(err,"Не удалось обновить приложение",20,TEXT);line(err,e instanceof SecurityException?"Проверка безопасности не пройдена.":"Ошибка загрузки. Проверьте подключение.",14,MUTED);
    button(err,"Повторить",true,()->{closeDialog();check(true);});button(err,"Выйти",false,a::finish);show(err);
   });}
  });
 }
 void showReady(){
  if(downloaded==null||!alive()||!a.visible)return;
  LinearLayout p=panel();line(p,"Обновление загружено",22,TEXT);line(p,"Подтвердите установку в Android. Отмена установки не открывает старую версию.",14,MUTED);
  button(p,"Установить",true,()->{
   closeDialog();try{
    Intent i=new Intent(Intent.ACTION_VIEW);i.setDataAndType(Uri.parse("content://"+a.getPackageName()+".update/TuyaServer.apk"),"application/vnd.android.package-archive");i.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);a.startActivity(i);
    // Keep downloaded until actual package replacement, not merely opening the installer.
   }catch(Exception e){blocked("Не удалось открыть установщик Android.");}
  });
  button(p,"Выйти",false,a::finish);show(p);
 }
}
