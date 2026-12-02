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
 final MainActivity a;AlertDialog dialog;AppUpdate.Release available,permissionRelease,downloaded;
 String offered="";long lastCheck=0;
 final Runnable periodic=new Runnable(){public void run(){if(a.visible){check(false);a.handler.postDelayed(this,15*60*1000);}}};
 UpdateScreen(MainActivity a){this.a=a;}
 boolean alive(){return !a.isFinishing()&&!a.isDestroyed();}
 void onResume(){a.handler.removeCallbacks(periodic);a.handler.postDelayed(periodic,1000);
  if(permissionRelease!=null&&Build.VERSION.SDK_INT>=26&&a.getPackageManager().canRequestPackageInstalls()){AppUpdate.Release r=permissionRelease;permissionRelease=null;download(r);}
  else if(downloaded!=null&&!a.updateBusy&&dialog==null)showReady();
 }
 void onPause(){a.handler.removeCallbacks(periodic);}
 void close(){onPause();if(dialog!=null){dialog.dismiss();dialog=null;}}
 LinearLayout panel(){LinearLayout p=a.vertical();p.setPadding(a.dp(24),a.dp(18),a.dp(24),a.dp(16));p.setBackgroundColor(CARD);return p;}
 void line(LinearLayout p,String s,int size,int color){TextView t=a.text(s,size,color);t.setPadding(0,a.dp(6),0,a.dp(6));p.addView(t);}
 Button button(LinearLayout p,String s,boolean primary,Runnable action){Button b=a.button(s,action);GradientDrawable bg=new GradientDrawable();bg.setColor(primary?GOLD:0xff262629);bg.setCornerRadius(a.dp(14));b.setBackgroundTintList(null);b.setBackground(bg);b.setTextColor(primary?BG:TEXT);LinearLayout.LayoutParams lp=new LinearLayout.LayoutParams(-1,-2);lp.topMargin=a.dp(8);p.addView(b,lp);return b;}
 void show(LinearLayout p,boolean cancelable){closeDialog();AlertDialog next=new AlertDialog.Builder(a).setView(p).setCancelable(cancelable).create();dialog=next;next.setOnDismissListener(d->{if(dialog==next)dialog=null;});next.show();if(next.getWindow()!=null)next.getWindow().setBackgroundDrawableResource(android.R.color.transparent);}
 void closeDialog(){if(dialog!=null){AlertDialog old=dialog;dialog=null;old.dismiss();}}
 void check(boolean manual){
  if(a.updateBusy||!alive())return;if(!manual&&System.currentTimeMillis()-lastCheck<15*60*1000)return;
  if(!manual&&dialog!=null)return;
  a.updateBusy=true;lastCheck=System.currentTimeMillis();if(manual)a.status.setText("Проверка обновлений…");
  a.updateExecutor.execute(()->{try{AppUpdate.Release r=AppUpdate.check();a.handler.post(()->{a.updateBusy=false;if(!alive())return;available=r;
   if(r==null){if(manual&&a.visible)a.status.setText("Установлена последняя версия");return;}
   if(!a.visible||a.busy||a.unlockMethods.dialog!=null||a.unlockMethods.cancellation!=null){lastCheck=0;return;}
   if(manual||!r.version.equals(offered)){offered=r.version;offer(r);}
  });}catch(Exception ex){a.handler.post(()->{a.updateBusy=false;if(manual&&alive())a.status.setText("Не удалось проверить обновления. Проверьте связь.");});}});
 }
 void offer(AppUpdate.Release r){if(!alive()||!a.visible)return;LinearLayout p=panel();line(p,"Доступно обновление",22,TEXT);line(p,"TuyaServer v"+r.version,16,GOLD);line(p,"Что нового",16,TEXT);
  ScrollView scroll=new ScrollView(a);TextView notes=a.text(r.notes.trim().isEmpty()?"Новая стабильная версия TuyaServer.":r.notes,14,MUTED);scroll.addView(notes);p.addView(scroll,new LinearLayout.LayoutParams(-1,Math.min(a.dp(180),a.dp(60)+a.dp(18)*(1+r.notes.length()/38))));
  line(p,String.format(java.util.Locale.forLanguageTag("ru-RU"),"Размер: %.1f МБ",r.size/1048576.0),14,MUTED);
  button(p,"Обновить",true,()->{closeDialog();download(r);});button(p,"Позже",false,this::closeDialog);show(p,true);
 }
 void download(AppUpdate.Release r){
  if(a.updateBusy||!alive()||!a.visible)return;
  if(Build.VERSION.SDK_INT>=26&&!a.getPackageManager().canRequestPackageInstalls()){
   LinearLayout p=panel();line(p,"Разрешение Android",20,TEXT);line(p,"Разрешите установку обновлений TuyaServer из этого источника.",14,MUTED);
   button(p,"Открыть настройки",true,()->{permissionRelease=r;closeDialog();try{a.startActivity(new Intent(android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,Uri.parse("package:"+a.getPackageName())));}catch(Exception e){permissionRelease=null;a.status.setText("Не удалось открыть настройки Android.");}});
   button(p,"Позже",false,this::closeDialog);show(p,true);return;
  }
  a.updateBusy=true;LinearLayout p=panel();line(p,"Загрузка обновления",22,TEXT);line(p,"TuyaServer v"+r.version,16,GOLD);ProgressBar bar=new ProgressBar(a,null,android.R.attr.progressBarStyleHorizontal);bar.setMax(100);bar.setProgressTintList(android.content.res.ColorStateList.valueOf(GOLD));p.addView(bar,new LinearLayout.LayoutParams(-1,a.dp(12)));TextView percent=a.text("0%",14,MUTED);p.addView(percent);line(p,"Данные и настройки сохраняются.",14,MUTED);show(p,false);
  a.updateExecutor.execute(()->{try{AppUpdate.download(a,r,n->a.handler.post(()->{if(alive()){bar.setProgress(n);percent.setText(n==100?"Проверка обновления…":n+"%");}}));a.handler.post(()->{a.updateBusy=false;if(!alive())return;downloaded=r;closeDialog();if(a.visible)showReady();});}
   catch(Exception e){a.handler.post(()->{a.updateBusy=false;if(!alive())return;closeDialog();if(!a.visible)return;LinearLayout err=panel();line(err,"Не удалось обновить приложение",20,TEXT);line(err,e instanceof SecurityException?"Проверка безопасности не пройдена.":"Ошибка загрузки. Проверьте подключение.",14,MUTED);button(err,"Повторить",true,()->{closeDialog();check(true);});button(err,"Закрыть",false,this::closeDialog);show(err,true);});}});
 }
 void showReady(){if(downloaded==null||!alive()||!a.visible)return;LinearLayout p=panel();line(p,"Обновление загружено",22,TEXT);line(p,"Подтвердите установку в Android.",14,MUTED);
  button(p,"Установить",true,()->{closeDialog();try{Intent i=new Intent(Intent.ACTION_VIEW);i.setDataAndType(Uri.parse("content://"+a.getPackageName()+".update/TuyaServer.apk"),"application/vnd.android.package-archive");i.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);a.startActivity(i);downloaded=null;}catch(Exception e){a.status.setText("Не удалось открыть установщик Android.");}});
  button(p,"Позже",false,()->{closeDialog();downloaded=null;});show(p,true);
 }
}
