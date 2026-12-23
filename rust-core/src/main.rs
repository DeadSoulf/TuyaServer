//! Migration diagnostic and isolated TLS preview. No hardware control.
#![forbid(unsafe_code)]
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use tuyaserver_core::{storage::Storage, http::serve_preview};

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len()==3 && args[0]=="hikvision-probe" {return tuyaserver_core::hikvision::diagnose(Path::new(&args[1]), Path::new(&args[2]));}
    if args.len()==1 && args[0]=="--version" { println!("{}",env!("CARGO_PKG_VERSION")); } else if args.len()==2 && args[0]=="check-networks" { let raw=args[1].to_str().ok_or_else(||anyhow::anyhow!("invalid network list"))?; for n in raw.split(',').filter(|n|!n.is_empty()){ if tuyaserver_core::control::Network::parse(n).is_none(){bail!("invalid network CIDR")} } println!("ok"); } else if args.len()==2 && args[0]=="init" { println!("{}",tuyaserver_core::bootstrap::initialize(Path::new(&args[1]))?); } else if args.len() == 2 && args[0] == "check" {
        let mut db = Storage::open(Path::new(&args[1]))?;
        println!("{}", serde_json::to_string(&db.check()?)?);
    } else if args.len() == 3 && args[0] == "check-vault" {
        let db = Storage::open(Path::new(&args[1]))?;
        let vault = tuyaserver_core::vault::Vault::open(Path::new(&args[2]))?;
        let count = vault.check_device_keys(&db)?;
        println!("{}", serde_json::json!({"status":"ok","verified_local_keys":count}));
    } else if args.len() == 4 && args[0] == "probe-read" && args[3] == "--exclusive" {
        let db=Storage::open(Path::new(&args[1]))?;
        let vault=tuyaserver_core::vault::Vault::open(Path::new(&args[2]))?;
        let configured=std::env::var("TUYA_NETWORKS")?;
        let networks=configured.split(',').filter(|s|!s.trim().is_empty()).map(|s|tuyaserver_core::control::Network::parse(s.trim()).ok_or_else(||anyhow::anyhow!("invalid network allowlist"))).collect::<Result<Vec<_>>>()?;
        let report=tuyaserver_core::probe::run(&db,&vault,&networks)?;
        if report.is_empty(){bail!("no eligible online meter in allowlisted network")}
        println!("{}",serde_json::to_string(&report)?);
    } else if args.len() == 6 && args[0] == "poll-preview" && args[5] == "--exclusive" {
        let db=Storage::open(Path::new(&args[1]))?;
        let vault=tuyaserver_core::vault::Vault::open(Path::new(&args[2]))?;
        let configured=std::env::var("TUYA_NETWORKS")?;
        let networks=configured.split(',').filter(|s|!s.trim().is_empty()).map(|s|tuyaserver_core::control::Network::parse(s.trim()).ok_or_else(||anyhow::anyhow!("invalid network allowlist"))).collect::<Result<Vec<_>>>()?;
        let seconds:u64=args[3].to_str().ok_or_else(||anyhow::anyhow!("invalid seconds"))?.parse()?;
        let jobs:usize=args[4].to_str().ok_or_else(||anyhow::anyhow!("invalid job limit"))?.parse()?;
        println!("{}",serde_json::to_string(&tuyaserver_core::poll_worker::run(&db,&vault,&networks,seconds,jobs)?)?);
    } else if args.len() == 5 && args[0] == "poll-cache" && args[4] == "--exclusive" {
        let configured=std::env::var("TUYA_NETWORKS")?;
        let networks=configured.split(',').filter(|s|!s.trim().is_empty()).map(|s|tuyaserver_core::control::Network::parse(s.trim()).ok_or_else(||anyhow::anyhow!("invalid network allowlist"))).collect::<Result<Vec<_>>>()?;
        let seconds:u64=args[3].to_str().ok_or_else(||anyhow::anyhow!("invalid seconds"))?.parse()?;
        println!("{}",tuyaserver_core::permanent::run(Path::new(&args[1]),Path::new(&args[2]),&networks,seconds)?);
    } else if args.len() == 4 && args[0] == "check-cloud-cache" {
        let db=Storage::open(Path::new(&args[1]))?;
        let vault=tuyaserver_core::vault::Vault::open(Path::new(&args[2]))?;
        println!("{}",tuyaserver_core::cloud_cache::check(&db,&vault,Path::new(&args[3]))?);
    } else if args.len()==4 && args[0]=="migrate-cameras" && args[3]=="--exclusive" {
        let count=tuyaserver_core::camera_migration::migrate(Path::new(&args[1]),Path::new(&args[2]))?;
        println!("{}",serde_json::json!({"status":"ok","migrated_cameras":count}));
    } else if args.len()==3 && args[0]=="verify-web-release" {
        print!("{}",tuyaserver_core::maintenance::web_release_trusted(Path::new(&args[1]),Path::new(&args[2]),true)?.token());
    } else if args.len()==3 && args[0]=="backup" {
        println!("{}",tuyaserver_core::maintenance::backup(Path::new(&args[1]),Path::new(&args[2]))?);
    } else if args.len()==3 && args[0]=="verify-update" {
        println!("{}",tuyaserver_core::maintenance::verify_update(Path::new(&args[1]),Path::new(&args[2]))?);
    } else if args.len()==3 && args[0]=="cloud-import" && matches!(args[2].to_str(),Some("tuya"|"smartlife")) {
        println!("{}",tuyaserver_core::cloud_import::run(Path::new(&args[1]),args[2]=="tuya")?);
    } else if args.len()==3 && args[0]=="yandex-probe" {
        println!("{}",tuyaserver_core::yandex::probe(Path::new(&args[1]),Path::new(&args[2]))?);
    } else if args.len()==4 && args[0]=="yandex-sync" && args[3]=="--exclusive-oauth" {
        let count:u32=args[2].to_str().ok_or_else(||anyhow::anyhow!("invalid count"))?.parse()?;
        tuyaserver_core::yandex::run(Path::new(&args[1]),count)?;
    } else if args.len()==7 && args[0]=="serve-production" && args[6]=="--exclusive" {
        let port:u16=args[2].to_str().ok_or_else(||anyhow::anyhow!("invalid port"))?.parse()?;
        if port==0{bail!("explicit port required")}
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?
            .block_on(tuyaserver_core::http::serve_production(PathBuf::from(&args[1]),port,PathBuf::from(&args[3]),PathBuf::from(&args[4]),PathBuf::from(&args[5])))?;
    } else if args.len()==8 && args[0]=="serve-combined-preview" && args[7]=="--exclusive" {
        let port:u16=args[2].to_str().ok_or_else(||anyhow::anyhow!("invalid port"))?.parse()?;
        let seconds:u64=args[6].to_str().ok_or_else(||anyhow::anyhow!("invalid duration"))?.parse()?;
        if port==0{bail!("explicit port required")}
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?
            .block_on(tuyaserver_core::http::serve_combined(PathBuf::from(&args[1]),port,PathBuf::from(&args[3]),PathBuf::from(&args[4]),PathBuf::from(&args[5]),seconds))?;
    } else if args.len() == 7 && args[0] == "serve-control-preview" && args[6] == "--exclusive" {
        let port:u16=args[2].to_str().ok_or_else(||anyhow::anyhow!("invalid port"))?.parse()?;
        if port==0{bail!("explicit nonzero port required")}
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?
            .block_on(tuyaserver_core::http::serve_control_preview(PathBuf::from(&args[1]),port,PathBuf::from(&args[3]),PathBuf::from(&args[4]),PathBuf::from(&args[5])))?;
    } else if args.len() == 5 && args[0] == "serve-preview" {
        let port: u16 = args[2].to_str().ok_or_else(|| anyhow::anyhow!("Invalid port"))?.parse()?;
        if port == 0 { bail!("Explicit nonzero preview port required"); }
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?
            .block_on(serve_preview(PathBuf::from(&args[1]), port, PathBuf::from(&args[3]), PathBuf::from(&args[4])))?;
    } else {
        bail!("Usage: tuyaserver-core check <sqlite-backup> | check-vault <sqlite-backup> <master.key> | probe-read <sqlite-backup> <master.key> --exclusive | poll-preview <sqlite-backup> <master.key> <seconds:1-15> <jobs:1-16> --exclusive | poll-cache <rust-pilot.sqlite> <master.key> <seconds:0-3600> --exclusive | check-cloud-cache <sqlite-backup> <master.key> <yandex_inventory.enc> | backup <source.sqlite> <new-private-backup.sqlite> | verify-update <private-release-dir> <trusted-ed25519-public-key> | cloud-import <rust-cloud-pilot> <tuya-or-smartlife> | yandex-probe <master.key> <yandex_oauth.enc> | yandex-sync <rust-yandex-pilot> <iterations:0-100> --exclusive-oauth | serve-combined-preview <rust-pilot.sqlite> <port> <tls-cert.pem> <tls-key.pem> <master.key> <seconds:0-86400> --exclusive | serve-control-preview <rust-pilot.sqlite> <port> <tls-cert.pem> <tls-key.pem> <master.key> --exclusive | serve-preview <sqlite-backup> <port> <tls-cert.pem> <tls-key.pem>");
    }
    Ok(())
}
fn main() {
    if let Err(err) = run() {
        eprintln!("Migration command failed: {err}");
        std::process::exit(1);
    }
}
