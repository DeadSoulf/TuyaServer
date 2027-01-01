//! Bounded synchronous Tuya TCP session. Experimental, not installed as active controller.
//! No retries of control writes. Only an authorized Target can construct the production adapter.
use crate::{
    control::{Readback, Target, Transport},
    edge_transport::DeviceSocket,
    storage::Storage,
    tuya_wire::{self as wire, Frame, Negotiation, Version},
    vault::Vault,
};
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::{SocketAddr, SocketAddrV4},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroizing;
#[cfg(test)] use std::net::TcpStream;
pub(crate) const TUYA_TCP_PORT: u16 = 6668;
const TIMEOUT: Duration = Duration::from_secs(3);
const LIMIT: usize = 1440;
struct Session {
    tcp: DeviceSocket,
    version: Version,
    key: Zeroizing<[u8; 16]>,
    seq: u32,
    last_peer: Option<u32>,
    poisoned: bool,
}
fn read_exact_deadline(s: &mut DeviceSocket, mut b: &mut [u8], deadline: Instant) -> Result<()> {
    while !b.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            bail!("read deadline")
        }
        s.set_read_timeout(Some(left))?;
        let n = s.read(b)?;
        if n == 0 {
            bail!("connection closed")
        }
        b = &mut b[n..];
    }
    Ok(())
}
fn receive(s: &mut DeviceSocket, v: Version, key: &[u8; 16]) -> Result<Frame> {
    receive_until(s, v, key, Instant::now() + TIMEOUT)
}
fn receive_until(
    s: &mut DeviceSocket,
    v: Version,
    key: &[u8; 16],
    deadline: Instant,
) -> Result<Frame> {
    let n = if v == Version::V34 { 16 } else { 18 };
    let mut buf = vec![0; n];
    read_exact_deadline(s, &mut buf, deadline)?;
    let prefix = u32::from_be_bytes(buf[..4].try_into()?);
    if prefix != if v == Version::V34 { 0x55aa } else { 0x6699 } {
        bail!("unexpected prefix")
    }
    let len = u32::from_be_bytes(buf[n - 4..].try_into()?) as usize;
    let overhead = if v == Version::V34 { 40 } else { 32 };
    if !(overhead..=LIMIT).contains(&len) {
        bail!("invalid response length")
    }
    buf.resize(n + len + if v == Version::V35 { 4 } else { 0 }, 0);
    read_exact_deadline(s, &mut buf[n..], deadline)?;
    let mut f = wire::decode(v, key, &buf, true)?;
    if f.retcode != Some(0) {
        bail!("device rejected request")
    }
    if v == Version::V34 && !f.payload.is_empty() {
        f.payload = wire::decrypt34(key, &f.payload)?;
    }
    Ok(f)
}
impl Session {
    fn connect(addr: SocketAddr, v: Version, key: Zeroizing<[u8; 16]>) -> Result<Self> {
        Self::connect_stream(DeviceSocket::connect(addr,TIMEOUT)?,v,key)
    }
    fn connect_stream(tcp:DeviceSocket,v:Version,key:Zeroizing<[u8;16]>)->Result<Self>{
        tcp.set_write_timeout(Some(TIMEOUT))?;
        let mut this = Self {
            tcp,
            version: v,
            key,
            seq: 1,
            last_peer: None,
            poisoned: false,
        };
        let n = Negotiation::start()?;
        let seq = this.send(3, &n.client_nonce(), false)?;
        let r = this.recv(4, seq)?;
        let (proof, session) = n.finish(v, &this.key, &r)?;
        this.send(5, &proof, false)?;
        this.key = Zeroizing::new(session);
        this.last_peer = None;
        Ok(this)
    }
    fn send(&mut self, command: u32, payload: &[u8], header: bool) -> Result<u32> {
        if self.poisoned {
            bail!("session unavailable")
        }
        let seq = self.seq;
        self.seq = self
            .seq
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("sequence exhausted"))?;
        let mut body = Vec::new();
        if header {
            body.extend(if self.version == Version::V34 {
                b"3.4"
            } else {
                b"3.5"
            });
            body.extend([0; 12]);
        }
        body.extend(payload);
        if self.version == Version::V34 {
            body = wire::encrypt34(&self.key, &body)?
        }
        let bytes = wire::encode(
            self.version,
            &self.key,
            &Frame {
                sequence: seq,
                command,
                retcode: None,
                payload: body,
            },
        )?;
        self.poisoned = true;
        self.tcp.write_all(&bytes)?;
        self.poisoned = false;
        Ok(seq)
    }
    fn recv(&mut self, cmd: u32, seq: u32) -> Result<Frame> {
        self.poisoned = true;
        let f = receive(&mut self.tcp, self.version, &self.key)?;
        if f.command != cmd {
            bail!("unexpected command")
        }
        // Negotiation binds the response to a fresh client nonce via HMAC, not seq.
        if self.version == Version::V34 && cmd != 4 && f.sequence != seq {
            bail!("unexpected sequence")
        }
        if self.version == Version::V35 && self.last_peer.is_some_and(|x| f.sequence <= x) {
            bail!("replayed response")
        }
        self.last_peer = Some(f.sequence);
        self.poisoned = false;
        Ok(f)
    }
    // Some 3.4 meters use their own response sequence. Permit this only for
    // a single authenticated query on a new session, consumed here by value.
    // The control path retains strict correlation and cannot use this helper.
    fn single_probe(self, cid: Option<&str>) -> Result<Frame> {
        self.single_read_request(16, &query(cid))
    }
    fn single_read_request(mut self, cmd: u32, payload: &Value) -> Result<Frame> {
        if self.seq != 3 || self.last_peer.is_some() || !matches!(cmd, 16 | 64) {
            bail!("probe requires fresh session and read command")
        }
        self.send(cmd, &serde_json::to_vec(payload)?, false)?;
        let deadline = Instant::now() + TIMEOUT;
        // A gateway may send an authenticated empty ACK before its actual report.
        // Never resend the request; bound both the number of frames and total time.
        for _ in 0..4 {
            let f = receive_until(&mut self.tcp, self.version, &self.key, deadline)?;
            if f.command != cmd {
                bail!("unexpected command")
            }
            if !f.payload.is_empty() {
                return Ok(f);
            }
        }
        bail!("empty response")
    }
    /// Opportunistic reports on an existing read session. No extra command,
    /// connection or waiting window; never used by the control path.
    fn read_with_reports(
        mut self,
        cmd: u32,
        payload: &Value,
        known: &std::collections::BTreeSet<String>,
    ) -> Result<(Frame, Vec<(String, Value)>)> {
        if known.is_empty() {
            return self.single_read_request(cmd, payload).map(|f| (f, vec![]));
        }
        if self.seq != 3 || self.last_peer.is_some() || !matches!(cmd, 16 | 64) {
            bail!("probe requires fresh session and read command")
        }
        self.send(cmd, &serde_json::to_vec(payload)?, false)?;
        let deadline = Instant::now() + TIMEOUT;
        let mut reports = vec![];
        let mut peer = None;
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..8 {
            let f = receive_until(&mut self.tcp, self.version, &self.key, deadline)?;
            if self.version == Version::V35 && peer.is_some_and(|p| f.sequence <= p) {
                bail!("replayed response")
            }
            peer = Some(f.sequence);
            if f.command == cmd {
                if !f.payload.is_empty() {
                    return Ok((f, reports));
                }
                continue;
            }
            if f.command != 8 {
                bail!("unexpected command")
            }
            if reports.len() < 4 && seen.insert(f.sequence) {
                if let Some(r) = probe::scene_report(self.version, &f.payload, known) {
                    reports.push(r);
                }
            }
        }
        bail!("empty response")
    }
    // A single CONTROL on a newly authenticated connection, no retransmission.
    // Independent device sequence numbers are safe here only because the fresh
    // session has never sent any other application command. Readback is separate.
    fn single_control(mut self, payload: &Value) -> Result<()> {
        if self.seq != 3 || self.last_peer.is_some() {
            bail!("control requires fresh session")
        }
        self.send(13, &serde_json::to_vec(payload)?, true)?;
        let reply = receive(&mut self.tcp, self.version, &self.key)?;
        if reply.command != 13 {
            bail!("unexpected control acknowledgement")
        }
        if !reply.payload.is_empty() {
            let v: Value = serde_json::from_slice(strip_header(self.version, &reply.payload)?)?;
            if !v.is_object() || v.get("Error").is_some() || v.get("Err").is_some() {
                bail!("invalid control acknowledgement")
            }
            let expected = payload.get("cid").and_then(Value::as_str);
            for cid in [v.get("cid"), v.get("data").and_then(|d| d.get("cid"))]
                .into_iter()
                .flatten()
            {
                if cid.as_str() != expected || expected.is_none() {
                    bail!("incorrect acknowledgement identity")
                }
            }
        }
        Ok(())
    }
    #[cfg(test)]
    fn request(&mut self, cmd: u32, payload: &Value, header: bool) -> Result<Frame> {
        let seq = self.send(cmd, &serde_json::to_vec(payload)?, header)?;
        self.recv(cmd, seq)
    }
}
fn query(cid: Option<&str>) -> Value {
    match cid {
        Some(c) => json!({"cid":c}),
        None => json!({}),
    }
}
fn command(cid: Option<&str>, dp: &str, value: bool, ts: u64) -> Value {
    let mut dps = serde_json::Map::new();
    dps.insert(dp.into(), Value::Bool(value));
    let mut data = json!({"dps":dps});
    if let Some(c) = cid {
        data["cid"] = json!(c);
        data["ctype"] = json!(0)
    }
    let mut body = json!({"protocol":5,"t":ts,"data":data});
    if let Some(c) = cid {
        body["cid"] = json!(c)
    }
    body
}
fn strip_header(v: Version, bytes: &[u8]) -> Result<&[u8]> {
    let tag = if v == Version::V34 { b"3.4" } else { b"3.5" };
    if bytes.starts_with(tag) {
        if bytes.len() < 15 || bytes[3..15] != [0; 12] {
            bail!("invalid protocol header")
        }
        Ok(&bytes[15..])
    } else {
        Ok(bytes)
    }
}
fn parsed_dps(v: Version, bytes: &[u8], cid: Option<&str>) -> Result<Value> {
    let bytes = strip_header(v, bytes)?;
    let val: Value = serde_json::from_slice(bytes)?;
    if !val.is_object() || val.get("Error").is_some() || val.get("Err").is_some() {
        bail!("invalid device reply")
    }
    let nested = val.get("data");
    let top = val.get("cid");
    let inner = nested.and_then(|x| x.get("cid"));
    if let Some(c) = cid {
        if top.is_none() && inner.is_none() {
            bail!("missing child identity")
        }
        if top.is_some_and(|x| x.as_str() != Some(c))
            || inner.is_some_and(|x| x.as_str() != Some(c))
        {
            bail!("incorrect child identity")
        }
    } else if top.is_some() || inner.is_some() {
        bail!("unexpected child response")
    }
    let a = val.get("dps");
    let b = nested.and_then(|x| x.get("dps"));
    if a.is_some() && b.is_some() && a != b {
        bail!("ambiguous response")
    }
    let dps = a
        .or(b)
        .filter(|x| x.is_object())
        .ok_or_else(|| anyhow::anyhow!("missing DP"))?;
    Ok(dps.clone())
}
#[path = "tuya_tcp_probe.rs"]
mod probe;
pub(crate) use probe::{
    capture_scene, listen_gateway_window, probe_read, read_gateway, read_poll_reports, read_sample,
    read_sys_sample, ListenerRetry,
};
#[cfg(test)]
use probe::{parse_gateway, read_sys_session, scene_report};

