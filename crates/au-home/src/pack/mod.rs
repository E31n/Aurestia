//! Keep the reviewed bytes until confirmation. Compare the confirmation id to the review
//! id before passing that same byte snapshot to [unpack].

mod archive;
mod consent;
mod contents;
mod media;
mod seal;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{HomeDoc, PackReview, Skin};
use au_contracts::platform::Files;
use au_contracts::rt::BoxFut;
use au_contracts::widget::{Permission, WidgetInfo};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub use self::archive::MAX_BYTES;
pub use self::media::{Local, atlas_pages, is_skeleton, local_files, named_files};
pub use self::seal::{EXTENSION, open, seal};

/// Relative file names and their contents, supplied by the caller on every platform.
pub type Folder = BTreeMap<String, Vec<u8>>;

#[derive(Debug, PartialEq)]
pub enum PackError {
    /// Not a file that Aurestia has made.
    NotLocked,
    /// Made by Aurestia, but changed or cut off since.
    Damaged,
    /// A later format.
    Newer,
    /// Something in it that a lobby cannot use.
    Forbidden(String),
    InvalidZip,
    UnsafePath,
    Symlink,
    Duplicate,
    TooLarge,
    TooManyFiles,
    InvalidManifest,
    InvalidSkin,
    InvalidWidget,
    Builtin,
    Occupied,
    Storage(CoreError),
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotLocked => "this is not a lobby that Aurestia has exported",
            Self::Damaged => "this file was changed or damaged after it was exported, ask for a new copy",
            Self::Newer => "this lobby needs a newer version of Aurestia",
            Self::Forbidden(name) => return write!(f, "a lobby cannot use this file: {name}"),
            Self::TooLarge | Self::TooManyFiles => {
                "the pictures, videos and sounds of this lobby are too large together"
            }
            Self::Storage(error) => &error.message,
            Self::Occupied => "this lobby is already there",
            _ => "this lobby cannot be read",
        })
    }
}

impl From<serde_json::Error> for PackError {
    fn from(_: serde_json::Error) -> Self {
        Self::InvalidManifest
    }
}

impl From<CoreError> for PackError {
    fn from(error: CoreError) -> Self {
        Self::Storage(error)
    }
}

/// All widget information here is for installed widgets, including copies from another
/// person's own collection. Use these grants when mounting them.
#[derive(Debug)]
pub struct ImportedPack {
    pub doc: HomeDoc,
    pub skin: Option<Skin>,
    pub widgets: Vec<WidgetInfo>,
    pub warnings: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct Manifest {
    schema: u32,
    name: String,
    author: String,
    license: String,
    home: Value,
}

struct Stage {
    files: Folder,
    doc: HomeDoc,
    skin: Option<Skin>,
    review: PackReview,
}

#[derive(Clone, Copy)]
enum Policy<'a> {
    Export {
        local: &'a BTreeMap<String, Local>,
    },
    /// Only says which files of the user the lobby needs.
    List {
        found: &'a RefCell<BTreeSet<String>>,
    },
    Inspect,
    Import {
        into: &'a str,
        grants: &'a [Permission],
        hosts: &'a [String],
    },
}

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Export a lobby and the supplied folders of the widgets it uses. By default no private
/// files follow a document. A linked picture always travels as a link.
pub fn export(
    doc: &HomeDoc,
    skin_dir: Option<&Folder>,
    widgets: &BTreeMap<String, Folder>,
) -> Result<Vec<u8>, CoreError> {
    export_with_files(doc, skin_dir, widgets, &BTreeMap::new())
}

/// `local` holds the files of [`local_files`], keyed by the path in the document. Never supply an art cache.
/// Unreferenced bytes are ignored. The result is locked.
pub fn export_with_files(
    doc: &HomeDoc,
    skin_dir: Option<&Folder>,
    widgets: &BTreeMap<String, Folder>,
    local: &BTreeMap<String, Local>,
) -> Result<Vec<u8>, CoreError> {
    let mut files = Folder::new();
    if let Some(skin) = skin_dir {
        for (name, data) in skin {
            files.insert(format!("skin/{name}"), data.clone());
        }
    }
    for (id, folder) in widgets {
        if !doc
            .layouts
            .landscape
            .tiles
            .iter()
            .chain(&doc.layouts.portrait.tiles)
            .any(|t| &t.widget == id)
        {
            continue;
        }
        for (name, data) in folder {
            files.insert(format!("widgets/{id}/{name}"), data.clone());
        }
    }
    let result = (|| {
        archive::check(&files)?;
        let mut stage = Stage::new(files, doc.clone(), String::new());
        stage.review.name.clone_from(&doc.name);
        stage.prepare(Policy::Export { local })?;
        seal::seal(archive::write(stage.files)?)
    })();
    result.map_err(|error| CoreError::new(ErrorCode::InvalidInput, error.to_string()))
}

