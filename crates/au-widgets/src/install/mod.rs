//! Installing, updating, removing and saving widgets.

mod archive;
mod sha256;
mod source;
mod store;

use std::sync::Arc;

use au_contracts::engine::FileInput;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Size;
use au_contracts::ids::WidgetId;
use au_contracts::json::Problem;
use au_contracts::platform::{Dirs, Files, Service};
use au_contracts::widget::{Permission, WidgetInfo, WidgetKind, WidgetOrigin, WidgetReview, WidgetSource, WidgetState};
use au_net::http::{Net, Request};
use serde_json::{Map, Value};
use url::Url;

use crate::builtin;
use crate::manifest::{self, Manifest};

pub use self::sha256::sha256_hex;
pub use self::store::storage_dir;

/// At most this many files make up one widget.
const MAX_FILES: usize = 64;
/// At most this much text and picture data, measured while unpacking, not from zip headers.
const MAX_UNPACKED_BYTES: u64 = 2 * 1024 * 1024;
/// Archive entries include folders; files have their own smaller limit.
const MAX_ENTRIES: usize = 128;
/// An archive larger than this is refused before it is opened.
const MAX_ARCHIVE_BYTES: usize = 16 * 1024 * 1024;

/// Reviewing, installing and keeping widgets through the app's file port and HTTP port.
pub struct Installer {
    files: Arc<dyn Files>,
    data: String,
    net: Option<Arc<Net>>,
    pending: Option<Pending>,
}

struct Pending {
    staged: Staged,
}

struct Staged {
    /// SHA-256 of the archive bytes, or of the folder's files for an unpacked folder.
    id: String,
    manifest: Manifest,
    raw: Value,
    files: Vec<StagedFile>,
}

struct StagedFile {
    path: String,
    bytes: Vec<u8>,
}

impl Installer {
    /// `net` is only needed to review a widget from an address.
    pub fn new(files: Arc<dyn Files>, dirs: &Dirs, net: Option<Arc<Net>>) -> Self {
        Self {
            files,
            data: dirs.data.trim_end_matches('/').to_string(),
            net,
            pending: None,
        }
    }

    /// Reads a widget without running anything, keeping the exact bytes for the install that follows.
    pub async fn review(&mut self, source: WidgetSource) -> Result<WidgetReview, CoreError> {
        self.pending = None;
        let staged = self.stage(source).await?;
        let id = staged.manifest.id.clone();
        if !manifest::id_fits(WidgetOrigin::Installed, &id) {
            return Err(invalid(
                "an installed widget needs a reverse domain id, like dev.example.name",
            ));
        }
        let wants = wants(&staged.manifest.uses);
        let existing = store::read(self.files.as_ref(), &self.data, &id).await?;
        let mut current_grants = Vec::new();
        let mut added = Vec::new();
        if let Some(existing) = &existing {
            if existing.meta.author != staged.manifest.author {
                return Err(CoreError::new(
                    ErrorCode::Conflict,
                    "this widget id belongs to another author",
                ));
            }
            current_grants = existing.meta.grants.clone();
            added = wants
                .iter()
                .filter(|permission| !current_grants.contains(permission))
                .cloned()
                .collect();
        }
        let info = staged.manifest.info(WidgetOrigin::Installed, current_grants);
        let problems: Vec<Problem> = crate::blocks::check(&staged.raw);
        let art_hosts = source::art_hosts(&staged.raw);
        let review = WidgetReview {
            id: staged.id.clone(),
            info,
            wants,
            added_since_last: added,
            art_hosts,
            problems,
        };
        self.pending = Some(Pending { staged });
        Ok(review)
    }

    /// Installs what the last review showed, with the permissions the user confirmed.
    pub async fn install(&mut self, review_id: &str, grants: &[Permission]) -> Result<WidgetInfo, CoreError> {
        self.put_version(review_id, grants, false).await
    }

    /// Installs a reviewed update. One that asks for more stays on the old version until those permissions are granted.
    pub async fn update(&mut self, review_id: &str, grants: &[Permission]) -> Result<WidgetInfo, CoreError> {
        self.put_version(review_id, grants, true).await
    }

