//! Shared lobbies. A review owns its bytes. Only confirmation may unpack them, install packages and switch presets.

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::engine::{FileInput, NoticeLevel};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{HomeDoc, PackReview, Skin};
use au_contracts::ids::PresetId;
use au_contracts::widget::{Permission, WidgetOrigin, WidgetSource};
use au_home::pack::{self, Folder, ImportedPack, Local, PackError};
use au_store::settings::SettingsRepo;
use au_widgets::install::{Installer, sha256_hex};
use serde_json::Value;

use super::Change;
use super::packages::{Packages, chosen, installer, register};
use crate::spine::{EngineCx, notice, unfilled};

/// Beside `widgets`, `skins` and `plugins` in the data folder.
const FOLDER: &str = "lobbies";

fn invalid() -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, "this lobby cannot be read")
}

fn failure(error: PackError) -> CoreError {
    match error {
        PackError::Storage(error) => error,
        _ => invalid(),
    }
}

/// What the user hears about a file that is not taken.
fn refusal(error: &PackError) -> &'static str {
    match error {
        PackError::NotLocked => "widgets.lobby-not-ours",
        PackError::Damaged => "widgets.lobby-damaged",
        PackError::Newer => "widgets.lobby-newer",
        PackError::TooLarge | PackError::TooManyFiles => "widgets.lobby-too-large",
        _ => "widgets.lobby-refused",
    }
}

impl EngineCx {
    /// Nothing when the file is refused. The user has heard why by then.
    pub(crate) async fn review_pack(&self, file: FileInput) -> Result<Option<(PackReview, Vec<u8>)>, CoreError> {
        let bytes = match file {
            FileInput::Bytes(bytes) => bytes,
            // The lock and the names of the files need a little room as well.
            FileInput::Path(path) => chosen(self, &path, pack::MAX_BYTES as u32 + (1 << 20)).await?,
            _ => return unfilled(),
        };
        match pack::inspect(&bytes) {
            Ok(review) => Ok(Some((review, bytes))),
            Err(error) => {
                tracing::warn!("a shared lobby was refused: {error}");
                self.notice(notice(NoticeLevel::Error, refusal(&error)));
                Ok(None)
            }
        }
    }

    /// Removes the files that came with a lobby, unless another lobby still shows them.
    pub(crate) async fn forget_lobby_files(&self, doc: &HomeDoc) -> Result<(), CoreError> {
        let parent = format!("{}/{FOLDER}", self.platform.dirs().data);
        let paths = pack::local_files(doc).unwrap_or_default();
        let folders: BTreeSet<_> = paths
            .iter()
            .filter_map(|path| path.strip_prefix(&parent)?.strip_prefix('/')?.split('/').next())
            .collect();
        for folder in folders {
            let used = SettingsRepo::new(self.db()?.clone())
                .presets_mention(format!("/{FOLDER}/{folder}/"))
                .await?;
            if !used {
                self.files.remove(&format!("{parent}/{folder}")).await?;
            }
        }
        Ok(())
    }

    pub(crate) async fn confirm_pack(
        &self,
        snapshot: &(PackReview, Vec<u8>),
        grants: &[Permission],
        hosts: &[String],
    ) -> Result<(PresetId, HomeDoc, Option<Skin>), CoreError> {
        let packages = self.state::<Packages>();
        let _guard = packages.get(self).lock().await;
        let (review, bytes) = snapshot;
        let data = self.platform.dirs().data;
        let parent = format!("{data}/{FOLDER}");
        let mut serial = 0u64;
        let (root, mut pack) = loop {
            let root = format!("{parent}/{}-{serial}", review.id);
            match pack::unpack(bytes, self.files.as_ref(), &root, grants, hosts).await {
                Ok(pack) => break (root, pack),
                Err(PackError::Occupied) => serial += 1,
                Err(error) => return Err(failure(error)),
            }
        };
        let suffix = sha256_hex(root.as_bytes());
        let key = &suffix[..24];
        let mut installed = Vec::new();
        let mut skin_dir = None;
        let result = async {
            pack.doc.id = format!("user.pack-{key}");
            pack.doc.name.clone_from(&review.name);
            let staged = prepare(self, &root, key, &mut pack).await?;
            if let Some(skin) = &mut pack.skin {
                skin.id.clone_from(&pack.doc.id);
                pack.doc.skin.id.clone_from(&skin.id);
                let checked = au_theme::skin::open(serde_json::to_value(&*skin).map_err(|_| invalid())?)
                    .map_err(|_| invalid())?;
                *skin = checked.skin;
                let folder = format!("{data}/skins/{}", skin.id);
                if self.slices.home.get().skins.iter().any(|other| other.id == skin.id) {
                    return Err(CoreError::new(ErrorCode::Conflict, "skin already exists"));
                }
                let source = format!("{root}/skin");
                let json = serde_json::to_vec(&*skin).map_err(|_| invalid())?;
                self.files.write(&format!("{source}/skin.json"), json).await?;
                self.files.rename(&source, &folder).await?;
                skin_dir = Some(folder);
            }
            for mut widget in staged {
                let info = widget.source.install(&widget.review, &widget.grants).await?;
                installed.push(info.id.0.clone());
                register(self, &widget.source, info).await?;
            }
            SettingsRepo::new(self.db()?.clone())
                .create_active_preset(pack.doc.clone(), self.rt.unix_ms())
                .await
        }
        .await;
        match result {
            Ok(id) => Ok((id, pack.doc, pack.skin)),
            Err(error) => {
                // Only newly created ids enter this list. Never roll back over a local package.
                for id in installed {
                    let _ = installer(self).remove(&id).await;
                    let _ = self.change_widgets(Change::Remove(id)).await;
                }
                if let Some(folder) = skin_dir {
                    let _ = self.files.remove(&folder).await;
                }
                let _ = self.files.remove(&root).await;
                Err(error)
            }
        }
    }

