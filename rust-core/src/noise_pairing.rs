//! Authenticated certificate-free transport primitives for the future Android Noise link.
//! No listener is exposed and no existing HTTP/TLS authorization is bypassed.
//! The static public keys MUST be authenticated by an out-of-band pairing step.
use anyhow::{bail, Context, Result};
use snow::{params::NoiseParams, Builder, HandshakeState, Keypair, TransportState};
use subtle::ConstantTimeEq;

pub const PROTOCOL: &str = "Noise_XK_25519_ChaChaPoly_SHA256";
pub const PROLOGUE: &[u8] = b"TuyaServer/Noise-v1";
pub const KEY_SIZE: usize = 32;

/// Produce a fresh static identity. Store the private half with 0600 permissions;
/// never include it in a QR code, HTTP response or GitHub artifact.
pub fn generate_identity() -> Result<Keypair> {
    Ok(Builder::new(PROTOCOL.parse::<NoiseParams>()?).generate_keypair()?)
}
/// Requires a previously authenticated remote server public key (QR/out-of-band).
pub fn initiator(client_private: &[u8], server_public: &[u8]) -> Result<HandshakeState> {
    if client_private.len()!=KEY_SIZE || server_public.len()!=KEY_SIZE {
        bail!("invalid Noise identity length");
    }
    Ok(Builder::new(PROTOCOL.parse::<NoiseParams>()?).prologue(PROLOGUE)?.local_private_key(client_private)?.remote_public_key(server_public)?.build_initiator()?)
}
/// The server identity must be generated only once and protected at rest.
pub fn responder(server_private: &[u8]) -> Result<HandshakeState> {
    if server_private.len()!=KEY_SIZE { bail!("invalid Noise identity length"); }
    Ok(Builder::new(PROTOCOL.parse::<NoiseParams>()?).prologue(PROLOGUE)?.local_private_key(server_private)?.build_responder()?)
}
/// Fail closed when a client is not enrolled. Authenticate AFTER a completed handshake.
pub fn verify_enrolled_client(state: &HandshakeState, enrolled: &[[u8; KEY_SIZE]]) -> Result<()> {
    if !state.is_handshake_finished() { bail!("Noise handshake incomplete"); }
    let actual=state.get_remote_static().context("Noise client static public key missing")?;
    if actual.len()!=KEY_SIZE { bail!("invalid Noise client key"); }
    if !enrolled.iter().any(|expected|bool::from(actual.ct_eq(expected.as_slice()))) {
        bail!("Noise client not enrolled");
    }
    Ok(())
}
/// Only a finished, authenticated handshake may become a transport connection.
pub fn complete_authenticated(state: HandshakeState, enrolled: &[[u8; KEY_SIZE]]) -> Result<TransportState> {
    verify_enrolled_client(&state, enrolled)?;
    Ok(state.into_transport_mode()?)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn handshake() -> Result<(HandshakeState, HandshakeState, Keypair, Keypair)> {
        let s=generate_identity()?;
        let c=generate_identity()?;
        let mut a=initiator(&c.private,&s.public)?;
        let mut b=responder(&s.private)?;
        let mut wire=[0u8;65535];
        let mut out=[0u8;65535];
        assert!(verify_enrolled_client(&b,&[c.public.clone().try_into().unwrap()]).is_err());
        let n=a.write_message(&[],&mut wire)?;
        b.read_message(&wire[..n],&mut out)?;
        let n=b.write_message(&[],&mut wire)?;
        a.read_message(&wire[..n],&mut out)?;
        let n=a.write_message(&[],&mut wire)?;
        b.read_message(&wire[..n],&mut out)?;
        assert!(a.is_handshake_finished() && b.is_handshake_finished());
        assert_eq!(b.get_remote_static(),Some(c.public.as_slice()));
        assert_eq!(a.get_remote_static(),Some(s.public.as_slice()));
        Ok((a,b,c,s))
    }
    #[test]
    fn authenticated_noise_transport_round_trip() -> Result<()> {
        let (a,b,c,_s)=handshake()?;
        let allowed: [[u8;KEY_SIZE];1]=[c.public.clone().try_into().expect("32-byte key")];
        let mut client=a.into_transport_mode()?;
        let mut server=complete_authenticated(b,&allowed)?;
        let mut frame=[0u8;1024];
        let mut plain=[0u8;1024];
        let n=client.write_message(b"authenticated payload", &mut frame)?;
        let m=server.read_message(&frame[..n],&mut plain)?;
        assert_eq!(&plain[..m],b"authenticated payload");
        assert!(server.read_message(&frame[..n],&mut plain).is_err(),"replay must fail");
        let n=server.write_message(b"reply",&mut frame)?;
        let m=client.read_message(&frame[..n],&mut plain)?;
        assert_eq!(&plain[..m],b"reply");
        Ok(())
    }
    #[test]
    fn unauthorized_and_tampered_messages_fail_closed() -> Result<()> {
        let (a,b,_c,_s)=handshake()?;
        assert!(complete_authenticated(b,&[]).is_err());
        let mut client=a.into_transport_mode()?;
        let (_a,b,_c,_s)=handshake()?;
        let allowed=[[0xffu8;KEY_SIZE]];
        assert!(complete_authenticated(b,&allowed).is_err());
        let (a,b,c,_s)=handshake()?;
        let allowed=[c.public.try_into().expect("32-byte key")];
        let mut server=complete_authenticated(b,&allowed)?;
        let mut frame=[0u8;1024];
        let mut plain=[0u8;1024];
        let n=client.write_message(b"old session",&mut frame)?;
        assert!(server.read_message(&frame[..n],&mut plain).is_err(),"old session ciphertext must fail");
        let mut client=a.into_transport_mode()?;
        let n=client.write_message(b"test",&mut frame)?;
        frame[0]^=1;
        assert!(server.read_message(&frame[..n],&mut plain).is_err(),"tamper must fail");
        Ok(())
    }
}
