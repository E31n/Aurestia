//! What may be inside a shared lobby. A file is taken for what its first bytes say, never for its name alone, and
//! everything the app has no use for is refused.

use std::cell::RefCell;
use std::collections::BTreeSet;

use au_contracts::home::HomeDoc;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{Folder, PackError, Policy, Stage, archive, hex};

/// A file of the user that a lobby uses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub bytes: Vec<u8>,
    /// The atlas, the pages and the layers of a skeleton, by the names it knows them under.
    pub beside: Folder,
}

/// Paths of the files on this computer that the lobby shows or plays.
pub fn local_files(doc: &HomeDoc) -> Result<BTreeSet<String>, PackError> {
    let found = RefCell::new(BTreeSet::new());
    Stage::new(Folder::new(), doc.clone(), String::new()).document(Policy::List { found: &found })?;
    Ok(found.into_inner())
}

/// Whether this is a skeleton, which needs the files beside it.
pub fn is_skeleton(path: &str) -> bool {
    matches!(extension(path).as_deref(), Some("skel" | "json"))
}

/// The pages that an atlas names: the first line, and the first one after each empty line.
pub fn atlas_pages(atlas: &str) -> Vec<String> {
    let mut pages = Vec::new();
    let mut start = true;
    for line in atlas.lines().map(str::trim) {
        if line.is_empty() {
            start = true;
        } else if start {
            pages.push(line.to_owned());
            start = false;
        }
    }
    pages
}

/// Every text in the description of a model that could be the name of a file beside it.
pub fn named_files(model: &Value) -> BTreeSet<String> {
    fn walk(value: &Value, names: &mut BTreeSet<String>) {
        match value {
            Value::String(name) if kind_of(name).is_some() && archive::path(name).is_ok() => {
                names.insert(name.clone());
            }
            Value::Array(items) => items.iter().for_each(|item| walk(item, names)),
            Value::Object(fields) => fields.values().for_each(|item| walk(item, names)),
            _ => {}
        }
    }
    let mut names = BTreeSet::new();
    walk(model, &mut names);
    names
}

fn extension(path: &str) -> Option<String> {
    let name = path.rsplit(['/', '\\']).next()?;
    Some(name.rsplit_once('.')?.1.to_ascii_lowercase())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Picture,
    Sound,
    Font,
    Json,
    Skeleton,
    Atlas,
    Script,
    Text,
}

fn kind_of(name: &str) -> Option<Kind> {
    Some(match extension(name)?.as_str() {
        "png" | "apng" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "avif" => Kind::Picture,
        "wav" | "ogg" | "opus" | "mp3" | "flac" | "m4a" => Kind::Sound,
        "ttf" | "otf" | "ttc" | "woff" | "woff2" => Kind::Font,
        "json" => Kind::Json,
        "skel" => Kind::Skeleton,
        "atlas" => Kind::Atlas,
        "js" => Kind::Script,
        "txt" | "md" => Kind::Text,
        _ => return None,
    })
}

/// What the first bytes say, and how such a file is called in the archive.
fn sniff(data: &[u8]) -> Option<(Kind, &'static str)> {
    let at = |from: usize, mark: &[u8]| data.get(from..from + mark.len()) == Some(mark);
    Some(if at(0, b"\x89PNG\r\n\x1a\n") {
        (Kind::Picture, "png")
    } else if at(0, b"\xff\xd8\xff") {
        (Kind::Picture, "jpg")
    } else if at(0, b"GIF8") {
        (Kind::Picture, "gif")
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        (Kind::Picture, "webp")
    } else if at(0, b"RIFF") && at(8, b"WAVE") {
        (Kind::Sound, "wav")
    } else if at(4, b"ftypavif") || at(4, b"ftypavis") {
        (Kind::Picture, "avif")
    } else if at(4, b"ftyp") {
        (Kind::Sound, "m4a")
    } else if at(0, b"OggS") {
        (Kind::Sound, "ogg")
    } else if at(0, b"fLaC") {
        (Kind::Sound, "flac")
    } else if at(0, b"ID3") || matches!(data, [0xff, second, ..] if second & 0xe0 == 0xe0) {
        (Kind::Sound, "mp3")
    } else if at(0, b"BM") {
        (Kind::Picture, "bmp")
    } else if [b"\0\x01\0\0", b"OTTO", b"true", b"ttcf", b"wOFF", b"wOF2"]
        .iter()
        .any(|mark| at(0, *mark))
    {
        (Kind::Font, "ttf")
    } else {
        return None;
    })
}

fn allowed(kind: Kind, data: &[u8]) -> bool {
    match kind {
        Kind::Picture | Kind::Sound | Kind::Font => sniff(data).is_some_and(|(found, _)| found == kind),
        Kind::Json => serde_json::from_slice::<Value>(data).is_ok_and(|json| json.is_object()),
        // It has no mark of its own. Its reader checks every number, and nothing ever runs it.
        Kind::Skeleton => data.len() <= 12 << 20 && !data.starts_with(b"MZ") && !data.starts_with(b"\x7fELF"),
        Kind::Atlas | Kind::Script | Kind::Text => std::str::from_utf8(data).is_ok_and(|text| !text.contains('\0')),
    }
}

/// Refuses a folder with anything in it that a lobby cannot use.
pub(super) fn check(files: &Folder) -> Result<(), PackError> {
    for (name, data) in files {
        let place = name.split('/').next().unwrap_or_default();
        let fits = kind_of(name).is_some_and(|kind| {
            let at_home = match kind {
                // A script runs in the sandbox of its widget and has no business anywhere else.
                Kind::Script => place == "widgets",
                Kind::Skeleton | Kind::Atlas => place == "media",
                Kind::Text | Kind::Font => place != "media",
                Kind::Picture | Kind::Sound | Kind::Json => true,
            };
            at_home && allowed(kind, data)
        });
        if !fits {
            return Err(PackError::Forbidden(name.clone()));
        }
    }
    Ok(())
}

/// Puts a file of the user into the archive and says where.
pub(super) fn store(path: &str, local: &Local, files: &mut Folder) -> Result<String, PackError> {
    let hash = hex(Sha256::new().chain_update(&local.bytes));
    if !is_skeleton(path) {
        let (_, end) = sniff(&local.bytes).ok_or_else(|| PackError::Forbidden(path.to_owned()))?;
        let name = format!("media/{hash}.{end}");
        files.entry(name.clone()).or_insert_with(|| local.bytes.clone());
        return Ok(name);
    }
    // A skeleton finds its atlas and its pages by name, so they stay together in a folder.
    let folder = format!("media/{hash}");
    for (name, data) in &local.beside {
        files.entry(format!("{folder}/{name}")).or_insert_with(|| data.clone());
    }
    let own = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name = format!("{folder}/{own}");
    files.insert(name.clone(), local.bytes.clone());
    Ok(name)
}