    pub(crate) async fn export_pack(&self, preset: PresetId) -> Result<Vec<u8>, CoreError> {
        let home = self.slices.home.get();
        let row = home
            .presets
            .iter()
            .find(|row| row.id == preset)
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "unknown preset"))?;
        let doc = if row.active {
            // Includes unsaved edits and the first copy, which still has a temporary id.
            (*home.doc).clone()
        } else {
            let mut saved = SettingsRepo::new(self.db()?.clone()).preset(preset).await?;
            saved.name.clone_from(&row.name);
            saved
        };
        let packages = self.state::<Packages>();
        let source = packages.get(self).lock().await;
        let data = self.platform.dirs().data;
        let skin = if doc.skin.id.starts_with("user.") && home.skins.iter().any(|s| s.id == doc.skin.id) {
            let root = format!("{data}/skins/{}", doc.skin.id);
            Some(folder(self, &root, None).await?)
        } else {
            None
        };
        let mut widgets = BTreeMap::new();
        let catalog = self.slices.widgets.get();
        for tile in doc.layouts.landscape.tiles.iter().chain(&doc.layouts.portrait.tiles) {
            if widgets.contains_key(&tile.widget) {
                continue;
            }
            if let Some(widget) = catalog.installed.iter().find(|w| w.id.0 == tile.widget)
                && widget.origin != WidgetOrigin::Builtin
            {
                let manifest = source.manifest(&tile.widget).await?;
                let root = format!("{data}/widgets/{}/{}", tile.widget, manifest.version);
                let files = folder(self, &root, Some((&source, &tile.widget))).await?;
                widgets.insert(tile.widget.clone(), files);
            }
        }
        // Pictures behind a link stay links. Only files of this computer have to travel along.
        let mut local = BTreeMap::new();
        for path in pack::local_files(&doc).map_err(failure)? {
            match local_file(self, &path).await {
                Ok(file) => {
                    local.insert(path, file);
                }
                // The lobby shows its fallback for a file that is gone, here and there.
                Err(error) if error.code == ErrorCode::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        pack::export_with_files(&doc, skin.as_ref(), &widgets, &local)
    }
}

/// The most one picture, video or sound may have. The screens refuse larger ones.
const LARGEST: u32 = 64 * 1024 * 1024;

async fn local_file(cx: &EngineCx, path: &str) -> Result<Local, CoreError> {
    let mut file = Local {
        bytes: chosen(cx, path, LARGEST).await?,
        beside: Folder::new(),
    };
    if !pack::is_skeleton(path) {
        return Ok(file);
    }
    let split = path.rfind(['/', '\\']).map_or(0, |at| at + 1);
    let (folder, own) = path.split_at(split);
    let atlas_of = |skeleton: &str| skeleton.rsplit_once('.').map(|(stem, _)| format!("{stem}.atlas"));
    let mut names: Vec<String> = atlas_of(own).into_iter().collect();
    // The description of a whole model lies under a fixed name beside its skeleton.
    if let Ok(model) = chosen(cx, &format!("{folder}model.json"), LARGEST).await
        && serde_json::from_slice::<Value>(&model).is_ok_and(|model| model["skeleton"]["file"] == own)
    {
        names.extend(["model.json", "layers.json", "layerParticles.json"].map(str::to_owned));
    }
    let mut seen = BTreeSet::from([own.to_owned()]);
    while let Some(name) = names.pop() {
        if seen.len() > 400 || !seen.insert(name.clone()) {
            continue;
        }
        let Ok(bytes) = chosen(cx, &format!("{folder}{name}"), LARGEST).await else {
            continue;
        };
        if name.ends_with(".atlas") {
            names.extend(pack::atlas_pages(&String::from_utf8_lossy(&bytes)));
        } else if matches!(name.as_str(), "model.json" | "layers.json" | "layerParticles.json") {
            let described = serde_json::from_slice(&bytes).unwrap_or_default();
            names.extend(pack::named_files(&described));
        } else if pack::is_skeleton(&name) {
            names.extend(atlas_of(&name));
        }
        file.beside.insert(name, bytes);
    }
    if !file.beside.keys().any(|name| name.ends_with(".atlas")) {
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            format!("the atlas of {own} is missing, it must have the same name"),
        ));
    }
    Ok(file)
}

