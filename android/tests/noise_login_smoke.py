#!/usr/bin/env python3
"""Source contract: ordinary login is direct HTTPS, legacy Noise remains explicit."""
from pathlib import Path
root=Path(__file__).resolve().parents[1]
src=root/'src/org/tuyaserver/mobile'
auth=(src/'AuthScreens.java').read_text()
activity=(src/'MainActivity.java').read_text()
store=(src/'NoiseStore.java').read_text()
api=(src/'Api.java').read_text()
tls=(src/'ServerTls.java').read_text()
live=(src/'LiveDataSource.java').read_text()
update=(src/'AppUpdate.java').read_text()
address=(src/'ServerAddress.java').read_text()
login=auth[auth.index('void login(String message)'):auth.index('void setupPin(JSONObject')]
assert 'ServerAddress.normalize(address.getText().toString())' in login
assert 'a.showNoisePairingEntry(' not in login and 'Сопрячь сервер' not in login
assert 'target.startsWith("noise://")&&!target.equals(paired)' in login
assert login.index('new Api(target,a)') < login.index('a.signIn(candidate')
assert '"https://"+raw' in address
assert 'MessageDigest.isEqual(pin,MessageDigest.getInstance("SHA-256").digest(leaf.getPublicKey().getEncoded()))' in tls
assert 'leaf.checkValidity()' in tls and 'leaf.verify(leaf.getPublicKey())' in tls
assert 'platform.checkServerTrusted(chain,authType)' in tls
assert 'trustManager(local).checkServerTrusted(chain,authType)' in tls
assert 'setHostnameVerifier' not in tls and 'setDefaultSSLSocketFactory' not in tls
assert api.count('ServerTls.open(')==3 and 'ServerTls.open(api.base+path)' in live
assert 'ServerTls' not in update and 'setSSLSocketFactory' not in update
assert 'new NoiseStore(context)' in api and 'noise.getFor(base)' in api
assert 'android:usesCleartextTraffic="false"' in (root/'AndroidManifest.xml').read_text()
print('DIRECT LOGIN PASS: no pairing in login, restricted TLS trust, all server paths, separate updater, legacy Noise retained')
