package org.tuyaserver.mobile;
import android.app.*;
import android.os.*;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.text.InputType;
import android.view.*;
import android.widget.*;
import org.json.*;
import java.util.*;
import java.util.concurrent.*;
import java.text.NumberFormat;

public final class MainActivity extends Activity {
 static final int BG=0xff19181a,CARD=0xff2a282a,TEXT=0xfff3eee5,MUTED=0xffbdb5aa,GOLD=0xffe4bd78;
 final ExecutorService executor=Executors.newSingleThreadExecutor();
 final Handler handler=new Handler(Looper.getMainLooper());
 Api api;String token;String user="";boolean busy=false,visible=false;
 int generation=0,tab=0;boolean updateBusy=false;final ExecutorService updateExecutor=Executors.newSingleThreadExecutor();LinearLayout root,content,nav;TextView status;Button refresh;
 JSONArray devices=new JSONArray(),sources=new JSONArray();JSONObject energy;
 final Runnable poll=new Runnable(){public void run(){if(visible&&token!=null&&!busy)load();if(visible)handler.postDelayed(this,20000);}};
 @Override public void onCreate(Bundle state){super.onCreate(state);getWindow().setStatusBarColor(BG);getWindow().setNavigationBarColor(BG);getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SECURE);loginScreen("");checkUpdate(false);}
 @Override protected void onResume(){super.onResume();visible=true;handler.removeCallbacks(poll);handler.post(poll);}
 @Override protected void onPause(){visible=false;handler.removeCallbacks(poll);super.onPause();}
 @Override protected void onDestroy(){generation++;token=null;handler.removeCallbacksAndMessages(null);executor.shutdownNow();updateExecutor.shutdownNow();super.onDestroy();}
 int dp(float n){return (int)(n*getResources().getDisplayMetrics().density+.5f);}
 TextView text(String s,int size,int color){TextView v=new TextView(this);v.setText(s);v.setTextSize(size);v.setTextColor(color);return v;}
 LinearLayout vertical(){LinearLayout l=new LinearLayout(this);l.setOrientation(LinearLayout.VERTICAL);return l;}
 Button button(String s,Runnable click){Button b=new Button(this);b.setText(s);b.setAllCaps(false);b.setTextColor(GOLD);b.setMinHeight(dp(48));b.setOnClickListener(v->click.run());return b;}
 void base(){
  root=vertical();root.setBackgroundColor(BG);root.setPadding(dp(16),dp(12),dp(16),dp(12));
  root.setOnApplyWindowInsetsListener((v,i)->{v.setPadding(dp(16)+i.getSystemWindowInsetLeft(),dp(12)+i.getSystemWindowInsetTop(),dp(16)+i.getSystemWindowInsetRight(),dp(12)+i.getSystemWindowInsetBottom());return i;});
  setContentView(root);root.requestApplyInsets();
  TextView title=text("TuyaServer",28,GOLD);title.setTypeface(null,Typeface.BOLD);root.addView(title);
  status=text("",14,MUTED);status.setPadding(0,dp(8),0,dp(8));root.addView(status);
 }
 EditText field(String hint,String value,int input){EditText e=new EditText(this);e.setSingleLine(true);e.setHint(hint);e.setText(value);e.setInputType(input);e.setTextColor(TEXT);e.setHintTextColor(MUTED);root.addView(e);return e;}
 void loginScreen(String message){
  generation++;token=null;user="";busy=false;devices=new JSONArray();sources=new JSONArray();energy=null;base();status.setText(message.isEmpty()?"Подключение к домашнему серверу":message);
  EditText address=field("Имя сервера или IP",shortAddress(getPreferences(0).getString("address","")),InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_URI);
  EditText name=field("Логин","",InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_NORMAL);
  EditText password=field("Пароль","",InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_PASSWORD);
  Button sign=button("Войти",()->{
   if(busy)return;
   try{Api candidate=new Api(address.getText().toString());String login=name.getText().toString().trim();String pass=password.getText().toString();password.setText("");
    if(login.isEmpty()||pass.isEmpty()){status.setText("Введите логин и пароль");return;}
    JSONObject data=new JSONObject().put("username",login).put("password",pass);
    busy=true;signIn(candidate,data,login);
   }catch(IllegalArgumentException e){status.setText(e.getMessage());}catch(Exception e){status.setText("Не удалось настроить TLS.");}
  });root.addView(sign);
  root.addView(text("HTTPS, порт 8080 и проверка сертификата настроены автоматически.",13,MUTED));
  root.addView(button("Проверить обновление приложения",()->checkUpdate(true)));
 }
 void signIn(Api candidate,JSONObject data,String login){
  final int g=generation;status.setText("Подключение…");
  executor.execute(()->{
   try{
    JSONObject health=candidate.get("/health",null);if(health.optInt("api_version")!=1)throw new Exception();
    JSONObject reply=candidate.post("/auth/login",null,data);String t=reply.getString("access_token");
    if(!t.matches("[A-Za-z0-9_-]{43}"))throw new Exception();
    handler.post(()->{if(g!=generation)return;api=candidate;token=t;user=login;busy=false;getPreferences(0).edit().putString("address",candidate.base).remove("tls_pin").apply();tab=0;dashboard();load();});
   }catch(Exception e){handler.post(()->{if(g==generation){busy=false;status.setText(e instanceof Api.Failure&&((Api.Failure)e).status==401?"Неверный логин или пароль":error(e));}});}
  });
 }
 String error(Exception e){if(e instanceof Api.Failure)return e.getMessage();if(e instanceof javax.net.ssl.SSLException)return "Ошибка TLS: проверьте имя сервера и его сертификат. При смене сертификата требуется подписанное обновление приложения.";return "Нет связи или несовместимый ответ сервера.";}
 void dashboard(){
  base();nav=new LinearLayout(this);nav.setOrientation(LinearLayout.HORIZONTAL);
  String[] names={"Дом","Избранное","Энергия","Профиль"};
  for(int i=0;i<names.length;i++){final int j=i;Button b=button(names[i],()->{tab=j;render();if(!busy)load();});b.setTextSize(12);nav.addView(b,new LinearLayout.LayoutParams(0,dp(52),1));}
  root.addView(nav);refresh=button("Обновить",()->load());root.addView(refresh);
  ScrollView scroll=new ScrollView(this);content=vertical();scroll.addView(content);root.addView(scroll,new LinearLayout.LayoutParams(-1,0,1));render();
 }
 interface Task{void run()throws Exception;}
 void request(Task task,Runnable done,boolean command){
  if(busy||token==null)return;busy=true;refresh.setEnabled(false);status.setText(command?"Выполняется запрос…":"Обновление…");
  final int g=generation;
  executor.execute(()->{try{task.run();handler.post(()->{if(g!=generation)return;busy=false;refresh.setEnabled(true);done.run();});}
   catch(Exception e){handler.post(()->{if(g!=generation)return;busy=false;refresh.setEnabled(true);
    if(e instanceof Api.Failure&&((Api.Failure)e).status==401){loginScreen("Сессия истекла. Войдите снова.");return;}
    devices=new JSONArray();energy=null;sources=new JSONArray();render();status.setText((command?"Результат не подтверждён. Не повторяйте без проверки. ":"")+error(e));});}});
 }
 void load(){
  if(busy||token==null)return;
  final Api a=api;final String t=token;final int selected=tab;
  final JSONObject[] out=new JSONObject[3];
  request(()->{out[0]=a.get("/devices",t);out[1]=a.get("/favorites",t);if(selected==2)out[2]=a.get("/energy/cost",t);},
   ()->{devices=out[0].optJSONArray("devices");if(devices==null)devices=new JSONArray();sources=out[1].optJSONArray("sources");if(sources==null)sources=new JSONArray();energy=out[2];status.setText("Обновлено · "+user);render();},false);
 }
 boolean favorite(String id){for(int i=0;i<sources.length();i++)if(id.equals(sources.optString(i)))return true;return false;}
 LinearLayout card(String title){LinearLayout c=vertical();GradientDrawable d=new GradientDrawable();d.setColor(CARD);d.setCornerRadius(dp(14));c.setBackground(d);c.setPadding(dp(14),dp(12),dp(14),dp(12));LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(-1,-2);p.bottomMargin=dp(10);content.addView(c,p);TextView h=text(title,18,TEXT);h.setTypeface(null,Typeface.BOLD);c.addView(h);return c;}
 String number(Object v){return v instanceof Number?NumberFormat.getNumberInstance(new Locale("ru")).format(v):"—";}
 void render(){
  if(content==null||token==null)return;content.removeAllViews();
  if(tab==3){LinearLayout c=card(user);c.addView(text(api.base,14,MUTED));c.addView(text("Сессия хранится только в памяти. Управление зависит от прав сервера.",14,MUTED));c.addView(text("Приложение "+AppUpdate.VERSION,14,MUTED));c.addView(button("Проверить обновление приложения",()->checkUpdate(true)));c.addView(button("Выйти",()->logout()));return;}
  if(tab==2){renderEnergy();return;}
  int count=0;
  for(int i=0;i<devices.length();i++){
   JSONObject d=devices.optJSONObject(i);if(d==null)continue;String id=d.optString("id");if(tab==1&&!favorite(id))continue;count++;
   LinearLayout c=card(d.optString("name","Устройство"));boolean fresh=d.optBoolean("fresh"),online=d.optBoolean("online")&&fresh;
   c.addView(text(d.optString("transport")+" · "+(online?"В сети":"Нет свежих данных")+" · "+d.optString("location",""),13,online?0xff9cddb3:MUTED));
   JSONArray metrics=d.optJSONArray("metrics");if(fresh&&metrics!=null)for(int k=0;k<metrics.length();k++){JSONObject m=metrics.optJSONObject(k);if(m!=null)c.addView(text(m.optString("label")+": "+number(m.opt("value"))+" "+m.optString("unit"),16,TEXT));}
   Object relay=d.opt("relay");JSONObject actions=d.optJSONObject("actions");
   if(fresh&&relay instanceof Boolean){boolean current=(Boolean)relay;c.addView(text(current?"Реле включено":"Реле выключено",15,TEXT));if(online&&actions!=null&&actions.optBoolean("switch"))c.addView(button(current?"Выключить…":"Включить…",()->confirmSwitch(id,d.optString("name"),current)));}
   if(!id.startsWith("esphome:"))c.addView(button(favorite(id)?"★ Убрать из избранного":"☆ В избранное",()->changeFavorite(id)));
  }
  if(count==0)content.addView(text(tab==1?"Нет избранных устройств":"Нет доступных устройств",16,MUTED));
 }
 void renderEnergy(){
  if(energy==null){content.addView(text("Обновите данные энергомониторинга.",16,MUTED));return;}
  content.addView(text("Текущий тариф: "+number(energy.opt("tariff"))+" "+energy.optString("currency")+" / кВт·ч. Оценка только учтённых интервалов.",14,MUTED));
  JSONArray a=energy.optJSONArray("devices");if(a==null||a.length()==0){content.addView(text("Нет доступных счётчиков",16,MUTED));return;}
  for(int i=0;i<a.length();i++){JSONObject d=a.optJSONObject(i);if(d==null)continue;LinearLayout c=card(d.optString("name")+(d.optString("id").equals(energy.optString("root_id"))?" · основной ввод":""));JSONObject periods=d.optJSONObject("periods");if(periods==null)continue;
   String[] keys={"today","month","year"},names={"Сегодня","Месяц","Год"};
   for(int j=0;j<3;j++){JSONObject p=periods.optJSONObject(keys[j]);if(p!=null)c.addView(text(names[j]+": "+number(p.opt("kwh"))+" кВт·ч · "+number(p.opt("estimated_cost"))+" "+energy.optString("currency")+" · покрытие "+number(p.opt("coverage_percent"))+"%",15,TEXT));}
  }
 }
 void changeFavorite(String id){if(busy)return;try{JSONObject body=new JSONObject().put("source",id).put("enabled",!favorite(id));Api a=api;String t=token;request(()->a.post("/favorites",t,body),()->load(),false);}catch(JSONException e){status.setText("Некорректное устройство");}}
 void confirmSwitch(String id,String name,boolean old){
  if(busy)return;new AlertDialog.Builder(this).setTitle(old?"Выключить реле?":"Включить реле?").setMessage(name).setNegativeButton("Отмена",null).setPositiveButton("Подтвердить",(x,y)->{
   if(busy||token==null)return;
   try{JSONObject b=new JSONObject().put("source",id).put("expected",old).put("value",!old);Api a=api;String t=token;JSONObject[] reply=new JSONObject[1];
    request(()->reply[0]=a.post("/devices/switch",t,b),()->{devices=new JSONArray();render();String s=reply[0].optString("status");new AlertDialog.Builder(this).setMessage("confirmed".equals(s)?"Команда подтверждена сервером.":"Проверьте состояние устройства. Команда автоматически не повторяется.").setPositiveButton("OK",null).show();load();},true);
   }catch(JSONException e){status.setText("Некорректный запрос");}
  }).show();
 }
 static String shortAddress(String value){try{java.net.URI u=new java.net.URI(ServerAddress.normalize(value));return u.getHost()+(u.getPort()==8080?"":":"+u.getPort());}catch(Exception e){return value;}}
 void checkUpdate(boolean manual){
  if(updateBusy)return;updateBusy=true;if(manual)status.setText("Проверка версии приложения…");
  updateExecutor.execute(()->{
   try{AppUpdate.Release release=AppUpdate.check();handler.post(()->{
    updateBusy=false;if(isFinishing()||isDestroyed())return;
    if(release==null){if(manual)status.setText("Установлена последняя доступная версия");return;}
    if(!visible&&!manual)return;
    new AlertDialog.Builder(this).setTitle("Доступно обновление "+release.version).setMessage("Загрузить подписанный APK из GitHub и установить поверх текущей версии?").setNegativeButton("Позже",null).setPositiveButton("Обновить",(d,w)->downloadUpdate(release)).show();
   });}catch(Exception e){handler.post(()->{updateBusy=false;if(manual&&!isDestroyed())status.setText("Не удалось проверить обновления: "+error(e));});}
  });
 }
 void downloadUpdate(AppUpdate.Release release){
  if(updateBusy)return;
  if(Build.VERSION.SDK_INT>=26&&!getPackageManager().canRequestPackageInstalls()){
   new AlertDialog.Builder(this).setTitle("Разрешение Android").setMessage("Разрешите установку приложений из этого источника для TuyaServer, затем повторите проверку обновления.").setNegativeButton("Отмена",null).setPositiveButton("Настройки",(d,w)->startActivity(new android.content.Intent(android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,android.net.Uri.parse("package:"+getPackageName())))).show();return;
  }
  updateBusy=true;final ProgressDialog progress=new ProgressDialog(this);progress.setMessage("Загрузка и проверка APK…");progress.setCancelable(false);progress.show();
  updateExecutor.execute(()->{try{
    AppUpdate.download(this,release);
    handler.post(()->{updateBusy=false;if(isFinishing()||isDestroyed())return;progress.dismiss();try{
     android.content.Intent i=new android.content.Intent(android.content.Intent.ACTION_VIEW);i.setDataAndType(android.net.Uri.parse("content://"+getPackageName()+".update/TuyaServer.apk"),"application/vnd.android.package-archive");i.addFlags(android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION);startActivity(i);
    }catch(Exception e){status.setText("Не удалось открыть установщик Android.");}});
   }catch(Exception e){handler.post(()->{updateBusy=false;if(isDestroyed())return;progress.dismiss();new AlertDialog.Builder(this).setMessage("Обновление отклонено: "+(e instanceof SecurityException?e.getMessage():"ошибка загрузки или проверки APK")).setPositiveButton("OK",null).show();});}
  });
 }
 void logout(){if(busy)return;Api a=api;String t=token;loginScreen("Выход выполнен на телефоне");executor.execute(()->{try{a.post("/auth/logout",t,new JSONObject());}catch(Exception ignored){}});}
}
