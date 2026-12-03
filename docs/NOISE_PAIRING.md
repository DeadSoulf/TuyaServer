# Certificate-free encrypted transport: implementation status

## Security invariant

Never disable HTTPS certificate verification on the existing public
TuyaServer/Android channel to "make it work". This migration must be
**fail closed** until a second, authenticated transport is proven end-to-end.

Rust already depends on the audited Noise library (\`snow = 0.10.0\`).
The prototype in \`rust-core/src/noise_pairing.rs\` uses
\`Noise_XK_25519_ChaChaPoly_SHA256\` with an application-specific prologue.
The Android client would use the same Noise protocol, with its static private
identity in Android Keystore-protected storage and the server's public key
verified via an out-of-band QR pairing step.

A completed Noise handshake alone is not authorization: the server must
reject every un-enrolled client public key, THEN enforce existing user login,
roles, device ACL, request freshness and confirmation. Existing browser
and Android TLS endpoints must remain functional during migration.

## Remaining production work

1. Build and test a strict length-framed Noise TCP listener and corresponding
   Android transport, with interop tests from two independent libraries.
2. Generate/store one server static identity privately (0600). Do not place
   it in git, releases, logs, or an untrusted first-connect response.
3. Add authenticated one-use enrollment with administrator approval,
   QR verification, key revocation and secure key rotation.
4. Enforce limits on frame sizes, outstanding requests, concurrent handshakes,
   timeouts, sequence/replay rejection, connection lifetime and audit logging.
5. Put the legacy authenticated API behind the new encrypted transport,
   with all normal authorization and command confirmations still enforced.
6. For the **web browser**, serve trusted application code over HTTPS or
   have clients use a VPN such as WireGuard. Ordinary HTTP fetched from
   the Internet cannot authenticate the JavaScript and is not made safe
   by encrypting payloads within that JavaScript.
7. Test real Android app compatibility, invalid QR, stolen/expired keys,
   MITM, replay, network recovery, privacy, backup/restore and fail-closed
   downgrade protection. Only then consider disabling public TLS exposure.

No production traffic is served over this prototype. The static keys are
NOT yet generated or published, and this module does not change deployment.

## Alternatives

WireGuard itself uses an established, certificate-free Noise-based protocol
with X25519 and ChaCha20-Poly1305, handles rekeying/replay protection and
supports Android QR import. It is the simpler choice for protecting web UI
traffic too, provided the **endpoint is the TuyaServer machine** and the
application is accessible only inside that tunnel. In Proxmox LXC,
setup requires administrative privileges for tunnel interface/network
configuration and a reachable UDP endpoint.
