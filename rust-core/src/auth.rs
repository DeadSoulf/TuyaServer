//! Read-only verification of existing Python accounts and scrypt hashes.
//! Password verification and bounded, in-memory mobile sessions. No database writes.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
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
                    username: "admin".into(),
                    role: "admin".into(),
                    enabled: true,
                    owner: true,
                },
                password: r.get(0)?,
                revision: 0,
            })
        })
        .optional()?
    } else {
        db.query_row(
            "SELECT username,role,enabled,password,revision FROM users WHERE username=?1",
            [username],
            |r| {
                Ok(AccountRecord {
                    public: PublicAccount {
                        username: r.get(0)?,
                        role: r.get(1)?,
                        enabled: r.get::<_, i64>(2)? == 1,
                        owner: false,
                    },
                    password: r.get(3)?,
                    revision: r.get(4)?,
                })
            },
        )
        .optional()?
    };
    Ok(record)
}

/// Read-only credential validation against schema 22. No bearer token or
/// session is returned; callers must not treat this as a session validator.
/// Account mutations during password verification invalidate the result.
fn verify_record(db: &Connection, username: &str, password: &str) -> Result<Option<AccountRecord>> {
    if username.chars().count() > 40 || password.is_empty() || password.chars().count() > 256 {
        return Ok(None);
    }
    let username = username.trim().to_lowercase();
    if username.is_empty() {
        return Ok(None);
    }
    let original = account(db, &username)?;
    // Run both supported work factors for every well-formed login, including
    // absent accounts. Legacy/current hashes must not reveal account existence.
    let dummy_legacy = format!("{}:{}", "0".repeat(32), "0".repeat(128));
    let dummy_current = format!("scrypt-v2:{}", dummy_legacy);
    let stored = original.as_ref().map(|r| r.password.as_str());
    let current_hash = stored.filter(|s| valid_hash_format(s, true));
    let legacy_hash = stored.filter(|s| valid_hash_format(s, false));
    let current = verify_password(password, current_hash.unwrap_or(&dummy_current));
    let legacy = verify_password(password, legacy_hash.unwrap_or(&dummy_legacy));
    let valid = (current_hash.is_some() && current) || (legacy_hash.is_some() && legacy);
    let Some(original) = original else {
        return Ok(None);
    };
    if !valid
        || !original.public.enabled
        || !matches!(
            original.public.role.as_str(),
            "admin" | "operator" | "viewer"
        )
    {
        return Ok(None);
    }
    let Some(current) = account(db, &username)? else {
        return Ok(None);
    };
    if current.public != original.public
        || current.revision != original.revision
        || !bool::from(
            current
                .password
                .as_bytes()
                .ct_eq(original.password.as_bytes()),
        )
    {
        return Ok(None);
    }
    Ok(Some(current))
}

pub(crate) fn verify_account(
    db: &Connection,
    username: &str,
    password: &str,
) -> Result<Option<PublicAccount>> {
    Ok(verify_record(db, username, password)?.map(|r| r.public))
}

// Unpadded base64url encoding of a 32-byte session token.
pub(crate) const SESSION_TOKEN_LEN: usize = 43;
use base64ct::{Base64UrlUnpadded, Encoding};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

