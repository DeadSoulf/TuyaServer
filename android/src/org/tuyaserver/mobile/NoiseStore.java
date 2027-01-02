package org.tuyaserver.mobile;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;
import java.net.URI;
import java.net.URLDecoder;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.security.SecureRandom;
import java.util.Arrays;
import java.util.HashMap;
import java.util.Locale;
import java.util.Map;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;
import org.json.JSONObject;

/** Device-bound, authenticated Noise pairing. Only server *public* material comes from QR. */
final class NoiseStore {
 private static final String ALIAS="TuyaServer.noise.identity.v1";
 private static final String FIELD="noise_identity_v1";
 private final SharedPreferences prefs;
 NoiseStore(Context app){
  prefs=app.getApplicationContext().getSharedPreferences("noise_pairing",Context.MODE_PRIVATE);
 }
 static final class Profile {
  final String address;
  final byte[] secret,serverPublic,clientPublic;
  Profile(String a,byte[] s,byte[] p,byte[] c){address=a;secret=s;serverPublic=p;clientPublic=c;}
  void clearSecret(){Arrays.fill(secret,(byte)0);}
 }
 static final class Pairing {
  final String address,serverKeyHex;
  Pairing(String a,String p){address=a;serverKeyHex=p;}
 }
 private static String host(String raw){
  if(raw==null||raw.isEmpty()||raw.length()>253||raw.startsWith("-")||raw.endsWith("-")||
     raw.contains("..")||!raw.matches("[a-zA-Z0-9.-]+"))throw new IllegalArgumentException("Неверное имя сервера");
  return raw.toLowerCase(Locale.ROOT);
 }
 static Pairing parseQr(String qr){
  try {
   if(qr==null||qr.length()>1024||qr.length()<100)throw new IllegalArgumentException();
   URI uri=new URI(qr.trim());
   if(!"tuya-noise".equals(uri.getScheme())||!"pair".equals(uri.getHost())||
     uri.getRawUserInfo()!=null||uri.getPort()!=-1||uri.getRawFragment()!=null||
     (uri.getRawPath()!=null&&!uri.getRawPath().isEmpty()))throw new IllegalArgumentException();
   Map<String,String> m=new HashMap<>();
   String query=uri.getRawQuery();
   if(query==null)throw new IllegalArgumentException();
   for(String item:query.split("&")){
    String[] bits=item.split("=",2);
    if(bits.length!=2||m.containsKey(bits[0]))throw new IllegalArgumentException();
    m.put(bits[0],URLDecoder.decode(bits[1],"UTF-8"));
   }
   if(m.size()!=3||!m.containsKey("host")||!m.containsKey("port")||!m.containsKey("key"))throw new IllegalArgumentException();
   String name=host(m.get("host"));
   int port=Integer.parseInt(m.get("port"));
   if(port<1||port>65535)throw new IllegalArgumentException();
   String key=m.get("key").toLowerCase(Locale.ROOT);
   if(!key.matches("[0-9a-f]{64}"))throw new IllegalArgumentException();
   return new Pairing("noise://"+name+":"+port,key);
  }catch(Exception ex){throw new IllegalArgumentException("Неверный QR-код HomeAiServer (Noise XK)");}
 }
 static String hex(byte[] src){
  StringBuilder b=new StringBuilder(src.length*2);
  for(byte item:src)b.append(String.format(Locale.ROOT,"%02x",item&255));
  return b.toString();
 }
 static byte[] unhex(String s){
  if(s==null||!s.matches("[0-9a-fA-F]{64}"))throw new IllegalArgumentException("Ключ должен содержать 64 шестнадцатеричных символа");
  byte[] out=new byte[32];for(int i=0;i<32;i++)out[i]=(byte)Integer.parseInt(s.substring(i*2,i*2+2),16);return out;
 }
 private SecretKey key(boolean create)throws Exception {
  KeyStore ks=KeyStore.getInstance("AndroidKeyStore");ks.load(null);
  if(ks.containsAlias(ALIAS))return (SecretKey)ks.getKey(ALIAS,null);
  if(!create)throw new SecurityException("Noise private key not enrolled");
  KeyGenerator gen=KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES,"AndroidKeyStore");
  gen.init(new KeyGenParameterSpec.Builder(ALIAS,KeyProperties.PURPOSE_ENCRYPT|KeyProperties.PURPOSE_DECRYPT)
    .setKeySize(256).setBlockModes(KeyProperties.BLOCK_MODE_GCM)
    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
    .setRandomizedEncryptionRequired(true).build());
  return gen.generateKey();
 }
 private void seal(Profile p)throws Exception{
  JSONObject plain=new JSONObject().put("address",p.address)
    .put("secret",hex(p.secret)).put("server",hex(p.serverPublic))
    .put("client",hex(p.clientPublic));
  byte[] bytes=plain.toString().getBytes(StandardCharsets.UTF_8);
  try {
   Cipher c=Cipher.getInstance("AES/GCM/NoPadding");c.init(Cipher.ENCRYPT_MODE,key(true));
   c.updateAAD("TuyaServer.noise.v1".getBytes(StandardCharsets.US_ASCII));
   byte[] cipher=c.doFinal(bytes),iv=c.getIV();
   if(iv.length!=12)throw new SecurityException("Unexpected IV");
   byte[] out=new byte[iv.length+cipher.length];
   System.arraycopy(iv,0,out,0,iv.length);
   System.arraycopy(cipher,0,out,iv.length,cipher.length);
   if(!prefs.edit().putString(FIELD,Base64.encodeToString(out,Base64.NO_WRAP)).commit())
    throw new SecurityException("Не удалось сохранить сопряжение");
  }finally{Arrays.fill(bytes,(byte)0);}
 }
 synchronized String connectionMode(){return prefs.getString("route_mode","auto");}
 synchronized String manualIp(){return prefs.getString("route_ip","");}
 static boolean validIp(String ip){
  if(ip==null||!ip.matches("[0-9]{1,3}(\\.[0-9]{1,3}){3}"))return false;
  for(String part:ip.split("\\."))if(Integer.parseInt(part)>255)return false;
  return true;
 }
 synchronized void setRoute(String mode,String ip){
  if(!"auto".equals(mode)&&!"domain".equals(mode)&&!"ip".equals(mode))throw new IllegalArgumentException("Неверный режим");
  if("ip".equals(mode)&&!validIp(ip))throw new IllegalArgumentException("Введите IPv4");
  prefs.edit().putString("route_mode",mode).putString("route_ip",ip).apply();
 }
 synchronized String cachedIp(String base){return base.equals(prefs.getString("route_base",""))?prefs.getString("route_cache",""):"";}
 synchronized void verifiedIp(String base,String ip){if(validIp(ip))prefs.edit().putString("route_base",base).putString("route_cache",ip).apply();}
 synchronized boolean exists(){return prefs.contains(FIELD);}
 synchronized Profile getFor(String address)throws Exception{
  if(!exists())throw new SecurityException("Сервер ещё не сопряжён");
  byte[] all=Base64.decode(prefs.getString(FIELD,""),Base64.NO_WRAP);
  if(all.length<60||all.length>2048)throw new SecurityException("Некорректные ключи");
  Cipher c=Cipher.getInstance("AES/GCM/NoPadding");
  c.init(Cipher.DECRYPT_MODE,key(false),new GCMParameterSpec(128,Arrays.copyOf(all,12)));
  c.updateAAD("TuyaServer.noise.v1".getBytes(StandardCharsets.US_ASCII));
  byte[] decoded=c.doFinal(all,12,all.length-12);
  try{
   JSONObject j=new JSONObject(new String(decoded,StandardCharsets.UTF_8));
   String expected=ServerAddress.normalize(j.getString("address"));
   if(!expected.equals(address)||!expected.startsWith("noise://"))
    throw new SecurityException("Сервер не совпадает с сопряжённым устройством");
   return new Profile(expected,unhex(j.getString("secret")),unhex(j.getString("server")),unhex(j.getString("client")));
  }finally{Arrays.fill(decoded,(byte)0);}
 }
 synchronized String pairedAddress(){
  if(!exists())return null;
  try{
   byte[] all=Base64.decode(prefs.getString(FIELD,""),Base64.NO_WRAP);
   Cipher c=Cipher.getInstance("AES/GCM/NoPadding");
   c.init(Cipher.DECRYPT_MODE,key(false),new GCMParameterSpec(128,Arrays.copyOf(all,12)));
   c.updateAAD("TuyaServer.noise.v1".getBytes(StandardCharsets.US_ASCII));
   byte[] plain=c.doFinal(all,12,all.length-12);
   try{return ServerAddress.normalize(new JSONObject(new String(plain,StandardCharsets.UTF_8)).getString("address"));}
   finally{Arrays.fill(plain,(byte)0);}
  }catch(Exception e){return null;}
 }
 synchronized String pair(String qr)throws Exception{
  Pairing data=parseQr(qr);
  if(data.address.equals(pairedAddress())){
   Profile previous=null;
   try{
    previous=getFor(data.address);
    if(java.security.MessageDigest.isEqual(previous.serverPublic,unhex(data.serverKeyHex)))return hex(previous.clientPublic);
   }catch(Exception invalidProfile){
    // Explicitly confirmed QR pairing can recover a corrupt local profile.
   }finally{if(previous!=null)previous.clearSecret();}
  }
  NoisePairing.Identity identity=NoisePairing.generate();
  try {
   byte[] pub=unhex(data.serverKeyHex);
   Profile p=new Profile(data.address,identity.privateKey,pub,identity.publicKey);
   seal(p);
   prefs.edit().remove("route_base").remove("route_cache").remove("route_ip").remove("route_mode").apply();
   return hex(identity.publicKey);
  }finally{Arrays.fill(identity.privateKey,(byte)0);}
 }
 synchronized void unlink(){
  prefs.edit().remove(FIELD).remove("route_base").remove("route_cache").remove("route_ip").remove("route_mode").commit();
  try{KeyStore ks=KeyStore.getInstance("AndroidKeyStore");ks.load(null);ks.deleteEntry(ALIAS);}
  catch(Exception ignored){}
 }
}
