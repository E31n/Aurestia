//! The lock around a shared lobby. A file of this app starts with its name and the version of the format, and the archive
//! after that is encrypted with a key which every copy of Aurestia has.
//!
//! The key is in the source of an open program, so it is no secret. It keeps files that were edited, damaged or packed
//! by hand away from people who cannot tell them apart. What makes a file safe to open are the checks of its contents.

use chacha20poly1305::aead::{AeadInOut, KeyInit};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use sha2::{Digest, Sha256};

use super::PackError;

/// How the name of a shared lobby ends.
pub const EXTENSION: &str = "aurx";

const NAME: &[u8] = b"AURX";
const VERSION: u8 = 1;
const NONCE: usize = 24;
const HEAD: usize = NAME.len() + 1;

fn cipher() -> XChaCha20Poly1305 {
    let key: [u8; 32] = Sha256::digest(b"Aurestia shared lobby, format 1").into();
    XChaCha20Poly1305::new(&Key::from(key))
}

/// Locks an archive.
pub fn seal(mut archive: Vec<u8>) -> Result<Vec<u8>, PackError> {
    // The same lobby gives the same file, and another lobby never uses the same numbers.
    let digest: [u8; 32] = Sha256::digest(&archive).into();
    let mut nonce = [0; NONCE];
    nonce.copy_from_slice(&digest[..NONCE]);
    let mut file = Vec::with_capacity(HEAD + NONCE + archive.len() + 16);
    file.extend_from_slice(NAME);
    file.push(VERSION);
    cipher()
        .encrypt_in_place(&XNonce::from(nonce), &file, &mut archive)
        .map_err(|_| PackError::TooLarge)?;
    file.extend_from_slice(&nonce);
    file.append(&mut archive);
    Ok(file)
}

/// Gives the archive back if this app has locked it and nobody has changed it since.
pub fn open(file: &[u8]) -> Result<Vec<u8>, PackError> {
    let (head, rest) = file.split_at_checked(HEAD).ok_or(PackError::NotLocked)?;
    if !head.starts_with(NAME) {
        return Err(PackError::NotLocked);
    }
    if head[NAME.len()] != VERSION {
        return Err(PackError::Newer);
    }
    let (nonce, body) = rest.split_first_chunk::<NONCE>().ok_or(PackError::Damaged)?;
    let mut archive = body.to_vec();
    cipher()
        .decrypt_in_place(&XNonce::from(*nonce), head, &mut archive)
        .map_err(|_| PackError::Damaged)?;
    Ok(archive)
}
