#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
sdk="${ANDROID_SDK_ROOT:-${ANDROID_HOME:?Android SDK required}}"
bt="$sdk/build-tools/35.0.0"
jar="$sdk/platforms/android-35/android.jar"
test -f "$jar"
mkdir -p build/classes build/dex build/test
javac --release 8 -d build/test src/org/tuyaserver/mobile/ServerAddress.java tests/ServerAddressTest.java
java -cp build/test org.tuyaserver.mobile.ServerAddressTest
"$bt/aapt2" compile --dir res -o build/resources.zip
"$bt/aapt2" link -I "$jar" --manifest AndroidManifest.xml -R build/resources.zip --auto-add-overlay -o build/base.apk
javac --release 8 -encoding UTF-8 -cp "$jar" -d build/classes $(find src -name '*.java')
jar cf build/classes.jar -C build/classes .
"$bt/d8" --lib "$jar" --min-api 24 --output build/dex build/classes.jar
zip -j build/base.apk build/dex/classes.dex
"$bt/zipalign" -f 4 build/base.apk build/TuyaServer-unsigned.apk
# Use a separate, stable Android signing key for production builds.
if [[ -n "${TUYA_ANDROID_KEYSTORE:-}" ]]; then
 "$bt/apksigner" sign --ks "$TUYA_ANDROID_KEYSTORE" --ks-key-alias tuya --ks-pass env:TUYA_ANDROID_STOREPASS --key-pass env:TUYA_ANDROID_KEYPASS --out build/TuyaServer.apk build/TuyaServer-unsigned.apk
else
 keytool -genkeypair -keystore build/test.jks -storepass android -keypass android -alias tuya -keyalg RSA -keysize 2048 -validity 365 -dname 'CN=TuyaServer CI TEST' -noprompt
 "$bt/apksigner" sign --ks build/test.jks --ks-pass pass:android --key-pass pass:android --out build/TuyaServer-test.apk build/TuyaServer-unsigned.apk
fi
if [[ -n "${TUYA_ANDROID_KEYSTORE:-}" ]]; then apk=build/TuyaServer.apk; else apk=build/TuyaServer-test.apk; fi
"$bt/apksigner" verify --verbose --print-certs "$apk"
