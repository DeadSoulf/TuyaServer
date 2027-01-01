package org.tuyaserver.mobile;
import android.app.AlertDialog;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.text.InputType;
import android.text.InputFilter;
import android.view.*;
import android.widget.*;
import org.json.JSONObject;
import static org.tuyaserver.mobile.MainActivity.*;
final class AuthScreens{
 final MainActivity a;LinearLayout panel;boolean autoBio;
 AuthScreens(MainActivity a){this.a=a;}
 int dp(float n){return a.dp(n);}
 GradientDrawable bg(int color,int stroke,float radius){GradientDrawable d=new GradientDrawable();d.setColor(color);d.setCornerRadius(dp(radius));if(stroke!=0)d.setStroke(dp(1),stroke);return d;}
 void add(View v){LinearLayout.LayoutParams lp=new LinearLayout.LayoutParams(-1,-2);lp.topMargin=dp(10);panel.addView(v,lp);}
 void center(String s,int size,int color){TextView t=a.text(s,size,color);t.setGravity(Gravity.CENTER);add(t);}
 void screen(String title,String subtitle,String message){
  autoBio=false;a.root=a.vertical();a.root.setBackgroundColor(BG);a.root.setPadding(dp(24),dp(12),dp(24),dp(16));
  a.root.setOnApplyWindowInsetsListener((v,i)->{v.setPadding(dp(24)+i.getSystemWindowInsetLeft(),dp(12)+i.getSystemWindowInsetTop(),dp(24)+i.getSystemWindowInsetRight(),dp(16)+i.getSystemWindowInsetBottom());return i;});
  a.setContentView(a.root);a.root.requestApplyInsets();
  ScrollView frame=new ScrollView(a);frame.setFillViewport(true);a.root.addView(frame,new LinearLayout.LayoutParams(-1,0,1));
  LinearLayout page=a.vertical();page.setGravity(Gravity.CENTER);frame.addView(page,new ScrollView.LayoutParams(-1,-2));
  panel=a.vertical();panel.setGravity(Gravity.CENTER_HORIZONTAL);panel.setPadding(0,dp(16),0,dp(16));page.addView(panel,new LinearLayout.LayoutParams(Math.max(dp(180),Math.min(dp(380),a.getResources().getDisplayMetrics().widthPixels-dp(48))),-2));
  ImageView logo=new ImageView(a);logo.setImageResource(a.getResources().getIdentifier("nav_home","drawable",a.getPackageName()));logo.setColorFilter(GOLD);logo.setBackground(bg(0xff30291f,0,20));logo.setPadding(dp(17),dp(17),dp(17),dp(17));panel.addView(logo,new LinearLayout.LayoutParams(dp(72),dp(72)));
  TextView brand=a.text("TuyaServer",26,TEXT);brand.setTypeface(Typeface.create("sans-serif-medium",Typeface.NORMAL));brand.setGravity(Gravity.CENTER);add(brand);
  center(title,20,TEXT);center(subtitle,14,MUTED);a.status=a.text(message,14,MUTED);a.status.setGravity(Gravity.CENTER);add(a.status);
 }
 EditText field(String hint,String value,int type){EditText e=new EditText(a);e.setSingleLine(true);e.setInputType(type);e.setHint(hint);e.setText(value);e.setSaveEnabled(false);e.setTextColor(TEXT);e.setHintTextColor(MUTED);e.setTextSize(16);e.setPadding(dp(16),dp(12),dp(16),dp(12));e.setMinHeight(dp(54));e.setBackground(bg(CARD,0xff353538,14));add(e);return e;}
 Button button(String title,boolean primary,Runnable action){Button b=a.button(title,action);b.setTextColor(primary?BG:TEXT);b.setBackgroundTintList(null);b.setBackground(bg(primary?GOLD:CARD,primary?0:0xff353538,14));b.setMinHeight(dp(52));return b;}
 void link(String label,Runnable action){TextView t=a.text(label,14,GOLD);t.setGravity(Gravity.CENTER);t.setMinHeight(dp(48));t.setOnClickListener(v->action.run());add(t);}
 void onResume(){if(!autoBio)return;autoBio=false;autoPrompt(a.generation,0);}
 void autoPrompt(int g,int attempts){a.handler.postDelayed(()->{
  if(g!=a.generation||!a.visible||a.token!=null||a.busy||!a.vault.hasBio())return;
  if(!a.hasWindowFocus()){if(attempts<12)autoPrompt(g,attempts+1);return;}
  a.unlockMethods.biometricUnlock();
 },200);}

