//! What was reviewed is known byte for byte, by its SHA-256.

use sha2::{Digest, Sha256};

/// SHA-256 of `bytes`, as lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(Sha256::new().chain_update(bytes))
}

/// A stable digest of a folder's files, sorted by path, for a review that has no archive bytes.
pub(super) fn folder_hash(files: &[super::StagedFile]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"aurestia-widget-folder\0");
    for file in files {
        hasher.update((file.path.len() as u64).to_le_bytes());
        hasher.update(file.path.as_bytes());
        hasher.update((file.bytes.len() as u64).to_le_bytes());
        hasher.update(&file.bytes);
    }
    hex(hasher)
}

fn hex(hasher: Sha256) -> String {
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}
