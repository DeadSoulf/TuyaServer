# TuyaServer: Rust migration

## Target architecture
One native Rust service; one SQLite database; web UI LAN-only and separate versioned mobile API with the same domain permissions and device drivers. Keep the existing API and UI working while migrating. Rust is the server language; browser HTML/CSS/JS and native Android Kotlin are client technologies. No second active controller against the same devices. No plaintext secrets or new control permissions.

## Stage 1 — complete (core 0.1.0, 29.11.2026)
- Isolated Rust toolchain 1.100.1 on Debian x86_64, Cargo.lock pinned. Build/test using cargo --locked.
- Native SQLite read-only adapter for schema 22, rejects missing DB and incompatible schema; quick_check; timezone lookup.
- Wi-Fi and Zigbee inventory projection with aliases/locations and no secret fields, family policy admin/operator/viewer with default deny and selected Yandex ACL constraint. No cloud inventory decoding yet.
- Verify legacy and scrypt-v2 password hashes with constant-time compare. No session issuing/rehashing or public login endpoint yet.
- Four passing tests (synthetic Python scrypt vectors, malformed hashes, permissions and projection, schema rejection).
- Release binary 2.4 MiB; real SQLite snapshot matched Python counts (10 local, 15 Zigbee, 11 selected cloud records); integrity OK. OSV 53 registry packages, zero advisory matches at check time.
- No changes to production Python version 0.8.2.26, no Rust listener or hardware writes.

## Build and verify
```sh
cd rust-core
cargo test --release --locked
cargo build --release --locked
./target/release/tuyaserver-core check /path/to/backup.sqlite3
```
Create a consistent SQLite backup with the SQLite backup API, not a raw copy of an active WAL DB. Keep backups private. The check command prints counts only. Never pass passwords via CLI arguments.

## Stage 2 — in progress: read-only favorites and credential verification
- Added the native per-account favorites projection with the existing mobile JSON shape. Owner retains the legacy table; other accounts, including additional administrators, use individual favorites.
- ACL and favorites are read in the same SQLite snapshot. Disabled or unknown accounts fail closed; revoked grants and unselected Yandex records are filtered for non-admin accounts.
- Added synthetic regression coverage for account isolation, default deny, JSON shape and permission revocation. Verified by locked release tests on the target Linux host.
- Native credential verification now reads the owner and family accounts, supports both stored scrypt formats, rejects invalid/disabled accounts and rechecks the account state after password verification. The returned public account matches the Python field names; no hashes are serialized.
- Added synthetic account verification tests (legacy owner, family member, wrong password, unknown/disabled account, password limits, and no rehash/write). Verified by locked release tests on the target Linux host.
- No HTTP route, session issuance, hardware command, DB write or dependency change. A subsequent HTTP stage must implement rate limits, secure tokens, session revocation and legacy rehash before production use.

## Stage 2 verification — 29.11.2026
- Commit ee6992b0d1a5: built and tested on TuyaServer with Rust 1.100.1 using an isolated source directory and existing dependency cache. `cargo test --release --locked --offline -j 2` passed all six tests; `cargo build --release --locked --offline -j 2` succeeded.
- Python user service remained active. No production data or service files were modified. Tests used synthetic SQLite fixtures, not the live database.

## Stage 3 — TLS preview and mobile sessions (core 0.2.0, 29.11.2026)
- Native Axum/Tokio HTTP routing with TLS via axum-server/rustls (ring). The explicit `serve-preview` command binds IPv4 loopback only and requires a certificate, key and schema-22 SQLite backup. No production listener, proxy changes, or second device controller.
- Implemented GET /api/v1/health, POST /api/v1/auth/login, GET /api/v1/auth/session, POST /api/v1/auth/logout and GET /api/v1/favorites. Health identifies the migration preview; control is always disabled. Other endpoints and web cookie authentication are not implemented.
- Cryptographically random 32-byte URL-safe bearer tokens, only SHA-256 digests stored in RAM, 12-hour monotonic TTL, at most 512 sessions; account password/role/enabled/revision rechecked on every authenticated request. Restart and logout revoke sessions. Legacy password hashes are accepted without rehashing in the read-only preview. Production password rehash, account management, admin revocation and web session audience remain pending.
- Eight login attempts per 60 seconds, two concurrent blocking workers, bounded JSON request body, native POST marker, no-store and no secret response logs. Credentials are never accepted via CLI or URLs.
- Pinned Cargo.lock; seven Rust tests passed on TuyaServer, locked offline release build succeeded (5,475,432-byte binary). `python3 tests/tls_smoke.py target/release/tuyaserver-core` passed with a synthetic SQLite fixture and temporary certificate explicitly trusted by the test client. Test validates HTTPS, authorization, login rejection, session, ACL-filtered favorites, logout and revision revocation; missing write routes confirmed. Temporary preview was stopped. Python service remained active.
- New dependencies have not yet received a separate advisory review. No full API/UI parity or production readiness is claimed.

