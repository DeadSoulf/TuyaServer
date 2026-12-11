# Review of 25 reported findings — 2026-12-11

This is a source candidate, not a production deployment or a new signed release. Production Core/Noise 1.1.30 and the running 24-hour soak were not restarted.

## Changes
- Vault writes pin the checked private directory, perform exclusive temporary-file creation, use descriptor-relative rename and cleanup, and sync file/directory. Existing descriptor-based read checks remain. Added encrypted cache replacement and symlink rejection test.
- Authentication performs both supported scrypt work factors for valid login attempts, using dummy hashes for absent or invalid records. This reduces format-dependent timing differences, but is not a measured constant-time guarantee. It increases CPU work for current accounts. Session randomness is generated before locking the session store; no weak RNG fallback.
- Energy consumption aggregates ACL-approved meter IDs in three SQL queries; dual-rate allocation uses one ordered batch query. Preserves interval filters, missing data, and per-meter coverage. Added ACL and empty-period regression test.
- CRC32 uses a compile-time IEEE lookup table. Shared TCP port and token-length constants; combined-mode validation separated from HTTP startup. Controller gate coverage documented.

## Verification
- cargo check --locked --offline --all-targets: PASS after changes.
- git diff --check: PASS.
- Isolated SQLite comparison of old and new SQL with 50 allowed meters, one excluded meter, three periods, empty allowed IDs, and ordered dual-rate intervals: PASS.
- Standalone Rust CRC32 comparison against the previous bitwise implementation for lengths 0–1500 and IEEE reference vector: PASS.
- Full Rust test build was attempted but exceeded the command timeout; execution of new unit tests and full CI must still be verified. No physical commands were issued.

## Remaining boundaries
Registry/ACL writes and discovery already use the same controller gate as physical control; do not weaken final authorization or fresh-session checks. In-flight commands cannot be undone by session revocation. Direct external DB edits are outside the supported controller synchronization contract. The independent audit, physical ESPHome/Zigbee acceptance, measured authentication/TCP latency, general versioned SQLite migration framework, and further App/service decomposition remain open. Schema 22 and signed package version remain unchanged; do not invent a schema transition without an actual target migration. Existing bounded session cleanup and small module status queries are not established bottlenecks.
