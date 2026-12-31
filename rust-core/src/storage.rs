//! Read-only access to SQLite schema 22. No key, password, or raw-DP projections.
use crate::{access::Policy, auth::{self, PublicAccount}};
use anyhow::{bail, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::Serialize;
use std::{path::Path, time::Duration};

pub const SCHEMA_VERSION: i64 = 22;
pub struct Storage { db: Connection }

#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub location: String,
    pub transport: String,
    pub online: Option<bool>,
    pub updated_at: Option<String>,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Favorites {
    pub sources: Vec<String>,
}

#[derive(Serialize)]
pub struct CheckReport {
    pub status: &'static str,
    pub engine: &'static str,
    pub schema_version: i64,
    pub integrity: &'static str,
    pub timezone_configured: bool,
    pub local_devices: i64,
    pub zigbee_nodes: i64,
    pub selected_cloud_records: i64,
    pub family_accounts: i64,
    pub permission_records: i64,
}

impl Storage {
    pub(crate) fn connection(&self) -> &Connection { &self.db }
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
        db.busy_timeout(Duration::from_secs(10))?;
        db.pragma_update(None, "query_only", true)?;
        let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version != SCHEMA_VERSION { bail!("Unsupported schema version: {version}"); }
        Ok(Self { db })
    }

    pub fn check(&mut self) -> Result<CheckReport> {
        let tx = self.db.transaction()?;
        let check: String = tx.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        if check != "ok" { bail!("Database integrity check failed"); }
        let count = |sql: &str| -> Result<i64> { Ok(tx.query_row(sql, [], |r| r.get(0))?) };
        let report = CheckReport {
            status: "ok", engine: "rust", schema_version: SCHEMA_VERSION, integrity: "ok",
            timezone_configured: count("SELECT COUNT(*) FROM system_timezone WHERE id=1")? == 1,
            local_devices: count("SELECT COUNT(*) FROM devices")?,
            zigbee_nodes: count("SELECT COUNT(*) FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id WHERE d.category='wg2'")?,
            selected_cloud_records: count("SELECT COUNT(*) FROM yandex_visible")?,
            family_accounts: count("SELECT COUNT(*) FROM users")?,
            permission_records: count("SELECT COUNT(*) FROM family_access")?,
        };
        tx.commit()?;
        Ok(report)
    }

    pub fn timezone(&self) -> Result<String> {
        Ok(self.db.query_row("SELECT name FROM system_timezone WHERE id=1", [], |r| r.get(0)).optional()?.unwrap_or_else(|| "UTC".into()))
    }

    /// Verify an existing account without changing the database or issuing a session.
    /// Rate-limit callers before invoking this expensive scrypt operation.
    pub fn verify_credentials(&self, username: &str, password: &str) -> Result<Option<PublicAccount>> {
        auth::verify_account(&self.db, username, password)
    }

    /// Read-only equivalent of GET /api/v1/favorites, after authentication.
    /// Use the same snapshot for account/ACL checks and favorites. The owner
    /// uses the legacy table; other accounts (including admins) use their own.
    pub fn favorites(&mut self, authenticated_username: &str) -> Result<Favorites> {
        let tx = self.db.transaction()?;
        let policy = Policy::load(&tx, authenticated_username)?;
        let sources = {
            let mut q = tx.prepare(if authenticated_username == "admin" {
                "SELECT source FROM device_favorites WHERE ?1='admin' ORDER BY source"
            } else {
                "SELECT source FROM user_favorites WHERE username=?1 ORDER BY source"
            })?;
            let mut sources = Vec::new();
            for row in q.query_map([authenticated_username], |r| r.get::<_, String>(0))? {
                let source = row?;
                if policy.can_view(&source) {
                    sources.push(source);
                }
            }
            sources
        };
        tx.commit()?;
        Ok(Favorites { sources })
    }

    /// Local and Zigbee inventory only. Encrypted cloud inventory is deliberately
    /// not read at this stage. No physical commands, no network discovery.
    pub fn local_inventory(&mut self, authenticated_username: &str) -> Result<Vec<Device>> {
        let tx = self.db.transaction()?;
        let out = Self::local_inventory_in(&tx, authenticated_username)?;
        tx.commit()?;
        Ok(out)
    }

    /// Caller must authenticate in this same read transaction.
    pub(crate) fn local_inventory_in(tx: &Connection, authenticated_username: &str) -> Result<Vec<Device>> {
        let policy = Policy::load(tx, authenticated_username)?;
        let mut out = Vec::new();
        {
            let mut q = tx.prepare("SELECT 'wifi:'||d.id,COALESCE(NULLIF(l.alias,''),d.name),COALESCE(l.location,''),CASE WHEN d.connection='online' THEN 1 WHEN d.connection='offline' THEN 0 ELSE NULL END,d.checked_at FROM devices d LEFT JOIN device_labels l ON l.source='wifi:'||d.id")?;
            for row in q.query_map([], |r| Ok(Device {id:r.get(0)?,name:r.get(1)?,location:r.get(2)?,transport:"wifi".into(),online:r.get(3)?,updated_at:r.get(4)?}))? {
                let d=row?;
                if policy.can_view(&d.id) { out.push(d); }
            }
        }
        {
            let mut q = tx.prepare("SELECT 'zigbee:'||n.gateway_id||'/'||n.cid,COALESCE(NULLIF(l.alias,''),NULLIF(n.name,''),'Узел '||n.cid),COALESCE(l.location,''),n.online,n.read_at FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id LEFT JOIN device_labels l ON l.source='zigbee:'||n.gateway_id||'/'||n.cid WHERE d.category='wg2'")?;
            for row in q.query_map([], |r| Ok(Device {id:r.get(0)?,name:r.get(1)?,location:r.get(2)?,transport:"zigbee".into(),online:r.get(3)?,updated_at:r.get(4)?}))? {
                let d=row?;
                if policy.can_view(&d.id) { out.push(d); }
            }
        }
        out.sort_by(|a,b| a.id.cmp(&b.id));
        Ok(out)
    }
}