## Stage 4 — native history and dashboard UI (core 0.3.0)
- Added authenticated TLS preview routes GET /api/v1/energy/history and GET /api/v1/climate/history for known local meter and Zigbee climate profiles. The selected-cloud ACL is preserved; cloud climate history requires the cloud inventory migration and is not implemented. Meter metrics are allowlisted by exact product/model pairs.
- Day, week, month and year aggregation; consumption only sums fully observed intervals within the requested window, never overlapping meters. SQLite access remains read-only. Unauthorized source IDs receive 403. Preview local inventory at /api/v1/preview/local-inventory is explicitly not full mobile /devices parity.
- Seven Rust tests and expanded TLS integration smoke test passed on the target host; fixtures verified filtered inventory, forbidden sources, invalid metrics/periods, weekly history, interval coverage, and no write endpoints. The Python service remained active.
- UI 3 is installed in the existing Python-backed web panel: room shortcuts, real meter-selectable energy history (24h/7d/30d), today's recorded consumption, and climate readings with source timestamps. Existing API/ACL and one-second device refresh retained; overview history refresh at most every 60 seconds except navigation/manual refresh. Python energy period list includes week. HTML/CSS/JS syntax, HTTP health, CSP hash verified after service restart; full browser interaction testing remains pending.
- New dependencies are pinned but need advisory review. Native live telemetry, sampling, cloud integration, web sessions, device control and production cutover remain incomplete.

## Stage 5 — native relay policy and Tuya wire primitives (core 0.4.0)
- Native control policy checks account grants, explicit per-transport enable flags and allowlists, configured IPv4 networks, known product/model and protocol, cached expected Wi-Fi state, and strict Zigbee relay identity. Defaults deny. The test-oriented execution state machine reads before writing, rechecks authorization, writes once, checks readback, and preserves the SYS protection guard. It is not wired to an HTTP write route or physical transport.
- Native Tuya 3.4/3.5 framing with HMAC-SHA256/AES-ECB and AES-GCM via ring and RustCrypto AES, bounded frame lengths, validated tags/suffixes, random nonces and session-key derivation. Byte-for-byte fixture vectors were generated using the host's installed TinyTuya with a synthetic key; corrupted frames and negotiation proofs rejected. TCP connection, complete session orchestration, device JSON commands, CID matching, Fernet key access, live transport and shared controller locking still require implementation and verification.
- 14 Rust tests plus existing TLS integration smoke passed on target host with locked release build. Tests cover default deny, role grants, allowlists, wrong device/network, stale state, protection block, no write retry, readback and wire vectors. No physical relay switched and no production files modified. Python service remains active.
- The new dependency and prior lockfile still need advisory review. This stage is not a complete physical driver and is not ready for cutover.

## Stage 6 — experimental TCP transport and Fernet compatibility (core 0.5.0)
- Bounded TCP session for Tuya 3.4/3.5 with authenticated negotiation, per-session keys, frame length and deadline checks, response command/sequence checks, query/control payloads, strict child identity and independent readback. No automatic retry of control writes. Experimental adapter accepts an authorized target but is not connected to an HTTP write route or active polling service.
- Read-only Fernet vault with no-follow regular-file open, owner and private permissions checks, authenticated decryption and zeroizing key buffers. Never generates/replaces master.key. Diagnostic check-vault accepts database backup and key-file paths and prints only a count. Python-generated synthetic Fernet vector and invalid permissions, missing file, symlink and tamper rejection tested.
- 17 Rust tests passed, locked offline release build succeeded, TLS regression smoke passed. Loopback simulator exercises handshake, fragmented TCP responses and query/control/readback for both protocol versions. A private consistent snapshot of actual SQLite passed check-vault: 10/10 encrypted local keys, no secrets printed or copied outside server, temporary snapshot removed. Python service remained active and HTTP returned 200.
- Physical interoperability is not yet verified. Unsolicited device reports, alternate response patterns, exclusive ownership of the transport, polling/recovery, verified control with a safe load, production API integration and dependency advisory audit remain pending. Do not run a second controller against active equipment.