    async fn put_version(
        &mut self,
        review_id: &str,
        grants: &[Permission],
        must_exist: bool,
    ) -> Result<WidgetInfo, CoreError> {
        let Some(pending) = self.pending.as_ref() else {
            return Err(invalid("there is no widget review to install"));
        };
        if pending.staged.id != review_id {
            return Err(invalid("this review is not the one that was last shown"));
        }
        let staged = &pending.staged;
        let id = staged.manifest.id.clone();
        if !manifest::id_fits(WidgetOrigin::Installed, &id) {
            return Err(invalid("an installed widget needs a reverse domain id"));
        }
        let existing = store::read(self.files.as_ref(), &self.data, &id).await?;
        if existing.is_none() && must_exist {
            return Err(CoreError::new(
                ErrorCode::NotFound,
                "there is no installed widget with this id",
            ));
        }
        let wants = wants(&staged.manifest.uses);
        if let Some(old) = &existing {
            if old.meta.author != staged.manifest.author {
                return Err(CoreError::new(
                    ErrorCode::Conflict,
                    "this widget id belongs to another author",
                ));
            }
            let added: Vec<Permission> = wants
                .iter()
                .filter(|permission| !old.meta.grants.contains(permission))
                .cloned()
                .collect();
            if added.iter().any(|permission| !grants.contains(permission)) {
                return Ok(old.info());
            }
        }
        let confirmed = filtered(&wants, grants);
        let meta = store::Meta::new(
            WidgetOrigin::Installed,
            staged.manifest.author.clone(),
            staged.manifest.version.clone(),
            confirmed.clone(),
        );
        let old_version = existing.as_ref().map(|old| old.meta.active.clone());
        store::write_package(
            self.files.as_ref(),
            &self.data,
            &id,
            &staged.manifest.version,
            &staged.files,
            &meta,
            old_version.as_deref(),
        )
        .await?;
        let info = staged.manifest.info(WidgetOrigin::Installed, confirmed);
        self.pending = None;
        Ok(info)
    }

