//! Verify both existing Python scrypt formats. Does not issue sessions or rewrite hashes.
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
