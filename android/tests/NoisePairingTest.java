package org.tuyaserver.mobile;

import com.southernstorm.noise.protocol.HandshakeState;
import com.southernstorm.noise.protocol.CipherStatePair;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import javax.crypto.BadPaddingException;

public final class NoisePairingTest {
 static void require(boolean v){if(!v)throw new AssertionError();}
 public static void main(String[] args)throws Exception {
  NoisePairing.Identity server=NoisePairing.generate(),client=NoisePairing.generate();
  HandshakeState a=NoisePairing.initiate(client.privateKey,server.publicKey);
  HandshakeState b=NoisePairing.accept(server.privateKey);
  byte[] wire=new byte[4096],plain=new byte[4096],empty=new byte[0];
  try{NoisePairing.verifyRemoteClient(b,client.publicKey);throw new AssertionError();}catch(SecurityException expected){}
  int n=a.writeMessage(wire,0,empty,0,0);require(b.readMessage(wire,0,n,plain,0)==0);
  n=b.writeMessage(wire,0,empty,0,0);require(a.readMessage(wire,0,n,plain,0)==0);
  n=a.writeMessage(wire,0,empty,0,0);require(b.readMessage(wire,0,n,plain,0)==0);
  NoisePairing.verifyRemoteClient(b,client.publicKey);
  byte[] fake=new byte[32];Arrays.fill(fake,(byte)0x55);
  try{NoisePairing.verifyRemoteClient(b,fake);throw new AssertionError();}catch(SecurityException expected){}
  CipherStatePair ct=a.split(),st=b.split();
  byte[] p="integrity and replay".getBytes(StandardCharsets.UTF_8);
  n=ct.getSender().encryptWithAd(null,p,0,wire,0,p.length);
  int m=st.getReceiver().decryptWithAd(null,wire,0,plain,0,n);
  require(Arrays.equals(Arrays.copyOf(plain,m),p));
  try{st.getReceiver().decryptWithAd(null,wire,0,plain,0,n);throw new AssertionError("replay");}catch(BadPaddingException expected){}
  // Complete independent handshake with a wrong server pin must fail.
  HandshakeState wrong=NoisePairing.initiate(client.privateKey,fake);
  HandshakeState correct=NoisePairing.accept(server.privateKey);
  try {
   n=wrong.writeMessage(wire,0,empty,0,0);
   correct.readMessage(wire,0,n,plain,0);
   n=correct.writeMessage(wire,0,empty,0,0);
   wrong.readMessage(wire,0,n,plain,0);
   throw new AssertionError("wrong pin accepted");
  }catch(BadPaddingException expected){ /* XK authenticates the server in the first flight. */ }
  a.destroy();b.destroy();wrong.destroy();correct.destroy();ct.destroy();st.destroy();
  Arrays.fill(client.privateKey,(byte)0);Arrays.fill(server.privateKey,(byte)0);
  System.out.println("Noise pairing handshake and replay tests PASS");
 }
}
