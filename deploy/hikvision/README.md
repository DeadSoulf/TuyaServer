# Hikvision Linux x86_64

Build privately with the licensed HCNetSDK V6.1.11.40 Linux SDK. Do not commit the vendor libraries, local configuration or credentials.

    bash deploy/hikvision/test.sh "$SDK_ROOT"
    bash deploy/hikvision/package.sh "$SDK_ROOT" "$PRIVATE_OUTPUT"

The test links mock.cpp instead of the SDK. It requires an absolute SDK_ROOT and never connects to a device. The private archive includes vendor libraries and checksums. Verify the archive and extracted SHA256SUMS locally. Checksums alone do not authenticate the publisher. Use an administrator-controlled absolute helper path and protect the libraries from modification.

## Read-only diagnosis

As the service account, set TUYA_NETWORKS to the Core LAN allowlist, TUYA_HIKVISION_PTZ_CAMERA_ID to one saved direct camera ID, and TUYA_HIKVISION_PTZ_HELPER to the absolute extracted ptz executable. Run from the helper directory.

    tuyaserver-core hikvision-probe "$DATABASE" "$MASTER_KEY"

Use file paths only. The command opens SQLite read-only and sends saved credentials via stdin. It tests login on TCP 8000, channel 1, opening a temporary SDK preview and closing it without PTZ commands. Do not retry failed logins automatically. Success does not establish motor control rights.

## Activation after approval

The normal Core package does not include this separate SDK installation. Set the same three variables for Core and retain the existing admin/write gates and TUYA_CAMERA_PTZ=1. Restart only during an approved update. Android posts to /api/v1/cameras/ptz via Noise. The selected ID uses the native helper with no fallback or start retry. Other devices keep their existing backend. No new listener is needed.

The Linux SDK example QtDemo/src/RealPlay/realplay.cpp calls NET_DVR_RealPlay_V40 and passes that preview handle to NET_DVR_PTZControl. The helper uses this sequence with a discard callback, no display and no change to Frigate or the configured streams. A step uses the current camera speed for approximately 200 ms. Both Start (0) and Stop (1) use the same preview handle and direction. The helper then calls NET_DVR_StopRealPlay before logging out. Network delays can extend movement. A rejected or lost Stop requires checking the camera immediately in its native client. Do not retry movement automatically. To disable PTZ set TUYA_CAMERA_PTZ=0 and restart Core.

The guarded helper requires two simultaneous SDK logins for movement. If the primary Stop is late or fails, a second session sends only Stop using NET_DVR_PTZControlWithSpeed_Other. A failed Stop can be repeated, Start cannot. Late Start completion causes another Stop and an uncertain result. Test with delayed Start and a lost Stop response before enabling. The local process cannot guarantee stopping if the network or power is lost. A successful SDK reply does not verify physical movement. Do not deploy the earlier single-session helper.

Check the local journal with `journalctl -t tuya-hik-ptz`. Entry, preview, command acknowledgement and completion events omit the host, user and credentials. A preview failure exits with 8 before Start. A close failure exits with 9.

### Hold protocol (Core 1.1.63)

Upgrade the separate helper before enabling continuous control. The older binary rejects the third argument. In hold mode Core writes H on stdin after the credentials, closes the pipe on release and expires a missing Keep after 1.2 seconds. The helper also watches EOF, a 1.5 second heartbeat timeout and a 30 second maximum. No movement retry. Test with test.sh and SDK headers before deployment. An API acknowledgement cannot verify physical position.

## PTZ candidate 1.1.64 / Android 0.5.76

Eight native directions, angular joystick sectors, neutral re-entry and serialized direction changes. The existing lease and emergency stop remain mandatory. SDK mock tests cover all eight directions and zoom. Physical acceptance, variable speed and persistent SDK sessions remain pending; do not deploy to production without owner approval. Android versionCode 83.

Core 1.1.67 advertises hold only for a helper containing the ptz-hold-v1 marker.
Verify the private package checksums and run ./ptz --capabilities before activation.
This command prints ptz-hold-v1 without opening a camera. The marker indicates
protocol compatibility only. Older helpers remain available for explicit taps.
Reopen the camera list after upgrading the helper to refresh capabilities.
