//! Authenticated read-only probes, phase samples and gateway discovery.
use super::*;
fn probe_error(error: &anyhow::Error, fallback: &'static str) -> &'static str {
    // Fixed labels only; never expose device-provided data, IP or keys.
    match error.to_string().as_str() {
        "unexpected sequence" => "unexpected_sequence",
        "unexpected command" => "unexpected_command",
        "invalid negotiation response" => "invalid_negotiation_response",
        "invalid negotiation HMAC" => "invalid_negotiation_hmac",
        "invalid HMAC" => "invalid_frame_hmac",
        "invalid GCM tag" => "invalid_frame_tag",
        "invalid padding" => "invalid_padding",
        "invalid ciphertext length" => "invalid_ciphertext_length",
        "invalid response length" => "invalid_response_length",
        "device rejected request" => "device_rejected_request",
        "replayed response" => "replayed_response",
        "unexpected prefix" => "unexpected_prefix",
        "connection closed" => "connection_closed",
        _ => fallback,
    }
}
/// Read-only probe. Returns count, never DP values or address. No CONTROL command.
pub(crate) fn probe_read(
    address: std::net::Ipv4Addr,
    version: &str,
    key: Zeroizing<[u8; 16]>,
    cid: Option<&str>,
) -> std::result::Result<usize, &'static str> {
    Ok(read_sample(address, version, key, cid)?
        .as_object()
        .ok_or("invalid_status_reply")?
        .len())
}
pub(crate) fn read_sample(
    address: std::net::Ipv4Addr,
    version: &str,
    key: Zeroizing<[u8; 16]>,
    cid: Option<&str>,
) -> std::result::Result<Value, &'static str> {
    let version = match version {
        "3.4" => Version::V34,
        "3.5" => Version::V35,
        _ => return Err("unsupported_version"),
    };
    let s = Session::connect(
        SocketAddr::V4(SocketAddrV4::new(address, super::TUYA_TCP_PORT)),
        version,
        key,
    )
    .map_err(|e| probe_error(&e, "connection_or_handshake_failed"))?;
    let r = s
        .single_probe(cid)
        .map_err(|e| probe_error(&e, "query_failed"))?;
    let dps = parsed_dps(version, &r.payload, cid).map_err(|_| "invalid_status_reply")?;
    if dps.as_object().ok_or("invalid_status_reply")?.is_empty() {
        return Err("empty_status");
    }
    Ok(dps)
}
/// Gateway/child polling only. Parse the normal reply before returning any
/// diagnostic reports. A failed read discards its reports conservatively.
pub(crate) fn read_poll_reports(
    address: std::net::Ipv4Addr,
    version: &str,
    key: Zeroizing<[u8; 16]>,
    cid: Option<&str>,
    known: &std::collections::BTreeSet<String>,
) -> Result<(Value, Vec<(String, Value)>)> {
    let v = match version {
        "3.4" => Version::V34,
        "3.5" => Version::V35,
        _ => bail!("unsupported version"),
    };
    let s = Session::connect(
        SocketAddr::V4(SocketAddrV4::new(address, super::TUYA_TCP_PORT)),
        v,
        key,
    )?;
    let (cmd, payload) = if cid.is_some() {
        (16, query(cid))
    } else {
        (
            64,
            json!({"reqType":"subdev_online_stat_query","data":{"cids":[]}}),
        )
    };
    let (f, reports) = s.read_with_reports(cmd, &payload, known)?;
    let data = if cmd == 64 {
        serde_json::to_value(parse_gateway(strip_header(v, &f.payload)?)?)?
    } else {
        parsed_dps(v, &f.payload, cid)?
    };
    if !data.is_object() || cmd == 16 && data.as_object().is_some_and(|d| d.is_empty()) {
        bail!("invalid poll reply")
    }
    Ok((data, reports))
}
/// Read a fresh status followed by an explicit DP6 report request, never CONTROL.
pub(crate) fn read_sys_sample(
    address: std::net::Ipv4Addr,
    version: &str,
    key: Zeroizing<[u8; 16]>,
    probe_phase: bool,
) -> std::result::Result<Value, &'static str> {
    let v = match version {
        "3.4" => Version::V34,
        "3.5" => Version::V35,
        _ => return Err("unsupported_version"),
    };
    let addr = SocketAddr::V4(SocketAddrV4::new(address, super::TUYA_TCP_PORT));
    let s = Session::connect(addr, v, key).map_err(|_| "connection_or_handshake_failed")?;
    read_sys_session(s, probe_phase)
}
pub(super) fn read_sys_session(
    mut s: Session,
    probe_phase: bool,
) -> std::result::Result<Value, &'static str> {
    let v = s.version;
    s.send(16, b"{}", false).map_err(|_| "query_failed")?;
    let deadline = Instant::now() + TIMEOUT;
    let mut first = None;
    let mut peer = None;
    for _ in 0..4 {
        let f = receive_until(&mut s.tcp, v, &s.key, deadline).map_err(|_| "query_failed")?;
        if f.command != 16 {
            return Err("unexpected_command");
        }
        if v == Version::V35 && peer.is_some_and(|x| f.sequence <= x) {
            return Err("replayed_response");
        }
        peer = Some(f.sequence);
        if !f.payload.is_empty() {
            first = Some(f);
            break;
        }
    }
    let first = first.ok_or("empty_status")?;
    let mut dp = parsed_dps(v, &first.payload, None).map_err(|_| "invalid_status_reply")?;
    if dp.get("6").and_then(crate::sampling::phase).is_some() {
        return Ok(dp);
    }
    dp.as_object_mut()
        .ok_or("invalid_status_reply")?
        .remove("6");
    if !probe_phase {
        return Ok(dp);
    }
    let Some(relay) = dp.get("16").and_then(Value::as_bool) else {
        return Ok(dp);
    };
    if s.send(18, br#"{"dpId":[6]}"#, false).is_err() {
        return Ok(dp);
    }
    let deadline = Instant::now() + std::time::Duration::from_millis(1500);
    for _ in 0..8 {
        let Ok(f) = receive_until(&mut s.tcp, v, &s.key, deadline) else {
            break;
        };
        if v == Version::V35 && peer.is_some_and(|x| f.sequence <= x) {
            break;
        }
        peer = Some(f.sequence);
        if !matches!(f.command, 8 | 18) || f.payload.is_empty() {
            continue;
        }
        let Ok(report) = parsed_dps(v, &f.payload, None) else {
            continue;
        };
        if report.get("16").is_some_and(|x| x.as_bool() != Some(relay)) {
            break;
        }
        if let Some(raw) = report
            .get("6")
            .filter(|x| crate::sampling::phase(x).is_some())
        {
            dp["6"] = raw.clone();
            break;
        }
    }
    Ok(dp)
}
/// Diagnostic capture of authenticated known Zigbee reports, never sends CONTROL.
/// A report must carry the same explicit known CID in every identity field.
pub(super) fn scene_report(
    v: Version,
    bytes: &[u8],
    known: &std::collections::BTreeSet<String>,
) -> Option<(String, Value)> {
    let raw: Value = serde_json::from_slice(strip_header(v, bytes).ok()?).ok()?;
    let cid = raw
        .get("cid")
        .or_else(|| raw.get("data").and_then(|d| d.get("cid")))?
        .as_str()?;
    if !known.contains(cid) {
        return None;
    }
    let dp = parsed_dps(v, bytes, Some(cid)).ok()?;
    let dp = crate::scene_values::bounded(&dp);
    if dp.as_object()?.is_empty() {
        return None;
    }
    Some((cid.to_owned(), dp))
}
pub(crate) fn capture_scene(
    address: std::net::Ipv4Addr,
    version: &str,
    key: Zeroizing<[u8; 16]>,
    did: &str,
    known: &std::collections::BTreeSet<String>,
) -> Result<Vec<Value>> {
    let v = match version {
        "3.4" => Version::V34,
        "3.5" => Version::V35,
        _ => bail!("unsupported version"),
    };
    if known.is_empty() || known.len() > 1000 {
        bail!("invalid diagnostic inventory")
    }
    let mut s = Session::connect(
        SocketAddr::V4(SocketAddrV4::new(address, super::TUYA_TCP_PORT)),
        v,
        key,
    )?;
    s.send(
        9,
        &serde_json::to_vec(&json!({"gwId":did,"devId":did}))?,
        false,
    )?;
    let end = Instant::now() + Duration::from_secs(12);
    let mut peer = None;
    let mut reports = vec![];
    for _ in 0..256 {
        if Instant::now() >= end || reports.len() >= 100 {
            break;
        }
        let f = match receive_until(&mut s.tcp, v, &s.key, end) {
            Ok(f) => f,
            Err(e)
                if e.downcast_ref::<std::io::Error>().is_some_and(|e| {
                    matches!(
                        e.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    )
                }) && Instant::now() >= end =>
            {
                break
            }
            Err(e) => return Err(e),
        };
        if v == Version::V35 && peer.is_some_and(|p| f.sequence <= p) {
            bail!("replayed scene frame")
        }
        peer = Some(f.sequence);
        if f.command != 8 || f.payload.is_empty() {
            continue;
        }
        if let Some((cid, dp)) = scene_report(v, &f.payload, known) {
            reports.push(json!({"cid":cid,"values":dp,"ts":jiff::Timestamp::now().as_second()}))
        }
    }
    Ok(reports)
}
/// Retry schedule for the opt-in isolated diagnostic receiver.
pub(crate) struct ListenerRetry {
    delay: u64,
}
impl ListenerRetry {
    pub(crate) fn new() -> Self {
        Self { delay: 1 }
    }
    pub(crate) fn failed(&mut self) -> Duration {
        let d = self.delay;
        self.delay = (d * 2).min(60);
        Duration::from_secs(d)
    }
    pub(crate) fn healthy(&mut self, elapsed: Duration) {
        if elapsed >= Duration::from_secs(30) {
            self.delay = 1
        }
    }
}
/// Experimental persistent diagnostic session. Not attached to the live
/// scheduler: parallel session support on physical hubs is unverified.
/// A timeout after frame start or any protocol error closes the session.
#[cfg(test)]
pub(super) fn listen_window(
    s: &mut Session,
    did: &str,
    known: &std::collections::BTreeSet<String>,
    end: Instant,
    heartbeat: Duration,
    emit: impl FnMut(String, Value),
) -> Result<()> {
    listen_until(s, did, known, end, heartbeat, || false, emit)
}
fn listen_until(
    s: &mut Session,
    did: &str,
    known: &std::collections::BTreeSet<String>,
    end: Instant,
    heartbeat: Duration,
    stopped: impl Fn() -> bool,
    mut emit: impl FnMut(String, Value),
) -> Result<()> {
    if heartbeat.is_zero() || known.is_empty() || known.len() > 1000 {
        bail!("invalid diagnostic session")
    }
    let mut due = Instant::now();
    let mut peer = None;
    let mut seen = std::collections::BTreeSet::new();
    let mut pending = false;
    let mut heartbeat_seen = std::collections::BTreeSet::new();
    let mut frames = 0usize;
    loop {
        let now = Instant::now();
        if stopped() || now >= end {
            return Ok(());
        }
        if frames >= 256 {
            bail!("diagnostic frame budget")
        }
        if now >= due {
            if pending {
                bail!("heartbeat not acknowledged")
            }
            s.send(
                9,
                &serde_json::to_vec(&json!({"gwId":did,"devId":did}))?,
                false,
            )?;
            due = Instant::now() + heartbeat;
            pending = true;
        }
        let remaining = end.min(due).saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            continue;
        }
        s.tcp
            .set_read_timeout(Some(remaining.min(Duration::from_millis(200))))?;
        let mut byte = [0; 1];
        match s.tcp.peek(&mut byte) {
            Ok(0) => bail!("connection closed"),
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                continue
            }
            Err(e) => return Err(e.into()),
        }
        let f = receive_until(
            &mut s.tcp,
            s.version,
            &s.key,
            end.min(Instant::now() + TIMEOUT),
        )?;
        frames += 1;
        if s.version == Version::V35 && peer.is_some_and(|p| f.sequence <= p) {
            bail!("replayed scene frame")
        }
        peer = Some(f.sequence);
        match f.command {
            9 => {
                if heartbeat_seen.insert(f.sequence) {
                    pending = false
                }
            }
            8 => {
                if seen.insert(f.sequence) {
                    if let Some((cid, dp)) = scene_report(s.version, &f.payload, known) {
                        emit(cid, dp)
                    }
                }
            }
            _ => bail!("unexpected diagnostic command"),
        }
    }
}
pub(crate) fn listen_gateway_window(
    address: SocketAddr,
    version: &str,
    key: Zeroizing<[u8; 16]>,
    did: &str,
    known: &std::collections::BTreeSet<String>,
    stopped: impl Fn() -> bool,
    emit: impl FnMut(String, Value),
) -> Result<()> {
    let v = match version {
        "3.4" => Version::V34,
        "3.5" => Version::V35,
        _ => bail!("unsupported version"),
    };
    if stopped() {
        return Ok(());
    }
    let mut s = Session::connect(address, v, key)?;
    listen_until(
        &mut s,
        did,
        known,
        Instant::now() + Duration::from_secs(60),
        Duration::from_secs(10),
        stopped,
        emit,
    )
}
pub(super) fn parse_gateway(bytes: &[u8]) -> Result<std::collections::BTreeMap<String, bool>> {
    let val: Value = serde_json::from_slice(bytes)?;
    if !matches!(
        val.get("reqType").and_then(Value::as_str),
        Some("subdev_online_stat_query" | "subdev_online_stat_report")
    ) {
        bail!("invalid gateway response")
    }
    let mut out = std::collections::BTreeMap::new();
    for (key, online) in [("online", true), ("offline", false)] {
        let list = val
            .get("data")
            .and_then(|d| d.get(key))
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow::anyhow!("missing gateway status"))?;
        if list.len() > 1000 {
            bail!("too many nodes")
        }
        for cid in list {
            let cid = cid
                .as_str()
                .filter(|c| {
                    !c.is_empty()
                        && c.len() <= 128
                        && c.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':'))
                })
                .ok_or_else(|| anyhow::anyhow!("invalid child id"))?;
            if out
                .insert(cid.to_owned(), online)
                .is_some_and(|prior| prior != online)
            {
                bail!("contradictory gateway status")
            }
        }
    }
    Ok(out)
}
pub(crate) fn read_gateway(
    address: std::net::Ipv4Addr,
    version: &str,
    key: Zeroizing<[u8; 16]>,
) -> std::result::Result<std::collections::BTreeMap<String, bool>, &'static str> {
    let v = match version {
        "3.4" => Version::V34,
        "3.5" => Version::V35,
        _ => return Err("unsupported_version"),
    };
    let s = Session::connect(
        SocketAddr::V4(SocketAddrV4::new(address, super::TUYA_TCP_PORT)),
        v,
        key,
    )
    .map_err(|e| probe_error(&e, "connection_or_handshake_failed"))?;
    let frame = s
        .single_read_request(
            64,
            &json!({"reqType":"subdev_online_stat_query","data":{"cids":[]}}),
        )
        .map_err(|e| probe_error(&e, "gateway_query_failed"))?;
    let body = strip_header(v, &frame.payload).map_err(|_| "invalid_gateway_header")?;
    parse_gateway(body).map_err(|e| match e.to_string().as_str() {
        "invalid gateway response" => "invalid_gateway_response_type",
        "missing gateway status" => "missing_gateway_status",
        "contradictory gateway status" => "contradictory_gateway_status",
        "invalid child id" => "invalid_gateway_child_id",
        "too many nodes" => "too_many_gateway_nodes",
        _ => "invalid_gateway_json",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gateway_status_is_bounded() -> Result<()> {
        let mut data = json!({"reqType":"subdev_online_stat_report",
            "data":{"online":(0..1000).map(|i|i.to_string()).collect::<Vec<_>>(),"offline":[]}});
        assert_eq!(parse_gateway(&serde_json::to_vec(&data)?)?.len(), 1000);
        let Value::Array(online) = &mut data["data"]["online"] else {
            anyhow::bail!("expected a list of gateway nodes");
        };
        online.push(json!("extra"));
        assert!(parse_gateway(&serde_json::to_vec(&data)?).is_err());
        Ok(())
    }

    #[test]
    fn diagnostics_never_forward_unknown_device_messages() {
        assert_eq!(
            probe_error(&anyhow::anyhow!("connection closed"), "read_failed"),
            "connection_closed"
        );
        assert_eq!(
            probe_error(&anyhow::anyhow!("private reply"), "read_failed"),
            "read_failed"
        );
    }
}
