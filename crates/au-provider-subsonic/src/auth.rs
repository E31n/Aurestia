//! Subsonic authentication: an API key, or a salted MD5 token. A password never goes on the wire.

use md5::{Digest, Md5};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AuthStyle {
    ApiKey,
    Token,
}

/// A fresh salt from a seeded generator.
pub(crate) fn salt(seed: u64) -> String {
    let mut rng = fastrand::Rng::with_seed(seed);
    let mut bytes = [0u8; 8];
    rng.fill(&mut bytes);
    hex(&bytes)
}

/// `md5(password + salt)` in lowercase hex, as the Subsonic token login wants it.
pub(crate) fn token(password: &str, salt: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(password.as_bytes());
    hasher.update(salt.as_bytes());
    let digest = hasher.finalize();
    let bytes: &[u8] = digest.as_ref();
    hex(bytes)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}