struct Staged {
    source: Installer,
    review: String,
    grants: Vec<Permission>,
}

async fn prepare(cx: &EngineCx, root: &str, key: &str, pack: &mut ImportedPack) -> Result<Vec<Staged>, CoreError> {
    let catalog = cx.slices.widgets.get();
    let mut occupied: BTreeSet<_> = catalog.installed.iter().map(|w| w.id.0.clone()).collect();
    // A damaged or unreadable local package may have no catalog entry. Reserve its folder too.
    match cx.files.list(&format!("{}/widgets", cx.platform.dirs().data)).await {
        Ok(entries) => occupied.extend(entries.into_iter().map(|entry| entry.name.to_ascii_lowercase())),
        Err(error) if error.code == ErrorCode::NotFound => {}
        Err(error) => return Err(error),
    }
    if let Some(review) = &catalog.review {
        occupied.insert(review.info.id.0.clone());
    }
    let mut staged = Vec::new();
    let mut renamed = BTreeMap::new();
    for (index, info) in pack.widgets.iter().enumerate() {
        let id = &info.id.0;
        let folder = format!("{root}/widgets/{id}");
        // A sender's own widget must never acquire the trusted origin of a local user.* widget.
        let target = if id.starts_with("user.") || occupied.contains(id) {
            let target = format!("pack.{key}.{index}");
            let path = format!("{folder}/widget.json");
            let mut raw: Value = serde_json::from_slice(&cx.files.read(&path).await?).map_err(|_| invalid())?;
            raw["id"] = Value::String(target.clone());
            cx.files
                .write(&path, serde_json::to_vec(&raw).map_err(|_| invalid())?)
                .await?;
            renamed.insert(id.clone(), target.clone());
            target
        } else {
            id.clone()
        };
        if !occupied.insert(target.clone()) {
            return Err(CoreError::new(ErrorCode::Conflict, "widget already exists"));
        }
        // Separate staging preserves the standalone review open in another window.
        let mut source = installer(cx);
        let review = source.review(WidgetSource::Folder(folder)).await?;
        if review.info.id.0 != target || !review.info.grants.is_empty() {
            return Err(invalid());
        }
        staged.push(Staged {
            source,
            review: review.id,
            grants: info.grants.clone(),
        });
    }
    for tile in pack
        .doc
        .layouts
        .landscape
        .tiles
        .iter_mut()
        .chain(&mut pack.doc.layouts.portrait.tiles)
    {
        if let Some(target) = renamed.get(&tile.widget) {
            tile.widget.clone_from(target);
        }
    }
    if let Some(skin) = &mut pack.skin {
        for (old, new) in renamed {
            if let Some(emblem) = skin.emblems.remove(&old) {
                skin.emblems.insert(new, emblem);
            }
        }
    }
    Ok(staged)
}

impl EngineCx {
    /// Gives the screens the fonts and textures of a skin from the data folder.
    pub(crate) async fn show_skin(&self, id: &str) {
        if !id.starts_with("user.") || au_theme::skin::skin_files(id).is_some() {
            return;
        }
        match folder(self, &format!("{}/skins/{id}", self.platform.dirs().data), None).await {
            Ok(files) => au_theme::skin::show_skin(id, files.into_iter().collect()),
            Err(error) => tracing::warn!(code = ?error.code, "cannot read the files of a skin"),
        }
    }
}

// Enumerate the active version only. Storage, previous versions and permission metadata never travel.
async fn folder(cx: &EngineCx, root: &str, widget: Option<(&Installer, &str)>) -> Result<Folder, CoreError> {
    let mut stack = vec![String::new()];
    let mut files = Folder::new();
    let mut remaining = 64 * 1024 * 1024u64;
    while let Some(prefix) = stack.pop() {
        for entry in cx.files.list(&format!("{root}/{prefix}")).await? {
            if entry.name.contains(['/', '\\', ':']) || matches!(entry.name.as_str(), "" | "." | "..") {
                return Err(invalid());
            }
            let path = format!("{prefix}{}", entry.name);
            if path.len() > 200 || files.len() + stack.len() >= 500 {
                return Err(invalid());
            }
            if entry.folder {
                stack.push(format!("{path}/"));
                continue;
            }
            remaining = remaining.checked_sub(entry.bytes).ok_or_else(invalid)?;
            let bytes = match widget {
                Some((source, id)) => source.read_file(id, &path).await?,
                None => cx.files.read(&format!("{root}/{path}")).await?,
            };
            files.insert(path, bytes);
        }
    }
    Ok(files)
}