    /// Removes an installed or own widget and everything it kept. Built-in widgets cannot be removed.
    pub async fn remove(&mut self, id: &str) -> Result<(), CoreError> {
        if !manifest::valid_id(id) {
            return Err(invalid("this is not a widget id"));
        }
        if builtin::find(id).is_some() {
            return Err(invalid("a built-in widget cannot be removed"));
        }
        let dir = store::widget_dir(&self.data, id);
        self.files.remove(&dir).await?;
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.staged.manifest.id == id)
        {
            self.pending = None;
        }
        Ok(())
    }

    /// Built-in, installed and own widgets.
    pub async fn list(&self) -> Result<Vec<WidgetInfo>, CoreError> {
        let mut out = Vec::new();
        for item in builtin::builtin() {
            out.push(builtin_info(item));
        }
        let root = store::widgets_root(&self.data);
        let entries = match self.files.list(&root).await {
            Ok(entries) => entries,
            Err(error) if error.code == ErrorCode::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        for entry in entries {
            if !entry.folder || !manifest::valid_id(&entry.name) {
                continue;
            }
            if let Some(stored) = store::read(self.files.as_ref(), &self.data, &entry.name).await? {
                out.push(stored.info());
            }
        }
        Ok(out)
    }

    /// Saves a widget made in the app. An own id starts with `user.`; a built-in id becomes `user.<id>`.
    pub async fn save_own(&mut self, id: Option<&str>, manifest: Value) -> Result<WidgetInfo, CoreError> {
        let Value::Object(mut fields) = manifest else {
            return Err(invalid("a widget manifest must be a JSON object"));
        };
        let chosen = own_id(id, &fields)?;
        fields.insert("id".into(), Value::String(chosen.clone()));
        let raw = Value::Object(fields);
        let parsed = Manifest::parse_value(&raw).map_err(problems_error)?;
        if matches!(parsed.kind, WidgetKind::Script) {
            return Err(invalid("a widget saved in the app cannot run a script file"));
        }
        let text = serde_json::to_vec_pretty(&raw)
            .map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))?;
        let staged = vec![StagedFile {
            path: "widget.json".into(),
            bytes: text,
        }];
        let grants = wants(&parsed.uses);
        let meta = store::Meta::new(
            WidgetOrigin::Own,
            parsed.author.clone(),
            parsed.version.clone(),
            grants.clone(),
        );
        let existing = store::read(self.files.as_ref(), &self.data, &chosen).await?;
        let old_version = existing.as_ref().map(|old| old.meta.active.clone());
        store::write_package(
            self.files.as_ref(),
            &self.data,
            &chosen,
            &parsed.version,
            &staged,
            &meta,
            old_version.as_deref(),
        )
        .await?;
        Ok(parsed.info(WidgetOrigin::Own, grants))
    }

    /// Changes what an installed widget is allowed to do.
    pub async fn set_grants(&mut self, id: &str, grants: &[Permission]) -> Result<WidgetInfo, CoreError> {
        if !manifest::valid_id(id) {
            return Err(invalid("this is not a widget id"));
        }
        if builtin::find(id).is_some() {
            return Err(invalid("a built-in widget needs no grants"));
        }
        let Some(mut stored) = store::read(self.files.as_ref(), &self.data, id).await? else {
            return Err(CoreError::new(ErrorCode::NotFound, "there is no such widget"));
        };
        let wanted = stored
            .manifest
            .as_ref()
            .map(|manifest| wants(&manifest.uses))
            .unwrap_or_default();
        stored.meta.grants = filtered(&wanted, grants);
        store::write_meta(self.files.as_ref(), &self.data, id, &stored.meta).await?;
        Ok(stored.info())
    }

    /// Reads the manifest of any widget by id.
    pub async fn manifest(&self, id: &str) -> Result<Manifest, CoreError> {
        if !manifest::valid_id(id) {
            return Err(CoreError::new(ErrorCode::NotFound, "there is no such widget"));
        }
        if let Some(item) = builtin::find(id) {
            return item.manifest().map_err(problems_error);
        }
        let stored = store::read(self.files.as_ref(), &self.data, id)
            .await?
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "there is no such widget"))?;
        let reason = stored.reason;
        let manifest = stored.manifest;
        let Some(manifest) = manifest else {
            let reason = reason.unwrap_or_else(|| "the widget cannot be read".to_string());
            return Err(CoreError::new(ErrorCode::Corrupt, reason));
        };
        Ok(manifest)
    }

    /// One file of a widget: its manifest, its script or one of its pictures.
    pub async fn read_file(&self, id: &str, relative: &str) -> Result<Vec<u8>, CoreError> {
        if !manifest::valid_id(id) {
            return Err(CoreError::new(ErrorCode::NotFound, "there is no such widget"));
        }
        let path = archive::safe_path(relative)?;
        if let Some(item) = builtin::find(id) {
            return item
                .file(&path)
                .map(|bytes| bytes.to_vec())
                .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "the widget has no such file"));
        }
        let stored = store::read(self.files.as_ref(), &self.data, id)
            .await?
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "there is no such widget"))?;
        let full = format!(
            "{}/{}/{}",
            store::widget_dir(&self.data, id),
            stored.meta.active,
            path
        );
        self.files.read(&full).await
    }

    async fn stage(&self, source: WidgetSource) -> Result<Staged, CoreError> {
        match source {
            WidgetSource::Folder(path) => {
                let files = source::read_folder(self.files.as_ref(), &path).await?;
                let (manifest, raw, files) = source::validate(files)?;
                let id = sha256::folder_hash(&files);
                Ok(Staged {
                    id,
                    manifest,
                    raw,
                    files,
                })
            }
            WidgetSource::Zip(input) => {
                let bytes = match input {
                    FileInput::Path(path) => self.files.read(&path).await?,
                    FileInput::Bytes(bytes) => bytes,
                    _ => return Err(unsupported("this kind of file cannot be installed")),
                };
                source::from_archive(&bytes)
            }
            WidgetSource::Url(address) => {
                let bytes = self.fetch_archive(&address).await?;
                source::from_archive(&bytes)
            }
            _ => Err(unsupported("this kind of widget source is not supported")),
        }
    }

    async fn fetch_archive(&self, address: &str) -> Result<Vec<u8>, CoreError> {
        let Some(net) = &self.net else {
            return Err(unsupported("there is no network to fetch a widget from"));
        };
        let url = Url::parse(address).map_err(|_| invalid("the widget address is not a valid URL"))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(invalid("a widget address must use http or https"));
        }
        if url.host().is_none() {
            return Err(invalid("the widget address has no host"));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(invalid("a widget address cannot contain a user name or password"));
        }
        let mut request = Request::get(url, Service::Assets);
        request.max_bytes = Some(MAX_ARCHIVE_BYTES as u64);
        request.timeout_ms = 15_000;
        let response = net.send(request).await?;
        if !(200..=299).contains(&response.status) {
            return Err(invalid(format!(
                "the widget address answered with HTTP {}",
                response.status
            )));
        }
        if response.body.len() > MAX_ARCHIVE_BYTES {
            return Err(invalid("the archive is too large"));
        }
        Ok(response.body)
    }
}

