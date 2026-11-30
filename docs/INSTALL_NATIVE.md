# TuyaServer native installation (candidate 0.99.1)

Fresh Linux installation, systemd, x86-64 / ARM64. Runtime requires bash, curl, openssl, iproute2, GNU tar/coreutils, useradd/runuser and systemd; no Python, Cargo or Docker. Install those standard OS packages if absent. CI is configured to build musl packages; supported OS/architecture combinations still require actual installation testing.

The repository is private. Do not change its visibility or embed an access token in URLs. A release operator must configure an Ed25519 signing key as the GitHub Actions secret TUYASERVER_RELEASE_SIGNING_KEY and distribute its public key independently over a trusted channel. Generate signing material on an authorized, protected machine, not in the repository. Verify the tag and workflow result before distributing packages. Tag v0.99.1 triggers the release job after builds/tests. Unsigned artifacts are never installed.

Once a signed release exists, with authenticated gh and the independently obtained public key:

```sh
gh api 'repos/DeadSoulf/TuyaServer/contents/install.sh?ref=v0.99.1' --jq .content | base64 -d > /tmp/tuyaserver-install.sh && bash /tmp/tuyaserver-install.sh --version 0.99.1 --pubkey /path/to/trusted-release.pem --network YOUR_LAN_CIDR
```

Use a private temporary directory rather than a shared writable script path in unattended automation. Replace YOUR_LAN_CIDR with a canonical authorized IPv4 subnet; omit --network to start with no device access. Optional --host and --port (default 8080). The installer verifies the signed bundle again as root, refuses existing paths/port/service, creates a dedicated service user, initializes a new private SQLite DB and random credentials, installs HTTPS and enables systemd only after health succeeds. Initial admin password is printed once and retained in a root-only recovery file until the operator removes it. No automatic enabling of physical control. Trust the TLS certificate out of band, restrict access to LAN/VPN, and configure verified device profiles and allowlists explicitly.

Offline installation: `sudo bash install.sh --bundle /path/to/tuyaserver-linux-x86_64.tar.gz --pubkey /path/to/trusted-release.pem` (adjacent .sig required). The installer assumes an independently trusted copy of install.sh. Never run an unverified downloaded root script.

Commands: `tuyaserver status`, `start`, `stop`, `restart`, `logs`, `version`, `backup`, `uninstall --keep-data`. Backup contains SQLite, master key and configuration; not OAuth tokens. Backups are sensitive, keep private. Existing live controller must not be migrated automatically; use an explicit maintenance procedure. Updates, service rollback, restore and web update controls are subsequent work. No release key or private data are committed. No signed release or clean-host deployment is claimed until CI and real host tests succeed.
