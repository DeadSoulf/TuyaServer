package org.tuyaserver.mobile;
import android.content.*;
import android.security.keystore.*;
import android.os.Build;
import android.util.Base64;
import org.json.JSONObject;
import java.security.*;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import javax.crypto.*;
import javax.crypto.spec.GCMParameterSpec;

/** PIN/pattern envelopes and an independent per-use authenticated biometric key. */
final class LoginVault {
 private static final String ALIAS="TuyaServer.login.v1",BIO_ALIAS="TuyaServer.biometric.v1",BLOB="encrypted_login",PATTERN="encrypted_pattern",BIO="encrypted_biometric",TRIES="attempts",PIN_LENGTH="pin_length";
 final SharedPreferences prefs;
 LoginVault(Context c){prefs=c.getSharedPreferences("secure_login",Context.MODE_PRIVATE);}
 synchronized boolean exists(){return prefs.contains(BLOB);}
 synchronized boolean hasPattern(){return exists()&&prefs.contains(PATTERN);}
 synchronized boolean hasBio(){return exists()&&prefs.contains(BIO);}
 synchronized int pinLength(){return PinCrypto.pinLength(prefs.getInt(PIN_LENGTH,PinCrypto.LEGACY_LENGTH));}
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
 private byte[] encode(JSONObject saved)throws Exception{
  byte[] data=saved.toString().getBytes(StandardCharsets.UTF_8);
  if(data.length<1||data.length>4096){Arrays.fill(data,(byte)0);throw new GeneralSecurityException("Length");}return data;
 }
 private String pack(Cipher c,byte[] data)throws Exception{
  byte[] iv=c.getIV(),enc=c.doFinal(data);if(iv.length!=12)throw new GeneralSecurityException("IV");
  byte[] all=new byte[12+enc.length];System.arraycopy(iv,0,all,0,12);System.arraycopy(enc,0,all,12,enc.length);
  return Base64.encodeToString(all,Base64.NO_WRAP);
 }
 private byte[] blob(String key,int min,int max)throws Exception{
  byte[] all=Base64.decode(prefs.getString(key,""),Base64.NO_WRAP);if(all.length<min||all.length>max)throw new GeneralSecurityException("Length");return all;
 }
 private void envelope(String slot,String secret,JSONObject saved)throws Exception{
  byte[] data=encode(saved),inner=null;
  try{
   inner=PinCrypto.seal(secret,data);Cipher c=Cipher.getInstance("AES/GCM/NoPadding");c.init(Cipher.ENCRYPT_MODE,deviceKey(true));c.updateAAD(PinCrypto.AAD);
   SharedPreferences.Editor edit=prefs.edit().putString(slot,pack(c,inner)).putInt(TRIES,0);
   if(BLOB.equals(slot))edit.putInt(PIN_LENGTH,secret.length());
   if(!edit.commit())throw new GeneralSecurityException("Storage");
  }finally{Arrays.fill(data,(byte)0);if(inner!=null)Arrays.fill(inner,(byte)0);}
 }
 synchronized void save(String pin,String base,String username,String password)throws Exception{
  if(!PinCrypto.valid(pin))throw new GeneralSecurityException("PIN");
  envelope(BLOB,pin,new JSONObject().put("address",base).put("username",username).put("password",password));
  removePattern();removeBio();
 }
 synchronized void changePin(String pin,JSONObject saved)throws Exception{
  if(!exists()||!PinCrypto.valid(pin))throw new GeneralSecurityException("PIN");
  envelope(BLOB,pin,saved);
 }
 synchronized void savePattern(String pattern,JSONObject saved)throws Exception{
  if(!exists()||!PatternCode.valid(pattern))throw new GeneralSecurityException("Pattern");
  envelope(PATTERN,"pattern:"+pattern,saved);
 }
 synchronized JSONObject unlock(String pin)throws Exception{
  if(!PinCrypto.complete(pin,pinLength()))throw new GeneralSecurityException("PIN");return unlockEnvelope(BLOB,pin);
 }
 synchronized JSONObject unlockPattern(String pattern)throws Exception{
  if(!PatternCode.valid(pattern))throw new GeneralSecurityException("Pattern");return unlockEnvelope(PATTERN,"pattern:"+pattern);
 }
 private JSONObject unlockEnvelope(String slot,String secret)throws Exception{
  if(!exists()||!prefs.contains(slot)||remaining()==0)throw new GeneralSecurityException("Unavailable");
  int n=prefs.getInt(TRIES,0)+1;
  if(!prefs.edit().putInt(TRIES,n).commit())throw new GeneralSecurityException("Storage");
  byte[] inner=null,plain=null;
  try{
   byte[] all=blob(slot,73,4200);
   Cipher c=Cipher.getInstance("AES/GCM/NoPadding");c.init(Cipher.DECRYPT_MODE,deviceKey(false),new GCMParameterSpec(128,Arrays.copyOf(all,12)));c.updateAAD(PinCrypto.AAD);
   inner=c.doFinal(all,12,all.length-12);plain=PinCrypto.open(secret,inner);
   JSONObject result=new JSONObject(new String(plain,StandardCharsets.UTF_8));
   if(!prefs.edit().putInt(TRIES,0).commit())throw new GeneralSecurityException("Storage");return result;
  }catch(Exception e){if(n>=5)clear();throw e;}
  finally{if(inner!=null)Arrays.fill(inner,(byte)0);if(plain!=null)Arrays.fill(plain,(byte)0);}
 }
 synchronized void removePattern(){prefs.edit().remove(PATTERN).commit();}
 synchronized void removeBio(){try{store().deleteEntry(BIO_ALIAS);}catch(Exception ignored){}prefs.edit().remove(BIO).commit();}
 // A fresh key must be authorized by a strong biometric for every encryption/decryption.
 synchronized Cipher prepareBioEnroll()throws Exception{
  if(!exists())throw new GeneralSecurityException("No saved login");
  removeBio();
  KeyGenerator g=KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES,"AndroidKeyStore");
  KeyGenParameterSpec.Builder b=new KeyGenParameterSpec.Builder(BIO_ALIAS,KeyProperties.PURPOSE_ENCRYPT|KeyProperties.PURPOSE_DECRYPT)
   .setKeySize(256).setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
   .setRandomizedEncryptionRequired(true).setUserAuthenticationRequired(true).setInvalidatedByBiometricEnrollment(true);
  if(Build.VERSION.SDK_INT>=30)b.setUserAuthenticationParameters(0,KeyProperties.AUTH_BIOMETRIC_STRONG);else b.setUserAuthenticationValidityDurationSeconds(-1);
  g.init(b.build());Cipher c=Cipher.getInstance("AES/GCM/NoPadding");c.init(Cipher.ENCRYPT_MODE,g.generateKey());return c;
 }
 synchronized void finishBioEnroll(Cipher c,JSONObject saved)throws Exception{
  if(!exists())throw new GeneralSecurityException("No saved login");byte[] data=encode(saved);
  try{c.updateAAD(PinCrypto.AAD);if(!prefs.edit().putString(BIO,pack(c,data)).commit())throw new GeneralSecurityException("Storage");}finally{Arrays.fill(data,(byte)0);}
 }
 synchronized Cipher prepareBioUnlock()throws Exception{
  if(!hasBio()||remaining()==0)throw new GeneralSecurityException("Unavailable");
  byte[] all=blob(BIO,29,4124);Key k=store().getKey(BIO_ALIAS,null);if(k==null)throw new GeneralSecurityException("Missing key");
  Cipher c=Cipher.getInstance("AES/GCM/NoPadding");c.init(Cipher.DECRYPT_MODE,k,new GCMParameterSpec(128,Arrays.copyOf(all,12)));return c;
 }
 synchronized JSONObject finishBioUnlock(Cipher c)throws Exception{
  if(!hasBio()||remaining()==0)throw new GeneralSecurityException("Unavailable");byte[] all=blob(BIO,29,4124),plain=null;
  try{c.updateAAD(PinCrypto.AAD);plain=c.doFinal(all,12,all.length-12);JSONObject saved=new JSONObject(new String(plain,StandardCharsets.UTF_8));if(!prefs.edit().putInt(TRIES,0).commit())throw new GeneralSecurityException("Storage");return saved;}
  finally{if(plain!=null)Arrays.fill(plain,(byte)0);}
 }
 synchronized void clear(){try{store().deleteEntry(ALIAS);store().deleteEntry(BIO_ALIAS);}catch(Exception ignored){}prefs.edit().clear().commit();}
}
