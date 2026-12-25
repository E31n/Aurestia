//! The installer owns the review snapshot. Serialize package mutations, including those of
//! confirmed packs, without holding up rendering, presses or frame subscriptions.

use std::sync::OnceLock;

use au_contracts::engine::{FileInput, WidgetIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::widget::{WidgetInfo, WidgetOrigin, WidgetSource};
use au_widgets::install::Installer;
use serde_json::Value;
use tokio::sync::Mutex;

use super::Change;
use crate::spine::{EngineCx, unfilled};

pub(super) fn installer(cx: &EngineCx) -> Installer {
    Installer::new(cx.files.clone(), &cx.platform.dirs(), cx.net().ok().cloned())
}

// Native pickers can hand over an external path. Bridges can also stage a file in app storage.
pub(super) async fn chosen(cx: &EngineCx, path: &str, limit: u32) -> Result<Vec<u8>, CoreError> {
    match cx.platform.read_chosen(path, u64::from(limit)).await {
        Err(error) if error.code == ErrorCode::NotFound => {
            let bytes = cx.files.read_at(path, 0, limit + 1).await?;
            if bytes.len() > limit as usize {
                return Err(CoreError::new(ErrorCode::InvalidInput, "archive too large"));
            }
            Ok(bytes)
        }
        other => other,
    }
}

/// A widget as it is registered.
pub(super) struct Package {
    pub raw: Value,
    /// The script, if it has one.
    pub main: Option<String>,
}

pub(super) async fn read(source: &Installer, id: &str) -> Result<Package, CoreError> {
    let raw = read_manifest(source, id).await?;
    let main = match raw["main"].as_str() {
        Some(name) => {
            let bytes = source.read_file(id, name).await?;
            Some(String::from_utf8(bytes).map_err(|_| CoreError::new(ErrorCode::Corrupt, "a script must be UTF-8"))?)
        }
        None => None,
    };
    Ok(Package { raw, main })
}

async fn read_manifest(source: &Installer, id: &str) -> Result<Value, CoreError> {
    let bytes = source.read_file(id, "widget.json").await?;
    let raw: Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if raw["id"].as_str() != Some(id) {
        return Err(invalid());
    }
    Ok(raw)
}

fn invalid() -> CoreError {
    CoreError::new(ErrorCode::Corrupt, "cannot read widget manifest")
}

pub(super) async fn manifest(cx: &EngineCx, id: &str) -> Result<Value, CoreError> {
    read_manifest(&installer(cx), id).await
}

#[derive(Default)]
pub(super) struct Packages(OnceLock<Mutex<Installer>>);

impl Packages {
    pub fn get(&self, cx: &EngineCx) -> &Mutex<Installer> {
        self.0.get_or_init(|| Mutex::new(installer(cx)))
    }
}

pub(super) async fn register(cx: &EngineCx, source: &Installer, info: WidgetInfo) -> Result<(), CoreError> {
    let package = read(source, &info.id.0).await?;
    cx.change_widgets(Change::Register(Box::new(info), package)).await
}

pub(super) async fn change(cx: &EngineCx, intent: WidgetIntent) -> Result<(), CoreError> {
    let packages = cx.state::<Packages>();
    let mut source = packages.get(cx).lock().await;
    let displayed = cx.slices.widgets.get();
    let review = displayed.review.as_ref();
    let info = match intent {
        WidgetIntent::Inspect { source: input } => {
            cx.change_widgets(Change::Review(None)).await?;
            let input = match input {
                WidgetSource::Url(_) if cx.slices.settings.get().privacy_offline_only() => {
                    return Err(CoreError::new(ErrorCode::Offline, "widget downloads are disabled"));
                }
                WidgetSource::Zip(FileInput::Path(path)) => {
                    let bytes = chosen(cx, &path, 16 * 1024 * 1024).await?;
                    WidgetSource::Zip(FileInput::Bytes(bytes))
                }
                other => other,
            };
            let next = source.review(input).await?;
            return cx.change_widgets(Change::Review(Some(Box::new(next)))).await;
        }
        WidgetIntent::Install { review: id, grants } => {
            let Some(review) = review.filter(|r| r.id == id) else {
                cx.review_replaced();
                return Ok(());
            };
            if review.added_since_last.iter().any(|p| !grants.contains(p)) {
                return Ok(());
            }
            let info = source.install(&id, &grants).await?;
            cx.change_widgets(Change::Review(None)).await?;
            info
        }
        WidgetIntent::SaveOwn { id, manifest } => {
            source.save_own(id.as_ref().map(|id| id.0.as_str()), manifest).await?
        }
        WidgetIntent::SetGrants { id, grants } => {
            if !displayed
                .installed
                .iter()
                .any(|w| w.id == id && w.origin == WidgetOrigin::Installed)
            {
                return Err(CoreError::new(
                    ErrorCode::InvalidInput,
                    "only installed widgets need grants",
                ));
            }
            source.set_grants(&id.0, &grants).await?
        }
        WidgetIntent::Remove { id } => {
            source.remove(&id.0).await?;
            if review.is_some_and(|r| r.info.id == id) {
                cx.change_widgets(Change::Review(None)).await?;
            }
            return cx.change_widgets(Change::Remove(id.0)).await;
        }
        _ => return unfilled(),
    };
    register(cx, &source, info).await
}
