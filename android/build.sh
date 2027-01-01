#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
echo '=== Android regression checks ==='
bash tests/gradle_retry_test.sh
python3 tests/map_viewer_smoke.py
python3 tests/camera_sync_smoke.py
python3 tests/noise_login_smoke.py
python3 tests/edge_binding_smoke.py
sdk="${ANDROID_SDK_ROOT:-${ANDROID_HOME:?Android SDK required}}"
bt="$sdk/build-tools/35.0.0"
jar="$sdk/platforms/android-35/android.jar"
test -f "$jar"
rm -rf build/classes build/dex build/test
mkdir -p build/classes build/dex build/test
noise_src=$(find vendor/noise-java/src/main/java -name '*.java')
javac --release 8 -encoding UTF-8 -d build/test $noise_src src/org/tuyaserver/mobile/NoisePairing.java tests/NoisePairingTest.java src/org/tuyaserver/mobile/NoiseFrameReader.java tests/NoiseFrameReaderTest.java src/org/tuyaserver/mobile/ServerAddress.java tests/ServerAddressTest.java tests/PlatformTlsTest.java src/org/tuyaserver/mobile/ServerTls.java tests/ServerTlsTest.java src/org/tuyaserver/mobile/UpdatePolicy.java tests/UpdatePolicyTest.java src/org/tuyaserver/mobile/PinCrypto.java tests/PinCryptoTest.java src/org/tuyaserver/mobile/WeekUsage.java tests/WeekUsageTest.java src/org/tuyaserver/mobile/PatternCode.java tests/PatternCodeTest.java src/org/tuyaserver/mobile/UiLayout.java tests/UiLayoutTest.java src/org/tuyaserver/mobile/TileOrder.java tests/TileOrderTest.java src/org/tuyaserver/mobile/TileTemperature.java tests/TileTemperatureTest.java src/org/tuyaserver/mobile/ArtworkProfile.java tests/ArtworkProfileTest.java src/org/tuyaserver/mobile/BiometricAttempt.java tests/BiometricAttemptTest.java src/org/tuyaserver/mobile/EventReplayCursor.java tests/EventReplayCursorTest.java src/org/tuyaserver/mobile/SnapshotRefresh.java tests/SnapshotRefreshTest.java src/org/tuyaserver/mobile/VideoWindow.java tests/VideoWindowTest.java src/org/tuyaserver/mobile/ArchiveRange.java tests/ArchiveRangeTest.java src/org/tuyaserver/mobile/LivePolicy.java tests/LivePolicyTest.java src/org/tuyaserver/mobile/AuthAttempt.java tests/AuthAttemptTest.java src/org/tuyaserver/mobile/RefreshSwipe.java tests/RefreshSwipeTest.java src/org/tuyaserver/mobile/CameraSyncStatus.java tests/CameraSyncStatusTest.java src/org/tuyaserver/mobile/MapTapTarget.java tests/MapTapTargetTest.java
java -cp build/test org.tuyaserver.mobile.NoisePairingTest
java -cp build/test org.tuyaserver.mobile.NoiseFrameReaderTest
java -cp build/test org.tuyaserver.mobile.ServerAddressTest
java -cp build/test org.tuyaserver.mobile.UpdatePolicyTest
java -cp build/test org.tuyaserver.mobile.PinCryptoTest
java -cp build/test org.tuyaserver.mobile.WeekUsageTest
java -cp build/test org.tuyaserver.mobile.PatternCodeTest
java -cp build/test org.tuyaserver.mobile.UiLayoutTest
java -cp build/test org.tuyaserver.mobile.TileOrderTest
java -cp build/test org.tuyaserver.mobile.TileTemperatureTest
java -cp build/test org.tuyaserver.mobile.ArtworkProfileTest
java -cp build/test org.tuyaserver.mobile.BiometricAttemptTest
java -cp build/test org.tuyaserver.mobile.EventReplayCursorTest
java -cp build/test org.tuyaserver.mobile.SnapshotRefreshTest
java -cp build/test org.tuyaserver.mobile.VideoWindowTest
java -cp build/test org.tuyaserver.mobile.ArchiveRangeTest
java -cp build/test org.tuyaserver.mobile.LivePolicyTest
java -cp build/test org.tuyaserver.mobile.AuthAttemptTest
java -cp build/test org.tuyaserver.mobile.RefreshSwipeTest
java -cp build/test org.tuyaserver.mobile.CameraSyncStatusTest
java -cp build/test org.tuyaserver.mobile.MapTapTargetTest
fixture=$(mktemp -d)
pid=""
trap 'if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi; rm -rf "$fixture"' EXIT
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=localhost -addext 'subjectAltName=DNS:localhost' -addext 'extendedKeyUsage=serverAuth' -keyout "$fixture/key.pem" -out "$fixture/cert.pem" >/dev/null 2>&1
port=$(python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1])')
openssl s_server -accept "127.0.0.1:$port" -cert "$fixture/cert.pem" -key "$fixture/key.pem" -www -quiet >"$fixture/server.log" 2>&1 &
pid=$!
for i in $(seq 1 20);do if curl -fsS --max-time 1 --cacert "$fixture/cert.pem" "https://localhost:$port/" >/dev/null 2>&1;then break;fi;sleep 0.2;done
java -cp build/test org.tuyaserver.mobile.PlatformTlsTest "$port" untrusted
keytool -importcert -noprompt -alias fixture -file "$fixture/cert.pem" -keystore "$fixture/trust.p12" -storetype PKCS12 -storepass changeit >/dev/null 2>&1
java -Djavax.net.ssl.trustStore="$fixture/trust.p12" -Djavax.net.ssl.trustStorePassword=changeit -cp build/test org.tuyaserver.mobile.PlatformTlsTest "$port" trusted
java -Djavax.net.ssl.trustStore="$fixture/trust.p12" -Djavax.net.ssl.trustStorePassword=changeit -cp build/test org.tuyaserver.mobile.ServerTlsTest "$port" "$fixture/cert.pem" platform
kill "$pid";wait "$pid" || true;pid=""
rm -rf "$fixture";trap - EXIT
bash tests/server_tls_fixture.sh
# AndroidX Media3 requires the standard Android dependency/resource build.
# Use Gradle 8.9 with AGP 8.7.3; CI verifies the distribution checksum.
echo '=== Gradle dependency resolution and compilation ==='
bash ci/gradle-with-retry.sh --no-daemon assembleRelease
mapfile -t apks < <(find build/outputs/apk/release -maxdepth 1 -name '*-unsigned.apk' -type f)
test "${#apks[@]}" -eq 1
"$bt/zipalign" -f 4 "${apks[0]}" build/TuyaServer-unsigned.apk
# Use a separate, stable Android signing key for production builds.
echo '=== APK signing and verification ==='
if [[ -n "${TUYA_ANDROID_KEYSTORE:-}" ]]; then
 "$bt/apksigner" sign --ks "$TUYA_ANDROID_KEYSTORE" --ks-key-alias tuya --ks-pass env:TUYA_ANDROID_STOREPASS --key-pass env:TUYA_ANDROID_KEYPASS --out build/TuyaServer.apk build/TuyaServer-unsigned.apk
else
 rm -f build/test.jks
 keytool -genkeypair -keystore build/test.jks -storepass android -keypass android -alias tuya -keyalg RSA -keysize 2048 -validity 365 -dname 'CN=TuyaServer CI TEST' -noprompt
 "$bt/apksigner" sign --ks build/test.jks --ks-pass pass:android --key-pass pass:android --out build/TuyaServer-test.apk build/TuyaServer-unsigned.apk
fi
if [[ -n "${TUYA_ANDROID_KEYSTORE:-}" ]]; then apk=build/TuyaServer.apk; else apk=build/TuyaServer-test.apk; fi
"$bt/apksigner" verify --verbose --print-certs "$apk"
if [[ -n "${TUYA_ANDROID_KEYSTORE:-}" ]]; then
 expected=7e0738330bc337fdd516c482353712af8ea7017240b18c0706b499bd7c85ba51
 actual=$("$bt/apksigner" verify --print-certs "$apk" | sed -n 's/^Signer #1 certificate SHA-256 digest: //p')
 test "$actual" = "$expected"
fi
