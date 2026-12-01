package org.tuyaserver.mobile;
/** SHA-256 of trusted public server leaf certificates, not private keys.
 * Hostname verification still applies. Rotate through a signed app release. */
final class TrustedServers {
 static final String[] PINS={
  "E0B2818D737FF11A468D6C91631D86D3942E30AA583A0740B7282700F0A81484",
  "D1FB7EBD1F06FC901CB7659556F73FE50F4932D385E39372ACDE0767A1D98236"
 };
}