pub const SESSION_TTL: u64 = 43_200;
const MAX_SESSIONS: usize = 512;
const MAX_ATTEMPTS: usize = 8;
type Fingerprint = [u8; 32];
fn fingerprint(s: &str) -> Fingerprint {
    Sha256::digest(s.as_bytes()).into()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Audience {
    Mobile,
    Web,
}
struct Session {
    peer: Option<std::net::Ipv4Addr>,
    audience: Audience,
    user: PublicAccount,
    revision: i64,
    password: Fingerprint,
    expires: Instant,
}
#[derive(Default)]
struct SessionState {
    attempts: VecDeque<Instant>,
    sessions: HashMap<Fingerprint, Session>,
}
#[derive(Default)]
pub(crate) struct Sessions(Mutex<SessionState>);
#[derive(Serialize)]
pub(crate) struct LoginReply {
    pub access_token: String,
    pub token_type: &'static str,
    pub expires_in: u64,
    pub user: PublicAccount,
}
pub(crate) enum LoginResult {
    Accepted(LoginReply),
    Invalid,
    Limited,
}

impl Sessions {
    fn state(&self) -> Result<MutexGuard<'_, SessionState>> {
        self.0
            .lock()
            .map_err(|_| anyhow::anyhow!("Session state unavailable"))
    }
    pub(crate) fn permit_login(&self) -> Result<bool> {
        let now = Instant::now();
        let mut state = self.state()?;
        while state
            .attempts
            .front()
            .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60))
        {
            state.attempts.pop_front();
        }
        if state.attempts.len() >= MAX_ATTEMPTS {
            return Ok(false);
        }
        state.attempts.push_back(now);
        Ok(true)
    }
    // Both audiences share the login limiter and bounded session store.
    pub(crate) fn login(
        &self,
        db: &Connection,
        username: &str,
        password: &str,
    ) -> Result<LoginResult> {
        self.login_for(db, username, password, Audience::Mobile)
    }
    pub(crate) fn login_for(
        &self,
        db: &Connection,
        username: &str,
        password: &str,
        audience: Audience,
    ) -> Result<LoginResult> {
        self.login_from(db, username, password, audience, None)
    }
    pub(crate) fn login_from(
        &self,
        db: &Connection,
        username: &str,
        password: &str,
        audience: Audience,
        peer: Option<std::net::Ipv4Addr>,
    ) -> Result<LoginResult> {
        if peer.is_some() && audience != Audience::Web {
            anyhow::bail!("invalid audience")
        }
        let ttl = if peer.is_some() {
            30 * 86400
        } else {
            SESSION_TTL
        };
        if !self.permit_login()? {
            return Ok(LoginResult::Limited);
        }
        let Some(record) = verify_record(db, username, password)? else {
            return Ok(LoginResult::Invalid);
        };
        let mut random = [0u8; 32];
        getrandom::getrandom(&mut random)
            .map_err(|_| anyhow::anyhow!("Random generator unavailable"))?;
        let mut state = self.state()?;
        let now = Instant::now();
        state.sessions.retain(|_, s| s.expires > now);
        let token = Base64UrlUnpadded::encode_string(&random);
        let digest = fingerprint(&token);
        if state.sessions.contains_key(&digest) {
            anyhow::bail!("Token collision");
        }
        if state.sessions.len() >= MAX_SESSIONS {
            if let Some(old) = state
                .sessions
                .iter()
                .min_by_key(|(_, s)| s.expires)
                .map(|(k, _)| *k)
            {
                state.sessions.remove(&old);
            }
        }
        let user = record.public;
        state.sessions.insert(
            digest,
            Session {
                audience,
                peer,
                user: user.clone(),
                revision: record.revision,
                password: fingerprint(&record.password),
                expires: now + Duration::from_secs(ttl),
            },
        );
        Ok(LoginResult::Accepted(LoginReply {
            access_token: token,
            token_type: "Bearer",
            expires_in: ttl,
            user,
        }))
    }
    pub(crate) fn principal(&self, db: &Connection, token: &str) -> Result<Option<PublicAccount>> {
        self.principal_for(db, token, Audience::Mobile)
    }
    pub(crate) fn principal_for(
        &self,
        db: &Connection,
        token: &str,
        audience: Audience,
    ) -> Result<Option<PublicAccount>> {
        self.principal_from(db, token, audience, None)
    }
    pub(crate) fn principal_from(
        &self,
        db: &Connection,
        token: &str,
        audience: Audience,
        peer: Option<std::net::Ipv4Addr>,
    ) -> Result<Option<PublicAccount>> {
        if token.len() != SESSION_TOKEN_LEN
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Ok(None);
        }
        let key = fingerprint(token);
        let mut state = self.state()?;
        let Some(s) = state.sessions.get(&key) else {
            return Ok(None);
        };
        if s.audience != audience || (s.peer.is_some() && s.peer != peer) {
            return Ok(None);
        }
        let valid = s.expires > Instant::now()
            && account(db, &s.user.username)?.is_some_and(|r| {
                r.public.enabled
                    && r.public == s.user
                    && r.revision == s.revision
                    && bool::from(fingerprint(&r.password).ct_eq(&s.password))
            });
        if !valid {
            state.sessions.remove(&key);
            return Ok(None);
        }
        Ok(state.sessions.get(&key).map(|s| s.user.clone()))
    }
    pub(crate) fn revoke_user(&self, user: &str) -> Result<()> {
        self.state()?
            .sessions
            .retain(|_, s| s.user.username != user);
        Ok(())
    }
    pub(crate) fn revoke_mobile(&self) -> Result<usize> {
        let mut state = self.state()?;
        let n = state.sessions.len();
        state.sessions.retain(|_, s| s.audience != Audience::Mobile);
        Ok(n - state.sessions.len())
    }
    pub(crate) fn revoke(&self, token: &str) -> Result<()> {
        self.revoke_for(token, Audience::Mobile)
    }
    pub(crate) fn revoke_for(&self, token: &str, audience: Audience) -> Result<()> {
        let mut state = self.state()?;
        let k = fingerprint(token);
        if state
            .sessions
            .get(&k)
            .is_some_and(|s| s.audience == audience)
        {
            state.sessions.remove(&k);
        }
        Ok(())
    }
}