fn own_id(explicit: Option<&str>, fields: &Map<String, Value>) -> Result<String, CoreError> {
    if let Some(id) = explicit {
        if !manifest::id_fits(WidgetOrigin::Own, id) {
            return Err(invalid("an own widget id starts with `user.`"));
        }
        return Ok(id.to_string());
    }
    if let Some(id) = fields.get("id").and_then(Value::as_str) {
        if manifest::id_fits(WidgetOrigin::Own, id) {
            return Ok(id.to_string());
        }
        if manifest::id_fits(WidgetOrigin::Builtin, id) {
            return Ok(format!("user.{id}"));
        }
        return Err(invalid("an own widget id starts with `user.`"));
    }
    let name = fields.get("name").and_then(Value::as_str).unwrap_or("widget");
    let slug = own_slug(name);
    if slug.is_empty() {
        return Err(invalid("the widget needs a name for its id"));
    }
    Ok(format!("user.{slug}"))
}

fn own_slug(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(ch.to_ascii_lowercase());
        } else {
            dash = true;
        }
    }
    if out.len() > 48 {
        out.truncate(48);
        while out.ends_with('-') {
            out.pop();
        }
    }
    out
}

fn wants(uses: &[Permission]) -> Vec<Permission> {
    let mut out = Vec::new();
    for permission in uses {
        if !out.contains(permission) {
            out.push(permission.clone());
        }
    }
    out
}

fn filtered(wants: &[Permission], grants: &[Permission]) -> Vec<Permission> {
    wants
        .iter()
        .filter(|permission| grants.contains(permission))
        .cloned()
        .collect()
}

fn builtin_info(item: &builtin::Builtin) -> WidgetInfo {
    match item.manifest() {
        Ok(manifest) => {
            let grants = wants(&manifest.uses);
            manifest.info(WidgetOrigin::Builtin, grants)
        }
        Err(problems) => broken_info(
            item.id,
            WidgetOrigin::Builtin,
            String::new(),
            Vec::new(),
            join_problems(&problems),
        ),
    }
}

fn broken_info(id: &str, origin: WidgetOrigin, author: String, grants: Vec<Permission>, reason: String) -> WidgetInfo {
    WidgetInfo {
        id: WidgetId(id.to_string()),
        name: String::new(),
        version: String::new(),
        author,
        kind: WidgetKind::Blocks,
        origin,
        grants,
        min: Size::default(),
        default: Size::default(),
        max: Size::default(),
        settings: Vec::new(),
        emblem: None,
        state: WidgetState::Broken { reason },
    }
}

fn join_problems(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(|problem| {
            if problem.path.is_empty() {
                problem.message.clone()
            } else {
                format!("{}: {}", problem.path, problem.message)
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn problems_error(problems: Vec<Problem>) -> CoreError {
    invalid(format!("the widget manifest has problems: {}", join_problems(&problems)))
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}

fn unsupported(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorCode::Unsupported, message)
}