/// Fresh authenticated session per operation in the isolated control pilot.
pub struct TcpTransport {
    key: Zeroizing<[u8; 16]>,
    version: Version,
    target: Target,
    last: Option<Value>,
    address: SocketAddr,
}
impl TcpTransport {
    /// Load the key only; physical connections are fresh for each operation.
    pub fn connect(db: &Storage, vault: &Vault, target: &Target) -> Result<Self> {
        let encrypted: Vec<u8> = db.connection().query_row(
            "SELECT local_key FROM devices WHERE id=?1 AND address=?2 AND version=?3",
            rusqlite::params![
                target.device_id(),
                target.address().to_string(),
                target.version()
            ],
            |r| r.get(0),
        )?;
        Self::from_encrypted(vault, target, &encrypted)
    }
    pub(crate) fn from_encrypted(vault: &Vault, target: &Target, encrypted: &[u8]) -> Result<Self> {
        let key = vault.local_key(encrypted)?;
        let version = match target.version() {
            "3.4" => Version::V34,
            "3.5" => Version::V35,
            _ => bail!("unsupported version"),
        };
        Ok(Self {
            key,
            version,
            target: target.clone(),
            last: None,
            address: SocketAddr::V4(SocketAddrV4::new(target.address(), TUYA_TCP_PORT)),
        })
    }
    fn session(&self) -> Result<Session> {
        Session::connect(self.address, self.version, Zeroizing::new(*self.key))
    }
    pub(crate) fn last_readback(&self) -> Option<&Value> {
        self.last.as_ref()
    }
}
impl Transport for TcpTransport {
    fn read(&mut self, target: &Target) -> Result<Readback> {
        if target != &self.target {
            bail!("target mismatch")
        }
        self.last = None;
        let r = self.session()?.single_probe(target.child_id())?;
        let dps = parsed_dps(self.version, &r.payload, target.child_id())?;
        self.last = Some(dps.clone());
        Ok(Readback {
            source: target.source().into(),
            dps,
        })
    }
    fn write_once(&mut self, target: &Target, value: bool) -> Result<()> {
        if target != &self.target {
            bail!("target mismatch")
        }
        let ts = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        self.last = None;
        self.session()?
            .single_control(&command(target.child_id(), target.dp(), value, ts))
    }
}
#[cfg(test)]
#[path = "tuya_tcp_tests.rs"]
mod tests;

#[cfg(test)]
mod header_tests {
    use super::*;

    #[test]
    fn truncated_and_invalid_headers_do_not_reach_dps() -> Result<()> {
        for (v, tag) in [(Version::V34, b"3.4"), (Version::V35, b"3.5")] {
            let mut frame = tag.to_vec();
            frame.resize(15, 0);
            for len in 3..15 {
                assert!(strip_header(v, &frame[..len]).is_err());
            }
            frame.extend_from_slice(br#"{"dps":{"1":false}}"#);
            assert_eq!(parsed_dps(v, &frame, None)?, json!({"1":false}));
            frame[14] = 1;
            assert!(parsed_dps(v, &frame, None).is_err());
        }
        Ok(())
    }
}
