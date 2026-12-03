package org.tuyaserver.mobile;

import com.southernstorm.noise.protocol.HandshakeState;
import com.southernstorm.noise.protocol.DHState;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Arrays;

/**
 * Inert cryptographic adapter for a future certificate-free TuyaServer channel.
 * Does not create sockets, store secrets or bypass the existing HTTPS API.
 * The server static public key MUST be verified out-of-band (QR pairing).
 */
final class NoisePairing {
 static final String PROTOCOL="Noise_XK_25519_ChaChaPoly_SHA256";
 private static final byte[] PROLOGUE="TuyaServer/Noise-v1".getBytes(StandardCharsets.US_ASCII);
 static final int KEY_SIZE=32;

 static final class Identity {
  final byte[] privateKey, publicKey;
  Identity(byte[] priv,byte[] pub){privateKey=priv;publicKey=pub;}
 }
 static Identity generate()throws Exception {
  HandshakeState h=new HandshakeState(PROTOCOL,HandshakeState.INITIATOR);
  DHState k=h.getLocalKeyPair();
  k.generateKeyPair();
  byte[] priv=new byte[KEY_SIZE],pub=new byte[KEY_SIZE];
  k.getPrivateKey(priv,0);k.getPublicKey(pub,0);
  h.destroy();
  return new Identity(priv,pub);
 }
 static HandshakeState initiate(byte[] privateKey,byte[] pairedServerPublic)throws Exception {
  requireKey(privateKey);requireKey(pairedServerPublic);
  HandshakeState h=new HandshakeState(PROTOCOL,HandshakeState.INITIATOR);
  h.getLocalKeyPair().setPrivateKey(privateKey,0);
  h.getRemotePublicKey().setPublicKey(pairedServerPublic,0);
  h.setPrologue(PROLOGUE,0,PROLOGUE.length);
  h.start();return h;
 }
 static HandshakeState accept(byte[] privateKey)throws Exception {
  requireKey(privateKey);
  HandshakeState h=new HandshakeState(PROTOCOL,HandshakeState.RESPONDER);
  h.getLocalKeyPair().setPrivateKey(privateKey,0);
  h.setPrologue(PROLOGUE,0,PROLOGUE.length);
  h.start();return h;
 }
 static void verifyRemoteClient(HandshakeState h,byte[] allowedClientPublic)throws Exception {
  requireKey(allowedClientPublic);
  if(h.getAction()!=HandshakeState.SPLIT && h.getAction()!=HandshakeState.COMPLETE)throw new SecurityException("Handshake incomplete");
  byte[] actual=new byte[KEY_SIZE];
  h.getRemotePublicKey().getPublicKey(actual,0);
  if(!MessageDigest.isEqual(actual,allowedClientPublic))throw new SecurityException("Device not enrolled");
  Arrays.fill(actual,(byte)0);
 }
 static void requireKey(byte[] key){if(key==null||key.length!=KEY_SIZE)throw new IllegalArgumentException("Noise key must have 32 bytes");}
}
