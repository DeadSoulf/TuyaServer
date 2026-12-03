# Android TLS — public certificate migration

Android v0.5.14 no longer pins hardcoded server leaf certificates.
Standard Android CA chain, expiry and hostname validation still apply.
Do not disable TLS verification or send passwords over HTTP.

## TuyaServer service
User-owned files: ~/.local/share/tuyaserver-rust-production/cert.pem and key.pem.
The current service listens on HTTPS port 8080. The CA certificate must have
a DNS subjectAltName matching the exact host entered in Android.

## Issuing a publicly trusted certificate
Use Let's Encrypt (or another trusted CA) and automated renewals.
If ports 80/443 are routed to a router, use DNS-01 validation with the
authoritative DNS provider. For Timeweb, acme.sh has provider-specific
plugins, but choose the correct Timeweb Cloud / older Timeweb integration.
Keep the DNS API token out of the repo, APK and logs.

HTTP-01 requires incoming TCP 80, not 8080. Do not expose the router
management interface as a workaround.

## Validate and install
Run as the same Unix user as the existing TuyaServer user service:

    bash deploy/install-public-tls-user.sh YOUR_SERVER_DOMAIN fullchain.pem privkey.pem --check
    bash deploy/install-public-tls-user.sh YOUR_SERVER_DOMAIN fullchain.pem privkey.pem --apply

The script requires a certificate already issued by a trusted CA.
It validates DNS/SAN, 30+ days validity, public trust, private-key pairing,
restarts the service and checks strict HTTPS using the requested domain.
On activation failure, it restores the old certificate and restarts.
No DNS or router changes are performed. The old server certificate remains
live unless the supplied replacement passes all preflight checks.

Configure automatic ACME DNS renewal to invoke the same script after a
successful renewal, and check the connection from an Android phone.
