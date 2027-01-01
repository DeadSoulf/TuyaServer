#!/usr/bin/env python3
"""Source contract for login routing before any credentials leave the phone."""
from pathlib import Path
root=Path(__file__).resolve().parents[1]
src=root/'src/org/tuyaserver/mobile'
auth=(src/'AuthScreens.java').read_text()
activity=(src/'MainActivity.java').read_text()
store=(src/'NoiseStore.java').read_text()
api=(src/'Api.java').read_text()
address=(src/'ServerAddress.java').read_text()
login=auth[auth.index('void login(String message)'):auth.index('void login(String message)')+4500]
assert 'ServerAddress.loginAddress(' in login
guard=login.index('if(target.startsWith("noise://")&&!target.equals(paired))')
assert guard < login.index('a.showNoisePairingEntry(target);return;') < login.index('new Api(target,a)') < login.index('a.signIn(candidate')
assert 'expectedAddress!=null&&!expectedAddress.equals(p.address)' in activity
assert activity.index('expectedAddress!=null&&!expectedAddress.equals(p.address)') < activity.index('noiseStore.pair(qr)')
assert 'MessageDigest.isEqual(previous.serverPublic,unhex(data.serverKeyHex))' in store
assert 'return hex(previous.clientPublic)' in store
assert 'profile.clearSecret()' in activity
assert 'Публичный ключ телефона · регистрация' in auth
assert 'new NoiseStore(context)' in api and 'noise.getFor(base)' in api
assert 'raw.contains("://")' in address and 'return normalize("noise://"+name+' in address
assert 'setDefaultHostnameVerifier' not in api and 'setSSLSocketFactory' not in api
assert 'android:usesCleartextTraffic="false"' in (root/'AndroidManifest.xml').read_text()
print('NOISE LOGIN PASS: pairing before credentials, endpoint bound, idempotent key, copy, no TLS bypass')