## Stage 7 — exclusive physical read probe and poll scheduler (core 0.6.0)
- Native single-job monotonic scheduler for meters, local devices, gateway scans and known mains relays. Backoff after failure: 15, 30, 60, 120, 240, then 300 seconds; success resets interval. Tracks last successful observation separately from failed attempts, excludes overlapping work, reconciles inventory. Not yet a running worker; no database updates or hardware commands from scheduler.
- Explicit probe-read diagnostic selects at most one online, exact known meter profile per supported protocol from a private database backup and configured network allowlist. It prints only model, protocol, result, elapsed time and DP count. The --exclusive flag is an operator declaration, not an interprocess lock: stop the active controller and verify exclusive ownership before use.
- Physical diagnostics performed with the Python systemd user service temporarily stopped and verified inactive, using a private consistent SQLite backup and the existing key file. Checked that no alert rules were enabled. Service restarted and HTTP/health 200 verified after each diagnostic. No physical relay write or setting change. Temporary snapshots removed.
- On the initial real test the 3.5 meter responded but 3.4 negotiation failed. Subsequent diagnosis identified independent device sequence numbers. Negotiation correlation uses the authenticated fresh nonce; a single diagnostic query consumes the fresh session and allows independent reply sequence. The production control path retains strict request/response sequence checks for 3.4. Final physical read results: TO-Q-SY1-JWT 3.4, 16 DP, 187 ms; KWS-306WF 3.5, 38 DP, 304 ms. This confirms read interoperability for those two devices, not every model or physical control interoperability.
- 20 Rust tests passed; locked offline release build and TLS smoke passed. Includes regression test that the independent sequence exception is restricted to a one-shot diagnostic, not the control path.
- Remaining: physical Zigbee diagnostics, safe request correlation for repeated 3.4 commands, native worker integration with exclusive controller ownership and SQLite cache updates, authorized physical control validation, full API parity, advisory audit, and service cutover. Python remains the active production service.

## Stage 8 — Zigbee read interoperability and native polling preview (core 0.7.0)
- Implemented authenticated gateway node-status query (LAN_EXT_STREAM 64), strict validation of the online/offline lists, and individual known mains relay DP reads bound to the requested CID. A bounded one-shot read session accepts authenticated empty ACKs before the report and strips the validated protocol header; control-path sequence checks are unchanged. Synthetic regression tests cover malformed and contradictory gateway reports, empty ACK and header handling.
- The native polling preview now joins the monotonic scheduler to real TCP reads. It selects representative known meter profiles (one per protocol), a gateway and one known mains relay from a read-only backup and explicit network allowlist. It tracks the last good observation in memory, preserving its timestamp across failure. No battery polling, no physical writes, no production database writes. The preview is limited to 1–15 seconds of scheduling and 1–16 jobs; an in-flight read may finish after the scheduling deadline. The CLI --exclusive is a declaration, not an interprocess lock.
- Physical tests were conducted in exclusive maintenance windows with the Python service stopped and verified inactive, then restarted and HTTP/health verified. The initial gateway status parser failed while both meters and the relay passed; after adding bounded empty-ACK and header handling, all 12 requests passed: TO-Q-SYS-JWT 3.4 (5/5, 34 DP), KWS-306WF 3.5 (5/5, 38 DP), gateway 3.5 (15 online nodes, zero offline, one query), and one Zigbee relay (boolean DP1, one query, 30 ms). These results confirm gateway inventory and representative relay read interoperability, not every relay or physical switching. No relay was switched. Temporary database snapshots removed.
- 23 Rust tests passed, locked offline release build and existing TLS smoke passed on the target host. Python remains the production controller. Remaining: persistent all-device polling and dynamic inventory/address recovery, exclusive interprocess ownership, native database cache updates, physical switch validation and safe response correlation, web/mobile API parity, cloud integrations, dependency advisory audit and final cutover.

## Remaining migration gates
1. Storage/domain: stable source IDs, safe writes/migrations, transactions, history/settings and parity fixtures; preserve schema 22 and timestamps.
2. Auth/security: compatible Fernet encrypted storage, account lifecycle, rehash, bounded login, token audiences and revocation, TLS/CSRF/CSP, no secret logging. Axum/Tokio candidate for HTTP, rustls candidate for TLS; validate versions before selecting. Read-only API parity on isolated DB copy before write routes.
3. Device profiles and adapters: port Wi-Fi Tuya discovery/read/control and TinyTuya 3.4/3.5 interoperability; Zigbee gateway/child addressing, local MQTT coordinator and verified readback. Until proven, Python remains the active controller. Cloud Yandex/Smart Life and migration support.
4. Energy/climate, alerts/scenarios, jobs, server map, mobile API and remote relay. Maintain role checks and allowlists. Native Android APK consumes stable API.
5. Integration tests with synthetic data, side-by-side read-only comparisons, dependency audit, real safe-device test with owner, backup and rollback plan. Only then stop Python and start Rust, never run two active polling/control workers. Revert service and DB-compatible changes on failure.

No performance/size comparison with the full Python server is claimed: the 2.4 MiB executable currently implements only a read-only subset.
