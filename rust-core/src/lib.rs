//! Native TuyaServer migration core. Read-only SQLite and TLS loopback preview; no hardware I/O.
#![forbid(unsafe_code)]

pub mod access;
pub mod auth;
pub mod noise_pairing;
pub mod storage;

pub mod http;

mod history;

pub mod control;
pub mod tuya_wire;

pub mod vault;
pub mod tuya_tcp;
mod edge_transport;
mod device_drivers;
mod driver_hints;

pub mod poll;
pub mod probe;

pub mod poll_worker;

mod cache;
pub mod permanent;

pub mod cloud_cache;

mod control_pilot;

mod sampling;

mod discovery;
mod esphome_native;
mod esphome_store;
mod modules;
mod frigate;
mod onvif;

pub mod yandex;

pub mod cloud_import;

mod automation;
mod event_feed;
mod event_queue;
pub mod command_ledger;
mod tariff;
mod zigbee_listener;
mod host_metrics;
mod scheduled;

pub mod maintenance;

mod smartlife;

mod scene_values;

mod controller_lock;

pub mod bootstrap;
pub mod camera_migration;

/// Vendor-neutral Video Core v2 (initial driver contract).
pub mod video_core;
pub mod hikvision;
