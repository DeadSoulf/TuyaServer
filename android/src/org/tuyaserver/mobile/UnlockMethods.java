package org.tuyaserver.mobile;
import android.app.AlertDialog;
import android.content.*;
import android.hardware.fingerprint.FingerprintManager;
import android.hardware.biometrics.BiometricPrompt;
import android.os.*;
import android.text.InputType;
import android.view.*;
import android.widget.*;
import org.json.JSONObject;
import javax.crypto.Cipher;
import java.util.concurrent.Executor;

/** Alternate unlock methods require a valid existing PIN for enrollment. */
final class UnlockMethods{
 final MainActivity a;CancellationSignal cancellation;AlertDialog dialog;int serial=0;final BiometricAttempt bioAttempt=new BiometricAttempt();
 UnlockMethods(MainActivity a){this.a=a;}
 boolean valid(int g,int n){return a.generation==g&&serial==n&&!a.isFinishing()&&!a.isDestroyed()&&a.visible;}
 void cancel(){serial++;bioAttempt.cancel();if(cancellation!=null){cancellation.cancel();cancellation=null;}if(dialog!=null){dialog.dismiss();dialog=null;}}
 void message(String s){if(a.status!=null)a.status.setText(s);Toast.makeText(a,s,Toast.LENGTH_LONG).show();}
 void addButtons(LinearLayout root){
  if(a.vault.hasBio())root.addView(a.button("Войти по отпечатку пальца",()->biometricUnlock()));
  if(a.vault.hasPattern())root.addView(a.button("Войти по графическому ключу",()->patternUnlock()));
 }
 void settings(){
  if(a.busy||a.token==null)return;
  if(!a.vault.exists()){message("Сначала включите запоминание входа с PIN.");return;}
  String[] labels={a.vault.hasBio()?"Отключить биометрию":"Включить отпечаток пальца",a.vault.hasPattern()?"Изменить графический ключ":"Настроить графический ключ",a.vault.hasPattern()?"Удалить графический ключ":"Закрыть","Изменить PIN-код"};
  dialog=new AlertDialog.Builder(a).setTitle("Способы входа").setItems(labels,(d,w)->{
   if(w==0){if(a.vault.hasBio())withPin(saved->{a.vault.removeBio();message("Биометрия отключена");a.render();});else withPin(saved->enrollBio(saved));}
   else if(w==1)patternEnroll();
   else if(w==2&&a.vault.hasPattern())withPin(saved->{a.vault.removePattern();message("Графический ключ удалён");a.render();});
   else if(w==3)withPin(saved->a.authScreens.setupPin(saved,true));
  }).setNegativeButton("Закрыть",null).create();dialog.show();
 }
 interface Saved{void use(JSONObject saved);}
 void withPin(Saved cb){
  if(a.busy||a.token==null)return;
  EditText input=new EditText(a);input.setInputType(InputType.TYPE_CLASS_NUMBER|InputType.TYPE_NUMBER_VARIATION_PASSWORD);input.setFilters(new android.text.InputFilter[]{new android.text.InputFilter.LengthFilter(a.vault.pinLength())});input.setSaveEnabled(false);input.setHint("Текущий PIN");
  int g=a.generation,n=++serial;
  dialog=new AlertDialog.Builder(a).setTitle("Подтвердите текущий PIN").setView(input).setNegativeButton("Отмена",null).setPositiveButton("Подтвердить",(d,w)->{
   String pin=input.getText().toString();input.setText("");if(!valid(g,n)||a.busy)return;
   if(!PinCrypto.complete(pin,a.vault.pinLength())){message("Введите PIN из "+a.vault.pinLength()+" цифр");return;}
   a.busy=true;a.executor.execute(()->{try{JSONObject saved=a.vault.unlock(pin);a.handler.post(()->{if(!valid(g,n))return;a.busy=false;cb.use(saved);});}
    catch(Exception e){a.handler.post(()->{if(!valid(g,n))return;a.busy=false;failed();});}});
  }).create();dialog.show();
 }
 void failed(){if(!a.vault.exists()||a.vault.remaining()==0){a.vault.clear();a.loginScreen("Лимит попыток исчерпан. Войдите заново.");}else message("Неверный ключ или хранилище недоступно. Осталось попыток: "+a.vault.remaining());}
 void patternEnroll(){draw("Придумайте графический ключ",first->draw("Повторите графический ключ",second->{
  if(!first.equals(second)){message("Ключи не совпали. Настройте заново.");return;}
  withPin(saved->{int g=a.generation,n=serial;a.busy=true;a.executor.execute(()->{try{a.vault.savePattern(first,saved);a.handler.post(()->{if(valid(g,n)){a.busy=false;message("Графический ключ включён");a.render();}});}catch(Exception e){a.handler.post(()->{if(valid(g,n)){a.busy=false;message("Не удалось сохранить ключ");}});}});});
 }));}
 interface Code{void use(String p);}
 void draw(String title,Code callback){
  if(a.busy)return;int g=a.generation,n=++serial;
  LinearLayout panel=a.vertical();panel.setPadding(a.dp(16),a.dp(12),a.dp(16),a.dp(12));TextView hint=a.text("Соедините не менее пяти точек",15,MainActivity.MUTED);panel.addView(hint);
  PatternView view=new PatternView(a,code->{if(!valid(g,n))return;if(!PatternCode.valid(code)){hint.setText("Нужно минимум 5 точек. Повторите.");return;}if(dialog!=null)dialog.dismiss();callback.use(code);});
  panel.addView(view,new LinearLayout.LayoutParams(-1,a.dp(270)));
  dialog=new AlertDialog.Builder(a).setTitle(title).setView(panel).setNegativeButton("Отмена",null).create();dialog.show();
 }
 void patternUnlock(){draw("Графический ключ",code->{
  if(a.busy||a.token!=null)return;int g=a.generation,n=serial;a.busy=true;
  a.executor.execute(()->{try{JSONObject saved=a.vault.unlockPattern(code);a.handler.post(()->{if(valid(g,n))a.resumeSaved(saved);});}catch(Exception e){a.handler.post(()->{if(valid(g,n)){a.busy=false;failed();}});}});
 });}
 void offerBio(JSONObject saved){
  if(a.token==null||a.busy||!a.visible||!a.vault.exists())return;
  if(!bioAvailable()){a.load();return;}
  int g=a.generation;
  dialog=new AlertDialog.Builder(a).setTitle("Вход по отпечатку пальца").setMessage("Включить быстрый вход с подтверждением отпечатка Android? PIN останется резервным способом входа.").setNegativeButton("Позже",(d,w)->{if(g==a.generation)a.load();}).setPositiveButton("Включить",(d,w)->{if(g==a.generation&&a.token!=null&&!a.busy)enrollBio(saved);}).setOnCancelListener(d->{if(g==a.generation)a.load();}).create();dialog.show();
 }
 boolean bioAvailable(){
  try{
   if(Build.VERSION.SDK_INT>=30){
    android.hardware.biometrics.BiometricManager m=a.getSystemService(android.hardware.biometrics.BiometricManager.class);
    return m!=null&&m.canAuthenticate(android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG)==android.hardware.biometrics.BiometricManager.BIOMETRIC_SUCCESS;
   }
   FingerprintManager f=(FingerprintManager)a.getSystemService(Context.FINGERPRINT_SERVICE);return f!=null&&f.isHardwareDetected()&&f.hasEnrolledFingerprints();
  }catch(Exception e){return false;}
 }
 void enableBio(){
  if(a.token==null||a.busy)return;
  if(!a.vault.exists()){message("Войдите с логином и паролем и настройте PIN, затем включите отпечаток.");return;}
  if(!bioAvailable()){message("Добавьте отпечаток пальца и блокировку экрана в настройках Android.");return;}
  if(a.vault.hasBio()){message("Отпечаток уже включён. Заблокируйте приложение для проверки.");return;}
  withPin(this::enrollBio);
 }
 void enrollBio(JSONObject saved){
  if(!bioAvailable()){message("Настройте сильную биометрию и блокировку экрана в Android. PIN остаётся доступен.");if(a.token!=null)a.load();return;}
  try{Cipher c=a.vault.prepareBioEnroll();authenticate(c,"Включение отпечатка пальца",authenticated->{try{a.vault.finishBioEnroll(authenticated,saved);message("Биометрия включена");a.load();}catch(Exception e){a.vault.removeBio();message("Не удалось сохранить биометрический вход");}});}
  catch(Exception e){message("Биометрия недоступна. Настройте отпечаток и блокировку экрана в Android.");if(a.token!=null)a.load();}
 }
 void biometricUnlock(){
  if(a.busy||a.token!=null)return;
  if(!bioAvailable()){message("Биометрия сейчас недоступна. Войдите по PIN.");return;}
  try{Cipher c=a.vault.prepareBioUnlock();authenticate(c,"Вход в HomeAiServer",authenticated->{try{a.resumeSaved(a.vault.finishBioUnlock(authenticated));}catch(Exception e){message("Биометрический ключ недоступен. Войдите по PIN.");}});}
  catch(Exception e){message("Биометрия недоступна или изменена. Войдите по PIN и настройте её повторно.");}
 }
 // System BiometricPrompt can transiently pause the Activity. A terminal
 // callback belongs to the current request even during that pause, but
 // credentials must not be used until the same Activity resumes.
 interface Authenticated{void use(Cipher c);}
 boolean bioCurrent(int g,int n){return a.generation==g&&serial==n&&!a.isFinishing()&&!a.isDestroyed();}
 void onResume(){bioAttempt.resume(a.generation,serial);}
 void terminal(int g,int n,Runnable action){
  if(!bioCurrent(g,n))return;
  bioAttempt.complete(g,n,a.visible,()->{
   if(!bioCurrent(g,n)||!a.visible)return;
   a.busy=false;cancellation=null;serial++;
   if(dialog!=null){AlertDialog old=dialog;dialog=null;old.dismiss();}
   action.run();
  });
 }
 void authenticate(Cipher c,String title,Authenticated success){
  if(!a.visible||a.isFinishing()||a.isDestroyed())return;
  int g=a.generation,n=++serial;CancellationSignal signal=new CancellationSignal();cancellation=signal;a.busy=true;bioAttempt.begin(g,n);
  Runnable cancelled=()->terminal(g,n,()->{if(a.token!=null)a.load();});
  java.util.function.Consumer<String> error=detail->terminal(g,n,()->{message(detail);if(a.token!=null)a.load();});
  java.util.function.Consumer<Cipher> authenticated=actual->terminal(g,n,()->{
   // Use precisely the Cipher authenticated by Android. No fallback to
   // unauthenticated decryption and no login based on a boolean alone.
   if(actual==c)success.use(actual);
   else{message("Биометрический ключ не подтверждён. Используйте PIN.");if(a.token!=null)a.load();}
  });
  if(Build.VERSION.SDK_INT>=28){
   try{
    BiometricPrompt.Builder b=new BiometricPrompt.Builder(a).setTitle(title).setSubtitle("Подтвердите биометрию Android").setNegativeButton("Отмена",a::runOnUiThread,(d,w)->cancelled.run());
    if(Build.VERSION.SDK_INT>=30)b.setAllowedAuthenticators(android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG);
    b.build().authenticate(new BiometricPrompt.CryptoObject(c),signal,a::runOnUiThread,new BiometricPrompt.AuthenticationCallback(){
     @Override public void onAuthenticationSucceeded(BiometricPrompt.AuthenticationResult r){authenticated.accept(r.getCryptoObject()==null?null:r.getCryptoObject().getCipher());}
     @Override public void onAuthenticationError(int code,CharSequence reason){error.accept("Биометрия: "+reason);}
    });return;
   }catch(Exception e){error.accept("Не удалось запустить биометрический диалог. Используйте PIN.");return;}
  }
  FingerprintManager manager=(FingerprintManager)a.getSystemService(Context.FINGERPRINT_SERVICE);
  try{
   if(manager==null||!manager.isHardwareDetected()||!manager.hasEnrolledFingerprints()){error.accept("Настройте отпечаток в Android");return;}
   dialog=new AlertDialog.Builder(a).setTitle(title).setMessage("Приложите палец к датчику").setNegativeButton("Отмена",(d,w)->{cancelled.run();signal.cancel();}).setOnCancelListener(d->{cancelled.run();signal.cancel();}).create();dialog.show();
   manager.authenticate(new FingerprintManager.CryptoObject(c),signal,0,new FingerprintManager.AuthenticationCallback(){
    @Override public void onAuthenticationSucceeded(FingerprintManager.AuthenticationResult r){authenticated.accept(r.getCryptoObject()==null?null:r.getCryptoObject().getCipher());}
    @Override public void onAuthenticationError(int code,CharSequence reason){error.accept("Отпечаток: "+reason);}
   },a.handler);
  }catch(Exception e){error.accept("Отпечаток недоступен. Используйте PIN.");}
 }
}
