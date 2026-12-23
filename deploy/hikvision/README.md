# Hikvision Linux x86_64

Build privately with the licensed HCNetSDK V6.1.11.40 Linux SDK. Do not commit the vendor libraries, local configuration or credentials.

    bash deploy/hikvision/test.sh "$SDK_ROOT"
    bash deploy/hikvision/package.sh "$SDK_ROOT" "$PRIVATE_OUTPUT"

The test links mock.cpp instead of the SDK. It requires an absolute SDK_ROOT and never connects to a device. The private archive includes vendor libraries and checksums. Verify the archive and extracted SHA256SUMS locally. Checksums alone do not authenticate the publisher. Use an administrator-controlled absolute helper path and protect the libraries from modification.

## Read-only diagnosis

As the service account, set TUYA_NETWORKS to the Core LAN allowlist, TUYA_HIKVISION_PTZ_CAMERA_ID to one saved direct camera ID, and TUYA_HIKVISION_PTZ_HELPER to the absolute extracted ptz executable. Run from the helper directory.

    tuyaserver-core hikvision-probe "$DATABASE" "$MASTER_KEY"

Use file paths only. The command opens SQLite read-only and sends saved credentials via stdin. It tests login on TCP 8000 and channel 1, without PTZ commands. Do not retry failed logins automatically. Success does not establish motor control rights.

## Activation after approval

The normal Core package does not include this separate SDK installation. Set the same three variables for Core and retain the existing admin/write gates and TUYA_CAMERA_PTZ=1. Restart only during an approved update. Android posts to /api/v1/cameras/ptz via Noise. The selected ID uses the native helper with no fallback or start retry. Other devices keep their existing backend. No new listener is needed.

A step requests speed 2 for approximately 200 ms, then Stop. Network delays can extend movement. A rejected or lost Stop requires checking the camera immediately in its native client. Do not retry movement automatically. To disable PTZ set TUYA_CAMERA_PTZ=0 and restart Core.

The guarded helper requires two simultaneous SDK logins for movement. A second session sends Stop independently of Start response timing. A failed Stop can be repeated, Start cannot. Late Start completion causes another Stop and an uncertain result. Test with delayed Start and a lost Stop response before enabling. The local process cannot guarantee stopping if the network or power is lost. A successful SDK reply does not verify physical movement. Do not deploy the earlier single-session helper.
