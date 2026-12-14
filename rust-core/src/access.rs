//! Household permissions compatible with Python access.Policy.
use anyhow::{bail, Result};
use rusqlite::{Connection, OptionalExtension};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role { Admin, Member, Guest }

#[derive(Debug)]
pub struct Policy {
    role: Role,
    grants: HashMap<String, String>,
}

impl Policy {
    // Called by a trusted server-side caller AFTER authentication, never from an
    // untrusted client username. Disabled and unknown users fail closed.
    pub fn load(db: &Connection, username: &str) -> Result<Self> {
        let account: Option<(String, bool)> = if username == "admin" {
            db.query_row("SELECT 'admin',1 FROM admin WHERE id=1", [], |r| Ok((r.get(0)?, r.get(1)?))).optional()?
        } else {
            db.query_row("SELECT role,enabled FROM users WHERE username=?1", [username], |r| Ok((r.get(0)?, r.get(1)?))).optional()?
        };
        let Some((role, true)) = account else { bail!("Unknown or disabled account"); };
        let role = match role.as_str() {
            "admin" => Role::Admin,
            "operator" => Role::Member,
            "viewer" => Role::Guest,
            _ => bail!("Unknown role"),
        };
        let mut grants = HashMap::new();
        if role != Role::Admin {
            let mut q = db.prepare("SELECT source,level FROM family_access WHERE username=?1 AND (source NOT LIKE 'yandex:%' OR substr(source,8) IN (SELECT cloud_id FROM yandex_visible))")?;
            for row in q.query_map([username], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
                let (source, level) = row?;
                if level == "view" || level == "control" { grants.insert(source, level); }
            }
        }
        Ok(Self { role, grants })
    }
    pub fn can_view_camera(&self, id: &str) -> bool {
        self.role == Role::Admin || self.grants.get(&format!("camera:{id}")).is_some_and(|v| v == "view")
    }
    pub fn can_view(&self, source: &str) -> bool {
        self.role == Role::Admin || self.grants.contains_key(source)
    }
    /// This is only the account permission; NOT a hardware allowlist or permission to write.
    pub fn control_granted(&self, source: &str) -> bool {
        self.role == Role::Admin || (self.role == Role::Member && self.grants.get(source).is_some_and(|level| level == "control"))
    }
}