 void connectionSettings(){
  if(a.busy||a.noiseStore.pairedAddress()==null)return;
  screen("Подключение","Адрес доверенного сервера","");
  EditText ip=field("IPv4 сервера",a.noiseStore.manualIp(),InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_URI);
  for(String mode:new String[]{"auto","ip","domain"}){
   String label="auto".equals(mode)?"Автоматически":"ip".equals(mode)?"IP":"Домен";
   add(button(label+(mode.equals(a.noiseStore.connectionMode())?" · выбран":""),false,()->{
    try{a.noiseStore.setRoute(mode,ip.getText().toString().trim());a.entryScreen("");}
    catch(IllegalArgumentException e){a.status.setText(e.getMessage());}
   }));
  }
  link("Назад",()->a.entryScreen(""));
 }
 void pin(String message){
  screen("С возвращением","Введите PIN-код",message);
  final int length=a.vault.pinLength(),g=a.generation;StringBuilder entered=new StringBuilder();
  LinearLayout dots=new LinearLayout(a);dots.setGravity(Gravity.CENTER);dots.setPadding(0,dp(8),0,dp(16));add(dots);
  View[] markers=new View[length];for(int i=0;i<length;i++){View dot=new View(a);LinearLayout.LayoutParams lp=new LinearLayout.LayoutParams(dp(10),dp(10));lp.setMargins(dp(6),0,dp(6),0);dots.addView(dot,lp);markers[i]=dot;}
  Runnable paint=()->{for(int i=0;i<length;i++)markers[i].setBackground(bg(i<entered.length()?GOLD:0xff353538,0,10));dots.setContentDescription("Введено "+entered.length()+" из "+length+" цифр");};paint.run();
  Runnable submit=()->{if(a.busy||g!=a.generation||!PinCrypto.complete(entered.toString(),length))return;String code=entered.toString();entered.setLength(0);paint.run();a.busy=true;a.status.setText("Разблокировка…");
   a.executor.execute(()->{try{JSONObject saved=a.vault.unlock(code);a.handler.post(()->{if(g==a.generation)a.resumeSaved(saved);});}catch(Exception e){a.handler.post(()->{if(g!=a.generation)return;a.busy=false;if(!a.vault.exists()||a.vault.remaining()==0){a.vault.clear();a.loginScreen("Лимит попыток исчерпан. Войдите заново.");}else a.status.setText("Неверный PIN. Осталось попыток: "+a.vault.remaining());});}});
  };
  String[] keys={"1","2","3","4","5","6","7","8","9",a.vault.hasBio()?"◉":"","0","⌫"};
  for(int row=0;row<4;row++){LinearLayout line=new LinearLayout(a);line.setGravity(Gravity.CENTER);for(int col=0;col<3;col++){String key=keys[row*3+col];
   Button b=button(key,false,()->{if(a.busy||g!=a.generation)return;if("⌫".equals(key)){if(entered.length()>0)entered.setLength(entered.length()-1);paint.run();}else if("◉".equals(key)){entered.setLength(0);paint.run();a.unlockMethods.biometricUnlock();}else if(!key.isEmpty()&&entered.length()<length){entered.append(key);paint.run();if(entered.length()==length)submit.run();}});
   b.setTextSize(22);b.setContentDescription("◉".equals(key)?"Отпечаток пальца":"⌫".equals(key)?"Удалить цифру":key);if(key.isEmpty())b.setVisibility(View.INVISIBLE);LinearLayout.LayoutParams lp=new LinearLayout.LayoutParams(0,dp(58),1);lp.setMargins(dp(4),dp(4),dp(4),dp(4));line.addView(b,lp);
  }panel.addView(line,new LinearLayout.LayoutParams(-1,-2));}
  add(button(a.vault.hasBio()?"Войти по отпечатку пальца":"Настроить вход по отпечатку пальца",false,()->{if(!a.busy){
   entered.setLength(0);paint.run();
   if(a.vault.hasBio())a.unlockMethods.biometricUnlock();
   else new AlertDialog.Builder(a).setTitle("Настройка отпечатка").setMessage("Введите PIN для входа, затем откройте Настройки → Включить отпечаток пальца. Отпечаток Android должен быть зарегистрирован.").setPositiveButton("Понятно",null).show();
  }}));

  if(a.vault.hasPattern())link("Графический ключ",()->{if(!a.busy){entered.setLength(0);paint.run();a.unlockMethods.patternUnlock();}});
  link("Другой аккаунт / забыли PIN",()->{if(!a.busy)new AlertDialog.Builder(a).setTitle("Удалить сохранённый вход?").setMessage("Потребуется логин и пароль. Данные на сервере сохранятся.").setNegativeButton("Отмена",null).setPositiveButton("Удалить",(d,w)->{a.vault.clear();a.loginScreen("");}).show();});
  if(a.noiseStore.pairedAddress()!=null)link("Настройки подключения",()->connectionSettings());
  else link("Подключить сервер без сертификата",()->{if(!a.busy)a.showNoisePairingEntry();});
  link("Проверить обновления · "+AppUpdate.VERSION,()->a.checkUpdate(true));
  if(message.isEmpty()&&a.vault.hasBio()){autoBio=true;if(a.visible)onResume();}
 }
 void login(String message){
  screen("Вход","Ваш умный дом",message);
  EditText address=field("Имя сервера или IP · Noise",a.noiseStore.pairedAddress()!=null?a.noiseStore.pairedAddress():a.getPreferences(0).getString("address",""),InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_URI);
  EditText name=field("Логин","",InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_NORMAL);
  EditText password=field("Пароль","",InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_PASSWORD);
  CheckBox remember=new CheckBox(a);remember.setText("Настроить быстрый вход после авторизации");remember.setTextColor(TEXT);remember.setChecked(true);add(remember);
  add(button("Войти",true,()->{
   if(a.busy)return;
   try{
    String paired=a.noiseStore.pairedAddress();
    String target=ServerAddress.loginAddress(address.getText().toString(),paired);
    if(target.startsWith("noise://")&&!target.equals(paired)){
     a.status.setText("Первое подключение: подтвердите ключ сервера. Сертификат не нужен.");
     a.showNoisePairingEntry(target);return;
    }
    String login=name.getText().toString().trim(),pass=password.getText().toString();
    if(login.isEmpty()||pass.isEmpty()){a.status.setText("Введите логин и пароль");return;}
    Api candidate=new Api(target,a);
    password.setText("");
    JSONObject data=new JSONObject().put("username",login).put("password",pass);
    a.busy=true;a.signIn(candidate,data,login,remember.isChecked(),false);
   }catch(IllegalArgumentException e){a.status.setText(e.getMessage());}
   catch(Exception e){a.status.setText("Не удалось подготовить соединение: "+e.getMessage());}
  }));
  add(button("Вход по отпечатку пальца",false,()->new AlertDialog.Builder(a).setTitle("Быстрый вход").setMessage("Первый вход требует логин и пароль. Оставьте включённым быстрый вход, создайте PIN и подтвердите отпечаток Android.").setPositiveButton("Понятно",null).show()));
  add(button("Сопрячь сервер по QR · без сертификата",false,()->a.showNoisePairingEntry()));
  center("Noise XK · шифрование без сертификата. HTTPS — только явный адрес https://",13,MUTED);
  if(a.noiseStore.pairedAddress()!=null){
   link("Публичный ключ телефона · регистрация",()->{if(!a.busy)a.showCurrentNoiseEnrollment();});
   link("Настройки подключения",()->connectionSettings());
  }
  link("Проверить обновления · "+AppUpdate.VERSION,()->a.checkUpdate(true));
 }
 void setupPin(JSONObject saved,boolean replace){
  if(a.token==null)return;int g=a.generation;
  LinearLayout form=a.vertical();form.setPadding(dp(20),dp(8),dp(20),dp(12));
  TextView hint=a.text("Выберите PIN от 4 до 8 цифр. Для повышенной защиты используйте 6–8 цифр.",14,MUTED);form.addView(hint);
  EditText first=new EditText(a),second=new EditText(a);
  for(EditText e:new EditText[]{first,second}){e.setSingleLine(true);e.setInputType(InputType.TYPE_CLASS_NUMBER|InputType.TYPE_NUMBER_VARIATION_PASSWORD);e.setFilters(new InputFilter[]{new InputFilter.LengthFilter(PinCrypto.MAX_LENGTH)});e.setSaveEnabled(false);form.addView(e);}
  first.setHint("Новый PIN");second.setHint("Повторите PIN");
  AlertDialog dialog=new AlertDialog.Builder(a).setTitle(replace?"Изменить PIN":"Настройте быстрый вход").setView(form).setNegativeButton(replace?"Отмена":"Пропустить",null).setPositiveButton("Сохранить",null).create();
  a.unlockMethods.dialog=dialog;dialog.setOnDismissListener(d->{first.setText("");second.setText("");if(a.unlockMethods.dialog==dialog)a.unlockMethods.dialog=null;if(!replace&&g==a.generation&&a.visible&&a.token!=null&&!a.busy)a.load();});
  dialog.setOnShowListener(d->dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener(view->{if(g!=a.generation||a.token==null||a.busy)return;
   String code=first.getText().toString();if(!PinCrypto.valid(code)||!code.equals(second.getText().toString())){hint.setText("Введите одинаковый PIN из 4–8 цифр.");return;}
   a.busy=true;dialog.dismiss();a.executor.execute(()->{boolean ok=false;try{if(replace)a.vault.changePin(code,saved);else a.vault.save(code,saved.getString("address"),saved.getString("username"),saved.getString("password"));ok=true;}catch(Exception e){if(!replace)a.vault.clear();}
    final boolean success=ok;a.handler.post(()->{if(g!=a.generation)return;a.busy=false;Toast.makeText(a,success?"PIN сохранён":"Не удалось сохранить PIN",Toast.LENGTH_LONG).show();if(replace)a.render();else {if(success&&!a.vault.hasBio())a.unlockMethods.offerBio(saved);else a.load();}});});
  }));dialog.show();
 }
}
