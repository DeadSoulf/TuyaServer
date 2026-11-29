//! Local migration diagnostic. No listener, no credentials accepted on the command line.
#![forbid(unsafe_code)]
use anyhow::{bail, Result};
use std::path::Path;
use tuyaserver_core::storage::Storage;

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 2 || args[0] != "check" {
        bail!("Usage: tuyaserver-core check <sqlite-backup>");
    }
    let mut db = Storage::open(Path::new(&args[1]))?;
    let report = db.check()?;
    println!("{}", serde_json::to_string(&report)?);
    Ok(())
}
fn main() {
    if let Err(err) = run() {
        eprintln!("Migration check failed: {err}");
        std::process::exit(1);
    }
}
