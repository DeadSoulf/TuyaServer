//! Migration diagnostic and isolated TLS preview. No hardware control.
#![forbid(unsafe_code)]
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use tuyaserver_core::{storage::Storage, http::serve_preview};

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 2 && args[0] == "check" {
        let mut db = Storage::open(Path::new(&args[1]))?;
        println!("{}", serde_json::to_string(&db.check()?)?);
    } else if args.len() == 5 && args[0] == "serve-preview" {
        let port: u16 = args[2].to_str().ok_or_else(|| anyhow::anyhow!("Invalid port"))?.parse()?;
        if port == 0 { bail!("Explicit nonzero preview port required"); }
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?
            .block_on(serve_preview(PathBuf::from(&args[1]), port, PathBuf::from(&args[3]), PathBuf::from(&args[4])))?;
    } else {
        bail!("Usage: tuyaserver-core check <sqlite-backup> | serve-preview <sqlite-backup> <port> <tls-cert.pem> <tls-key.pem>");
    }
    Ok(())
}
fn main() {
    if let Err(err) = run() {
        eprintln!("Migration command failed: {err}");
        std::process::exit(1);
    }
}