/// No file port, network client or widget runtime participates in review.
pub fn inspect(bytes: &[u8]) -> Result<PackReview, PackError> {
    Ok(Stage::read(bytes, Policy::Inspect)?.review)
}

impl Stage {
    fn new(files: Folder, doc: HomeDoc, id: String) -> Self {
        Self {
            files,
            doc,
            skin: None,
            review: PackReview {
                id,
                name: String::new(),
                author: String::new(),
                license: String::new(),
                art_hosts: Vec::new(),
                widgets: Vec::new(),
                actions: Vec::new(),
                wants: Vec::new(),
                has_skin: false,
                warnings: Vec::new(),
            },
        }
    }

    fn read(bytes: &[u8], policy: Policy<'_>) -> Result<Self, PackError> {
        let files = archive::read(&seal::open(bytes)?)?;
        media::check(&files)?;
        let raw = files.get("pack.json").ok_or(PackError::InvalidManifest)?;
        let manifest: Manifest = serde_json::from_slice(raw)?;
        if manifest.schema != 1 || !manifest.home.is_object() {
            return Err(PackError::InvalidManifest);
        }
        let opened = crate::doc::open(manifest.home).map_err(|_| PackError::InvalidManifest)?;
        let mut stage = Self::new(files, opened.doc, hex(Sha256::new().chain_update(bytes)));
        stage.review.name = manifest.name;
        stage.review.author = manifest.author;
        stage.review.license = manifest.license;
        stage.review.warnings = opened
            .notes
            .into_iter()
            .map(|note| format!("{}: {}", note.path, note.message))
            .collect();
        stage.prepare(policy)?;
        Ok(stage)
    }

    fn prepare(&mut self, policy: Policy<'_>) -> Result<(), PackError> {
        if self.doc.layouts.landscape.tiles.len() > 60 || self.doc.layouts.portrait.tiles.len() > 60 {
            return Err(PackError::InvalidManifest);
        }
        self.contents(policy)?;
        self.document(policy)?;
        self.review.art_hosts.sort();
        self.review.art_hosts.dedup();
        if !matches!(policy, Policy::Inspect) {
            let manifest = Manifest {
                schema: 1,
                name: self.review.name.clone(),
                author: self.review.author.clone(),
                license: self.review.license.clone(),
                home: serde_json::to_value(&self.doc)?,
            };
            self.files.insert("pack.json".into(), serde_json::to_vec(&manifest)?);
            archive::check(&self.files)?;
            media::check(&self.files)?;
        }
        Ok(())
    }
}

/// The destination is a fresh folder under the app's pack directory. Only sanitized files
/// enter staging. A single directory rename makes them visible as an installed pack.
pub fn unpack<'a>(
    bytes: &'a [u8],
    files: &'a dyn Files,
    into: &'a str,
    grants: &'a [Permission],
    hosts: &'a [String],
) -> BoxFut<'a, Result<ImportedPack, PackError>> {
    Box::pin(async move {
        let into = into.trim_end_matches(['/', '\\']);
        let stage = Stage::read(bytes, Policy::Import { into, grants, hosts })?;
        let (parent, leaf) = into.rsplit_once(['/', '\\']).ok_or(PackError::UnsafePath)?;
        archive::path(leaf)?;
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(".import-{}-{}", stage.review.id, NEXT.fetch_add(1, Ordering::Relaxed));
        let temp = format!("{parent}/{name}");
        let existing = match files.list(parent).await {
            Ok(existing) => existing,
            Err(err) if err.code == ErrorCode::NotFound => Vec::new(),
            Err(err) => return Err(err.into()),
        };
        if existing
            .iter()
            .any(|item| item.name.eq_ignore_ascii_case(leaf) || item.name.eq_ignore_ascii_case(&name))
        {
            return Err(PackError::Occupied);
        }
        let saved = async {
            for (path, data) in stage.files {
                files.write(&format!("{temp}/{path}"), data).await?;
            }
            files.rename(&temp, into).await
        }
        .await;
        if let Err(err) = saved {
            let _ = files.remove(&temp).await;
            return Err(err.into());
        }
        Ok(ImportedPack {
            doc: stage.doc,
            skin: stage.skin,
            widgets: stage.review.widgets.into_iter().map(|widget| widget.info).collect(),
            warnings: stage.review.warnings,
        })
    })
}
