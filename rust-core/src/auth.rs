//! Read-only verification of existing Python accounts and scrypt hashes.
//! Does not issue sessions or rewrite hashes. HTTP callers will need rate limits.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct PublicAccount {
    pub username: String,
    pub role: String,
    pub enabled: bool,
    pub owner: bool,
}

struct AccountRecord {
    public: PublicAccount,
    password: String,
    revision: i64,
}

fn account(db: &Connection, username: &str) -> Result<Option<AccountRecord>> {
    let record = if username == "admin" {
        db.query_row("SELECT password FROM admin WHERE id=1", [], |r| {
            Ok(AccountRecord {
                public: PublicAccount {
                    username: "admin".into(), role: "admin".into(),
                    enabled: true, owner: true,
                },
                password: r.get(0)?, revision: 0,
            })
        }).optional()?
    } else {
        db.query_row("SELECT username,role,enabled,password,revision FROM users WHERE username=?1",
            [username], |r| Ok(AccountRecord {
                public: PublicAccount {
                    username: r.get(0)?, role: r.get(1)?,
                    enabled: r.get::<_, i64>(2)? == 1, owner: false,
                },
                password: r.get(3)?, revision: r.get(4)?,
            })).optional()?
    };
    Ok(record)
}

/// Read-only credential validation against schema 22. No bearer token or
/// session is returned; callers must not treat this as a session validator.
/// Account mutations during password verification invalidate the result.
pub(crate) fn verify_account(db: &Connection, username: &str, password: &str) -> Result<Option<PublicAccount>> {
    if username.chars().count() > 40 || password.is_empty() || password.chars().count() > 256 {
        return Ok(None);
    }
    let username = username.trim().to_lowercase();
    if username.is_empty() {
        return Ok(None);
    }
    let original = account(db, &username)?;
    // Same scrypt work for unknown usernames as for the current hash format.
    let dummy = format!("scrypt-v2:{}:{}", "0".repeat(32), "0".repeat(128));
    let stored = original.as_ref().map_or(dummy.as_str(), |r| r.password.as_str());
    let valid = verify_password(password, stored);
    let Some(original) = original else { return Ok(None); };
    if !valid || !original.public.enabled ||
        !matches!(original.public.role.as_str(), "admin" | "operator" | "viewer") {
        return Ok(None);
    }
    let Some(current) = account(db, &username)? else { return Ok(None); };
    if current.public != original.public || current.revision != original.revision ||
        !bool::from(current.password.as_bytes().ct_eq(original.password.as_bytes())) {
        return Ok(None);
    }
    Ok(Some(current.public))
}

use scrypt::{scrypt, Params};
use subtle::ConstantTimeEq;

pub fn verify_password(password: &str, stored: &str) -> bool {
    if password.chars().count() > 256 || stored.len() > 200 {
        return false;
    }
    let parts: Vec<&str> = stored.split(':').collect();
    let (salt, expected, parallelism) = match parts.as_slice() {
        ["scrypt-v2", salt, expected] => (*salt, *expected, 3),
        [salt, expected] => (*salt, *expected, 1),
        _ => return false,
    };
    let lowercase_hex = |v: &str| v.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if salt.len() != 32 || expected.len() != 128 || !lowercase_hex(salt) || !lowercase_hex(expected) {
        return false;
    }
    let (Ok(salt), Ok(expected)) = (hex::decode(salt), hex::decode(expected)) else {
        return false;
    };
    let Ok(params) = Params::new(15, 8, parallelism, 64) else { return false; };
    let mut actual = [0u8; 64];
    scrypt(password.as_bytes(), &salt, &params, &mut actual).is_ok()
        && bool::from(actual.as_slice().ct_eq(expected.as_slice()))
}

#[cfg(test)]
mod tests {
    use super::*;
    // Deterministic synthetic Python hashlib.scrypt vectors, not real credentials.
    const LEGACY: &str = "01010101010101010101010101010101:66aff1e20c24f5c1782cba8cd2e79d26b5e63cdadd2483df04ec354ce4b632b2ba2c1f9f5a0ebd6d9005861232dfa468775e8ab7a0ec3f4359302529d4c5e41c";
    const CURRENT: &str = "scrypt-v2:01010101010101010101010101010101:792f46d1826e6db2970196c75454a8baf32d754dc8edbf4245c361af176b592f27cc75f3fc5004f40610968865aca01e1ed986eb10929aa0269468e639ec7f18";
    #[test]
    fn matches_python() {
        assert!(verify_password("RustMigrationTestOnly", LEGACY));
        assert!(verify_password("RustMigrationTestOnly", CURRENT));
        assert!(!verify_password("wrong", CURRENT));
    }
    #[test]
    fn rejects_bad_formats() {
        for hash in ["", "scrypt-v3:00:11", "00:ff", "scrypt-v2:a:b:c"] {
            assert!(!verify_password("test", hash));
        }
        assert!(!verify_password(&"x".repeat(257), CURRENT));
    }
}
