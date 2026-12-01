package org.tuyaserver.mobile;
import android.content.*;
import android.security.keystore.*;
import android.util.Base64;
import org.json.JSONObject;
import java.security.*;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import javax.crypto.*;
import javax.crypto.spec.GCMParameterSpec;

/** Encrypted reusable login, scoped to app installation and PIN. No plaintext on disk. */
final class LoginVault {
 private static final String ALIAS="TuyaServer.login.v1",BLOB="encrypted_login",TRIES="attempts";
 final SharedPreferences prefs;
 LoginVault(Context c){prefs=c.getSharedPreferences("secure_login",Context.MODE_PRIVATE);}
 synchronized boolean exists(){return prefs.contains(BLOB);}
 synchronized int remaining(){return Math.max(0,5-prefs.getInt(TRIES,0));}
 private KeyStore store()throws Exception{KeyStore k=KeyStore.getInstance("AndroidKeyStore");k.load(null);return k;}
 private Key deviceKey(boolean create)throws Exception{
  KeyStore k=store();
  if(!k.containsAlias(ALIAS)){
   if(!create)throw new GeneralSecurityException("Missing key");
   KeyGenerator g=KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES,"AndroidKeyStore");
   g.init(new KeyGenParameterSpec.Builder(ALIAS,KeyProperties.PURPOSE_ENCRYPT|KeyProperties.PURPOSE_DECRYPT).setKeySize(256).setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).setRandomizedEncryptionRequired(true).build());
   return g.generateKey();
  }return k.getKey(ALIAS,null);
 }
 synchronized void save(String pin,String base,String username,String password)throws Exception{
  byte[] data=new JSONObject().put("address",base).put("username",username).put("password",password).toString().getBytes(StandardCharsets.UTF_8),inner=null;
  try{
   inner=PinCrypto.seal(pin,data);Cipher c=Cipher.getInstance("AES/GCM/NoPadding");c.init(Cipher.ENCRYPT_MODE,deviceKey(true));c.updateAAD(PinCrypto.AAD);
   byte[] iv=c.getIV(),enc=c.doFinal(inner);if(iv.length!=12)throw new GeneralSecurityException("IV");
   byte[] all=new byte[12+enc.length];System.arraycopy(iv,0,all,0,12);System.arraycopy(enc,0,all,12,enc.length);
   if(!prefs.edit().putString(BLOB,Base64.encodeToString(all,Base64.NO_WRAP)).putInt(TRIES,0).commit())throw new GeneralSecurityException("Storage");
  }finally{Arrays.fill(data,(byte)0);if(inner!=null)Arrays.fill(inner,(byte)0);}
 }
 synchronized JSONObject unlock(String pin)throws Exception{
  if(!exists()||remaining()==0||!PinCrypto.valid(pin))throw new GeneralSecurityException("PIN unavailable");
  int n=prefs.getInt(TRIES,0)+1;
  // Count before decryption, including if app is killed mid-attempt.
  if(!prefs.edit().putInt(TRIES,n).commit())throw new GeneralSecurityException("Storage");
  byte[] inner=null,plain=null;
  try{
   byte[] all=Base64.decode(prefs.getString(BLOB,""),Base64.NO_WRAP);
   if(all.length<73||all.length>4200)throw new GeneralSecurityException("Length");
   Cipher c=Cipher.getInstance("AES/GCM/NoPadding");c.init(Cipher.DECRYPT_MODE,deviceKey(false),new GCMParameterSpec(128,Arrays.copyOf(all,12)));c.updateAAD(PinCrypto.AAD);
   inner=c.doFinal(all,12,all.length-12);plain=PinCrypto.open(pin,inner);
   JSONObject result=new JSONObject(new String(plain,StandardCharsets.UTF_8));
   if(!prefs.edit().putInt(TRIES,0).commit())throw new GeneralSecurityException("Storage");return result;
  }catch(Exception e){if(n>=5)clear();throw e;}
  finally{if(inner!=null)Arrays.fill(inner,(byte)0);if(plain!=null)Arrays.fill(plain,(byte)0);}
 }
 synchronized void clear(){
  // Removing the device key makes the old encrypted record unusable.
  try{store().deleteEntry(ALIAS);}catch(Exception ignored){}
  prefs.edit().clear().commit();
 }
}