use scrypt::{scrypt, Params};
use subtle::ConstantTimeEq;

pub(crate) fn hash_password(password: &str) -> Result<String> {
    if !(6..=256).contains(&password.chars().count()) || password.chars().any(char::is_control) {
        anyhow::bail!("invalid password length")
    }
    let mut salt = [0u8; 16];
    getrandom::getrandom(&mut salt).map_err(|_| anyhow::anyhow!("random source failed"))?;
    let params =
        Params::new(15, 8, 3, 64).map_err(|_| anyhow::anyhow!("invalid scrypt parameters"))?;
    let mut hash = zeroize::Zeroizing::new([0u8; 64]);
    scrypt(password.as_bytes(), &salt, &params, &mut *hash)
        .map_err(|_| anyhow::anyhow!("password hashing failed"))?;
    Ok(format!(
        "scrypt-v2:{}:{}",
        hex::encode(salt),
        hex::encode(&*hash)
    ))
}
fn valid_hash_format(stored: &str, current: bool) -> bool {
    let raw = if current {
        match stored.strip_prefix("scrypt-v2:") {
            Some(s) => s,
            None => return false,
        }
    } else {
        stored
    };
    raw.split_once(':').is_some_and(|(salt, hash)| {
        salt.len() == 32
            && hash.len() == 128
            && salt
                .bytes()
                .chain(hash.bytes())
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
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
    let lowercase_hex = |v: &str| {
        v.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    if salt.len() != 32 || expected.len() != 128 || !lowercase_hex(salt) || !lowercase_hex(expected)
    {
        return false;
    }
    let (Ok(salt), Ok(expected)) = (hex::decode(salt), hex::decode(expected)) else {
        return false;
    };
    let Ok(params) = Params::new(15, 8, parallelism, 64) else {
        return false;
    };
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
    fn sessions_revoke_on_account_change_logout_and_expiry() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE admin(id INTEGER PRIMARY KEY,password TEXT); CREATE TABLE users(username TEXT PRIMARY KEY,role TEXT,enabled INTEGER,password TEXT,revision INTEGER);").unwrap();
        db.execute("INSERT INTO admin VALUES(1,?1)", [CURRENT])
            .unwrap();
        db.execute(
            "INSERT INTO users VALUES('member','operator',1,?1,1)",
            [CURRENT],
        )
        .unwrap();
        let sessions = Sessions::default();
        let login = |name| match sessions.login(&db, name, "RustMigrationTestOnly").unwrap() {
            LoginResult::Accepted(reply) => reply.access_token,
            _ => panic!("synthetic login failed"),
        };
        let one = login("admin");
        let two = login("admin");
        assert_ne!(one, two);
        assert_eq!(one.len(), 43);
        assert!(sessions.principal(&db, &one).unwrap().is_some());
        assert!(sessions.principal(&db, "invalid").unwrap().is_none());
        sessions.revoke(&one).unwrap();
        assert!(sessions.principal(&db, &one).unwrap().is_none());
        db.execute("UPDATE admin SET password=?1", [LEGACY])
            .unwrap();
        assert!(sessions.principal(&db, &two).unwrap().is_none());
        let three = login("member");
        db.execute("UPDATE users SET revision=2 WHERE username='member'", [])
            .unwrap();
        assert!(sessions.principal(&db, &three).unwrap().is_none());
        let four = login("member");
        db.execute("UPDATE users SET enabled=0 WHERE username='member'", [])
            .unwrap();
        assert!(sessions.principal(&db, &four).unwrap().is_none());
        let five = login("admin");
        sessions
            .state()
            .unwrap()
            .sessions
            .get_mut(&fingerprint(&five))
            .unwrap()
            .expires = Instant::now();
        assert!(sessions.principal(&db, &five).unwrap().is_none());
        // Password hashing may take longer than a login-rate window in debug builds.
        // Verify the limiter independently of the time spent in scrypt.
        sessions.state().unwrap().attempts.clear();
        assert!(matches!(
            sessions.login(&db, "admin", "wrong").unwrap(),
            LoginResult::Invalid
        ));
    }
    #[test]
    fn login_limit_and_expiry_do_not_depend_on_password_hash_speed() {
        let sessions = Sessions::default();
        let db = Connection::open_in_memory().unwrap();
        // A limited request must return before looking up any account.
        {
            let mut state = sessions.state().unwrap();
            let now = Instant::now();
            state.attempts = std::iter::repeat(now).take(MAX_ATTEMPTS).collect();
        }
        assert!(matches!(
            sessions.login(&db, "admin", "wrong").unwrap(),
            LoginResult::Limited
        ));
        assert!(matches!(
            sessions
                .login_for(&db, "admin", "wrong", Audience::Web)
                .unwrap(),
            LoginResult::Limited
        ));
        {
            let mut state = sessions.state().unwrap();
            let expired = Instant::now().checked_sub(Duration::from_secs(61)).unwrap();
            state.attempts = std::iter::repeat(expired).take(MAX_ATTEMPTS).collect();
        }
        assert!(sessions.permit_login().unwrap());
        assert_eq!(sessions.state().unwrap().attempts.len(), 1);
        for _ in 1..MAX_ATTEMPTS {
            assert!(sessions.permit_login().unwrap());
        }
        assert!(!sessions.permit_login().unwrap());
    }
    #[test]
    fn rejects_bad_formats() {
        for hash in ["", "scrypt-v3:00:11", "00:ff", "scrypt-v2:a:b:c"] {
            assert!(!verify_password("test", hash));
        }
        assert!(!verify_password(&"x".repeat(257), CURRENT));
    }
}

#[test]
fn remembered_web_session_is_peer_bound() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE admin(id INTEGER PRIMARY KEY,password TEXT);INSERT INTO admin VALUES(1,'fixture')").unwrap();
    let sessions = Sessions::default();
    let peer = Some(std::net::Ipv4Addr::new(192, 168, 1, 7));
    let token = "a".repeat(SESSION_TOKEN_LEN);
    sessions.state().unwrap().sessions.insert(
        fingerprint(&token),
        Session {
            peer,
            audience: Audience::Web,
            user: account(&db, "admin").unwrap().unwrap().public,
            revision: 0,
            password: fingerprint("fixture"),
            expires: Instant::now() + Duration::from_secs(100),
        },
    );
    let valid = |addr| {
        sessions
            .principal_from(&db, &token, Audience::Web, addr)
            .unwrap()
            .is_some()
    };
    assert!(!valid(None));
    assert!(!valid(Some(std::net::Ipv4Addr::new(192, 168, 1, 8))));
    assert!(sessions.principal(&db, &token).unwrap().is_none());
    assert!(valid(peer));
    sessions.revoke_for(&token, Audience::Web).unwrap();
    assert!(!valid(peer));
}
