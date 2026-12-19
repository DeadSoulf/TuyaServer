# Video Core v2 — phased migration

Status: **initial driver contract committed; no production migration or SDK runtime integration yet**.

## Product scope
Primary camera families: Hikvision and standards-compliant ONVIF cameras. RTSP-only cameras remain supported through a fallback driver. No separate branch; incremental changes in main. Preserve existing camera registry, credentials and running production service until tests pass. No additional external ports; use existing protected transport.

## Architecture
- Video Core v2 owns driver selection, per-camera capabilities, sessions, quality profiles, event delivery and diagnostics.
- Hikvision driver uses the supported HCNetSDK/ISAPI interfaces when available and verified on the target Linux environment. Do not assume every model implements every SDK operation.
- ONVIF driver handles discovery, profiles, media, events and PTZ as individually supported; RTSP driver handles basic live media.
- Server-to-client media is transport-agnostic; Android/Web display the same camera model and permissions.
- Video sessions, intercom calls and door-relay commands have separate lifecycles. Commands must be authenticated, authorized, audited, deduplicated and never triggered by merely receiving a call.

## Delivery phases and acceptance
1. **Contract and capability discovery**: device descriptor, driver selection, capability matrix; unit tests; no hardware writes.
2. **Hikvision live**: SDK package provenance/integrity review; compatible Linux dependencies; login/logout; main/sub stream discovery; first-frame and disconnect tests on DS-KB8113-IME1(B) (10.10.10.11) and DS-2DE2C400MWG-E (10.10.10.12).
3. **Shared session manager**: bounded decoding, server stream reuse, reconnect backoff, per-camera errors, snapshot fallback, no black tiles solely because of a fixed grid limit; test six simultaneous registered cameras.
4. **PTZ and events**: native Hikvision controls, capability-gated commands, alarm/event subscription and audit. Record every attempted command and physical result.
5. **Intercom**: incoming call, Android foreground/background notification, two-way audio, answer/reject, authorized door relay, call history. Relay physical test requires explicit separate approval.
6. **ONVIF**: media profile selection, RTSP fallback, PTZ and event support as advertised; regression against existing cameras.
7. **Migration**: feature flag, side-by-side tests, telemetry, rollback, staged production cutover.

## Known findings / unresolved
- Android 0.5.62 grid had fixed decoder budget of five; 0.5.63 introduces adaptive budget and still-image fallback. Actual device validation outstanding.
- Hikvision door station 10.10.10.11 is registered and RTSP TCP port 554 reachable, but real video frames are not yet confirmed; SD path absent.
- Existing Rust server does not have integrated HCNetSDK runtime or intercom driver.
- SDK availability, supported intercom APIs and device firmware capabilities require verification before implementing commands.
- Do not claim PTZ movement, audio calls, relay operation or release success until directly tested.

## Test log template
Date / build / camera / driver / requested operation / observed response / error / physical outcome / follow-up / commit.
