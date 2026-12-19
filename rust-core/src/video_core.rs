//! Video Core v2: vendor-neutral capabilities and driver selection.
//! This module is intentionally inert: no camera login, streaming or relay control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverKind { Hikvision, Onvif, Rtsp }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability { Live, Substream, Snapshot, Ptz, Events, Archive, Intercom, TwoWayAudio, DoorRelay }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamProfile { Main, Sub }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceDescriptor {
    pub id: String,
    pub manufacturer: String,
    pub model: String,
    pub onvif_available: bool,
    pub rtsp_available: bool,
}
pub trait CameraDriver: Send + Sync {
    fn kind(&self) -> DriverKind;
    fn supports(&self, capability: Capability) -> bool;
}
/// Hikvision takes precedence only when the device is identified as Hikvision.
/// Availability and capabilities must be established by a real driver probe.
pub fn preferred_driver(device: &DeviceDescriptor) -> Option<DriverKind> {
    if device.manufacturer.eq_ignore_ascii_case("hikvision") ||
        device.model.to_ascii_uppercase().starts_with("DS-") {
        return Some(DriverKind::Hikvision);
    }
    if device.onvif_available { Some(DriverKind::Onvif) }
    else if device.rtsp_available { Some(DriverKind::Rtsp) }
    else { None }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn hikvision_preferred() {
        let d=DeviceDescriptor{id:"cam_1".into(),manufacturer:"Hikvision".into(),model:"DS-KB8113-IME1(B)".into(),onvif_available:true,rtsp_available:true};
        assert_eq!(preferred_driver(&d),Some(DriverKind::Hikvision));
    }
    #[test] fn onvif_fallback() {
        let d=DeviceDescriptor{id:"cam_2".into(),manufacturer:"Generic".into(),model:"IPC".into(),onvif_available:true,rtsp_available:true};
        assert_eq!(preferred_driver(&d),Some(DriverKind::Onvif));
    }
    #[test] fn unknown_not_assumed() {
        let d=DeviceDescriptor{id:"cam_3".into(),manufacturer:"Unknown".into(),model:"Unknown".into(),onvif_available:false,rtsp_available:false};
        assert_eq!(preferred_driver(&d),None);
    }
}

use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// Non-invasive reachability probe. A reachable RTSP port is NOT proof of decodable video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportProbe { Reachable, Unreachable, InvalidAddress }
pub fn probe_rtsp_transport(address: &str, port: u16, timeout: Duration) -> TransportProbe {
    if port == 0 || timeout.is_zero() { return TransportProbe::InvalidAddress; }
    let addr: std::net::IpAddr = match address.parse() {
        Ok(ip) => ip,
        Err(_) => return TransportProbe::InvalidAddress,
    };
    match TcpStream::connect_timeout(&SocketAddr::new(addr,port),timeout) {
        Ok(_) => TransportProbe::Reachable,
        Err(_) => TransportProbe::Unreachable,
    }
}
#[cfg(test)]
mod transport_tests {
    use super::*;
    #[test] fn reject_invalid_address_without_network() {
        assert_eq!(probe_rtsp_transport("bad-address",554,Duration::from_millis(100)),TransportProbe::InvalidAddress);
        assert_eq!(probe_rtsp_transport("127.0.0.1",0,Duration::from_millis(100)),TransportProbe::InvalidAddress);
    }
    #[test] fn local_listener_is_reachable() {
        let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port=listener.local_addr().unwrap().port();
        assert_eq!(probe_rtsp_transport("127.0.0.1",port,Duration::from_millis(300)),TransportProbe::Reachable);
    }
}
