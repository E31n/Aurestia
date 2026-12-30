//! No ZIP paths are written to disk. Only the two expected UTF-8 files can enter the sandbox.

use std::fmt::Write as _;
use std::fs;
use std::io::{Cursor, Read};
use std::path::Path;

use au_platform::plugins::{Found, Manifest, parse_manifest};
use sha2::{Digest, Sha256};

const MANIFEST: u64 = 64 * 1024;
const SCRIPT: u64 = 2 * 1024 * 1024;
pub(super) const MAX_ZIP: u64 = 3 * 1024 * 1024;

pub(super) fn hex(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(64);
    for b in bytes {
        let _ = write!(result, "{b:02x}");
    }
    result
}

// SHA-256(plugin.json || NUL || main.js) with LF endings from the official
// v1.0.0 and v1.1.0 tags, plus the YouTube Music 1.1.0 source at 779d31a.
// An imported folder supplies neither the trust decision nor a download address.
pub(super) const PINS: &[(&str, &str, &str)] = &[
    (
        "metal-scar",
        "1.0.0",
        "fd557b35b7f07469e2b7c3df7a4c573336ad7e7deadcf420271459e7ce20179b",
    ),
    (
        "monster-siren",
        "1.0.0",
        "9f386cae6fdedba6455c4d6d2af0af13488ad747b8dc3b6bae90c87826a3ab62",
    ),
    (
        "spotify",
        "1.0.0",
        "fca1140e0ec84ec61de041086ef733ed49460a1bf9e16a8ee6e7c65449abb85c",
    ),
    (
        "youtube-music",
        "1.0.0",
        "5dedad9c387ef49beef5355438303c46b48280330d02513c310718022749dab3",
    ),
    (
        "youtube-music",
        "1.1.0",
        "2fca60cd149bc82a9c5f24344f21386826e68adfc61634411ba011869319eabf",
    ),
];

fn pin(id: &str, version: &str) -> Option<&'static str> {
    PINS.iter()
        .find_map(|&(name, release, hash)| (name == id && release == version).then_some(hash))
}

pub(super) fn read(path: &Path, max: u64) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path).ok()?.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

pub(super) fn official(found: &Found) -> Option<&'static str> {
    let installed = found.manifest.as_ref().ok()?;
    let expected = pin(&installed.id, &installed.version)?;
    if !fs::symlink_metadata(&found.folder).ok()?.is_dir() {
        return None;
    }
    let text = String::from_utf8(read(&found.folder.join("plugin.json"), MANIFEST)?).ok()?;
    let main = String::from_utf8(read(&found.folder.join("main.js"), SCRIPT)?).ok()?;
    let digest = Sha256::new()
        .chain_update(text.replace("\r\n", "\n").as_bytes())
        .chain_update([0])
        .chain_update(main.replace("\r\n", "\n").as_bytes())
        .finalize();
    (hex(&digest) == expected && parse_manifest(&text).ok()?.eq(installed)).then_some(expected)
}

pub(super) fn version(s: &str) -> Option<[u32; 3]> {
    let mut parts = s.split('.');
    let mut next = || {
        let part = parts.next()?;
        let n: u32 = part.parse().ok()?;
        (n.to_string() == part).then_some(n)
    };
    let value = [next()?, next()?, next()?];
    parts.next().is_none().then_some(value)
}

pub struct Script {
    pub manifest: Manifest,
    pub main: String,
    pub digest: String,
}

pub(super) fn verified(bytes: &[u8], digest: &str) -> bool {
    digest
        .strip_prefix("sha256:")
        .is_some_and(|expected| expected == hex(&Sha256::digest(bytes)))
}

/// Used both before staging a download and before running an installed copy.
pub(super) fn unpack(old: &Manifest, bytes: &[u8], digest: &str) -> Option<Script> {
    if !verified(bytes, digest) {
        return None;
    }
    let (manifest, main) = script_files(&old.id, bytes)?;
    let new = parse_manifest(&manifest).ok()?;
    if new.id != old.id
        || new.author != old.author
        || new.main.as_deref() != Some("main.js")
        || !new.run.is_empty()
        || new.page != old.page
        || new.settings != old.settings
        || new.hosts.iter().any(|host| !old.hosts.contains(host))
        || version(&new.version)? <= version(&old.version)?
    {
        return None;
    }
    Some(Script {
        manifest: new,
        main,
        digest: digest.to_owned(),
    })
}

/// Read the original manifest as well as the script so imports retain their exact bytes.
pub(super) fn script_files(id: &str, bytes: &[u8]) -> Option<(String, String)> {
    if bytes.len() as u64 > MAX_ZIP {
        return None;
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    if !(2..=3).contains(&zip.len()) {
        return None;
    }
    let prefix = format!("{id}/");
    let mut manifest = None;
    let mut main = None;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).ok()?;
        if entry.is_symlink() || entry.encrypted() {
            return None;
        }
        let name = std::str::from_utf8(entry.name_raw()).ok()?;
        if entry.is_dir() && name == prefix && entry.size() == 0 {
            continue;
        }
        let (slot, limit) = match name.strip_prefix(&prefix)? {
            "plugin.json" => (&mut manifest, MANIFEST),
            "main.js" => (&mut main, SCRIPT),
            _ => return None,
        };
        let size = entry.size();
        let file_type = entry.unix_mode().unwrap_or_default() & 0o170000;
        if !entry.is_file() || !matches!(file_type, 0 | 0o100000) || slot.is_some() || !(1..=limit).contains(&size) {
            return None;
        }
        let mut text = String::new();
        entry.take(limit + 1).read_to_string(&mut text).ok()?;
        if text.len() as u64 != size || text.trim().is_empty() {
            return None;
        }
        *slot = Some(text);
    }
    Some((manifest?, main?))
}
