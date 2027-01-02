//! Skin documents use Files on every platform, including browser storage.

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{Skin, SkinRef};
use au_theme::skin;

use crate::spine::EngineCx;

fn folder(cx: &EngineCx) -> String {
    format!("{}/skins", cx.platform.dirs().data)
}

fn user_id(id: &str) -> bool {
    id.strip_prefix("user.").is_some_and(|name| {
        !name.is_empty()
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
            && !name.ends_with('.')
    })
}

fn invalid() -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, "invalid skin")
}

pub(super) async fn load(cx: &EngineCx) -> Result<Arc<Vec<Skin>>, CoreError> {
    let (mut skins, problems) = skin::readable_skins();
    if !problems.is_empty() {
        tracing::error!(?problems, "a built-in skin has a mistake");
    }
    let root = folder(cx);
    let entries = match cx.files.list(&root).await {
        Ok(entries) => entries,
        Err(error) if error.code == ErrorCode::NotFound => Vec::new(),
        Err(error) => {
            cx.report(&error);
            Vec::new()
        }
    };
    for entry in entries {
        if !entry.folder || !user_id(&entry.name) {
            continue;
        }
        let path = format!("{root}/{}/skin.json", entry.name);
        if let Ok(bytes) = cx.files.read(&path).await
            && let Ok(value) = serde_json::from_slice(&bytes)
            && let Ok(opened) = skin::open(value)
            && opened.skin.id == entry.name
        {
            skins.push(opened.skin);
        } else {
            cx.report(&invalid());
        }
    }
    Ok(Arc::new(skins))
}

pub(super) fn selected(skins: &[Skin], id: &str) -> Arc<Skin> {
    let signal = SkinRef::default().id;
    skins
        .iter()
        .find(|skin| skin.id == id)
        .or_else(|| skins.iter().find(|skin| skin.id == signal))
        .cloned()
        .unwrap_or_default()
        .into()
}

pub(super) async fn save(cx: &EngineCx, skins: &mut Arc<Vec<Skin>>, skin: Skin) -> Result<String, CoreError> {
    let value = serde_json::to_value(skin).map_err(|_| invalid())?;
    let opened = skin::open(value).map_err(|_| invalid())?;
    let mut skin = opened.skin;
    let source = skin.id.clone();
    if opened.copy_on_edit || !user_id(&skin.id) {
        let stem: String = skin.name.chars().filter(char::is_ascii_alphanumeric).take(64).collect();
        let stem = if stem.is_empty() {
            "skin".into()
        } else {
            stem.to_ascii_lowercase()
        };
        skin.id = format!("user.{stem}");
        let mut n = 1;
        while skins.iter().any(|other| other.id == skin.id) {
            n += 1;
            skin.id = format!("user.{stem}-{n}");
        }
    }
    let id = skin.id.clone();
    // A copy needs the fonts and textures of its original.
    if source != id
        && let Some(files) = skin::folder_of(&source).and_then(skin::skin_files)
    {
        for (name, data) in files.files().into_iter().filter(|(name, _)| *name != "skin.json") {
            cx.files
                .write(&format!("{}/{id}/{name}", folder(cx)), data.to_vec())
                .await?;
        }
    }
    let path = format!("{}/{id}/skin.json", folder(cx));
    cx.files
        .write(&path, serde_json::to_vec(&skin).map_err(|_| invalid())?)
        .await?;
    let list = Arc::make_mut(skins);
    if let Some(old) = list.iter_mut().find(|other| other.id == id) {
        *old = skin;
    } else {
        list.push(skin);
    }
    Ok(id)
}

pub(super) async fn delete(cx: &EngineCx, skins: &mut Arc<Vec<Skin>>, id: &str) -> Result<(), CoreError> {
    if !user_id(id) || !skins.iter().any(|skin| skin.id == id) {
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            "only a user skin can be deleted",
        ));
    }
    cx.files.remove(&format!("{}/{id}", folder(cx))).await?;
    Arc::make_mut(skins).retain(|skin| skin.id != id);
    Ok(())
}
