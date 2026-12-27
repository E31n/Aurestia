//! Validate the pinned ZIP and extract into a private staging directory.
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use au_contracts::error::ErrorCode;
use au_lyrics::ja::{DictSource, Japanese};

use super::super::packs::digest;
use super::{BAD, CANCELLED, DISK};

pub(super) fn unpack(
    root: &Path,
    limit: u64,
    hash: &str,
    bytes: Vec<u8>,
    cancelled: impl Fn() -> bool,
) -> Result<tempfile::TempDir, ErrorCode> {
    if bytes.len() as u64 != limit || digest(&bytes) != hash {
        return Err(BAD);
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| BAD)?;
    fs::create_dir_all(root).map_err(|_| DISK)?;
    if zip.len() > 16 {
        return Err(BAD);
    }
    let stage = tempfile::tempdir_in(root).map_err(|_| DISK)?;
    let mut remaining = 768 * 1024 * 1024_u64;
    let mut buffer = vec![0; 64 * 1024];
    for index in 0..zip.len() {
        if cancelled() {
            return Err(CANCELLED);
        }
        let mut file = zip.by_index(index).map_err(|_| BAD)?;
        if file.is_dir() {
            continue;
        }
        let name = file.name().map_err(|_| BAD)?;
        let leaf = match name.split_once('/') {
            Some(("lindera-ipadic" | "lindera-sudachidict", file)) => file,
            None => name.as_ref(),
            _ => return Err(BAD),
        };
        if !file.is_file()
            || file.is_symlink()
            || file.size() > remaining
            || !matches!(
                leaf,
                "NOTICE.txt"
                    | "metadata.json"
                    | "char_def.bin"
                    | "unk.bin"
                    | "dict.trie"
                    | "dict.vals"
                    | "dict.valsidx"
                    | "dict.words"
                    | "dict.wordsidx"
                    | "matrix.mtx"
            )
        {
            return Err(BAD);
        }
        let mut output = fs::File::create_new(stage.path().join(leaf)).map_err(|_| DISK)?;
        loop {
            if cancelled() {
                return Err(CANCELLED);
            }
            let n = file.read(&mut buffer).map_err(|_| BAD)?;
            if n == 0 {
                break;
            }
            remaining = remaining.checked_sub(n as u64).ok_or(BAD)?;
            output.write_all(&buffer[..n]).map_err(|_| DISK)?;
        }
        output.sync_all().map_err(|_| DISK)?;
    }
    if cancelled() {
        return Err(CANCELLED);
    }
    if !stage.path().join("NOTICE.txt").is_file() {
        return Err(BAD);
    }
    Japanese::load(DictSource::Directory(stage.path().to_owned())).map_err(|_| BAD)?;
    if cancelled() {
        return Err(CANCELLED);
    }
    fs::File::create_new(stage.path().join(".complete"))
        .and_then(|file| file.sync_all())
        .map_err(|_| DISK)?;
    Ok(stage)
}
