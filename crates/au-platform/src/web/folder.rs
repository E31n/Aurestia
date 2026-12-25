//! Pick on the page. Restore the same source by its opaque key in the engine worker.

use std::collections::HashSet;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::FileInfo;
use js_sys::{Array, Promise};
use wasm_bindgen::prelude::*;
use web_sys::{File, FileSystemDirectoryHandle, FileSystemFileHandle};

use super::files::{listing, music_list};
use super::{browser_error, indexed};

#[wasm_bindgen(inline_js = r#"
export async function choose() {
    if (!globalThis.document) throw new DOMException("", "NotSupportedError");
    if (typeof window.showDirectoryPicker === "function")
        return window.showDirectoryPicker({mode:"read"});
    return new Promise((resolve, reject) => {
        const input = document.createElement("input");
        input.type = "file";
        input.multiple = true;
        input.onchange = () => resolve(Array.from(input.files));
        input.oncancel = () => reject(new DOMException("", "AbortError"));
        if (input.showPicker) input.showPicker();
        else input.click();
    });
}
export async function permission(handle, ask) {
    const options = {mode:"read"};
    let state = await handle.queryPermission(options);
    if (state === "prompt" && ask) state = await handle.requestPermission(options);
    if (state !== "granted") throw new DOMException("", "NotAllowedError");
}
async function imports(create) {
    const root = await navigator.storage.getDirectory();
    return root.getDirectoryHandle("aurestia-imports", {create});
}
export async function open_copy(id) {
    return (await imports(false)).getDirectoryHandle(id);
}
export async function remove_copy(id) {
    await (await imports(false)).removeEntry(id, {recursive:true});
}
// Stage each selection in its own folder. Publish its id only after the last stream closes.
// Stream the blobs directly so a large recording never has to fit in the Wasm heap.
export async function copy_files(files) {
    const parent = await imports(true);
    const id = crypto.randomUUID();
    const folder = await parent.getDirectoryHandle(id, {create:true});
    try {
        for (const file of files) {
            const target = await folder.getFileHandle(file.name, {create:true});
            await file.stream().pipeTo(await target.createWritable());
        }
        return id;
    } catch (error) {
        try { await parent.removeEntry(id, {recursive:true}); } catch {}
        throw error;
    }
}
"#)]
extern "C" {
    fn choose() -> Promise;
    fn permission(handle: &FileSystemDirectoryHandle, ask: bool) -> Promise;
    fn open_copy(id: &str) -> Promise;
    fn remove_copy(id: &str) -> Promise;
    fn copy_files(files: &Array) -> Promise;
}

fn invalid() -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, "invalid music folder entry")
}

fn component(name: &str) -> Result<(), CoreError> {
    if matches!(name, "" | "." | "..") || name.contains(['/', '\\', '\0']) {
        return Err(invalid());
    }
    Ok(())
}

async fn discard_copy(old: JsValue) {
    // A native directory handle is only a grant. Never remove anything in the user's folder.
    if let Some(id) = old.as_string()
        && component(&id).is_ok()
    {
        let _ = remove_copy(&id).await;
    }
}

pub enum Selection {
    Folder(WebFolder),
    /// Show the total to the user before calling [`PickedFiles::copy_into`].
    Files(PickedFiles),
}

/// A local source. Relative paths are slash-separated, with "" for the folder itself.
#[derive(Clone)]
pub struct WebFolder {
    root: FileSystemDirectoryHandle,
    copied: bool,
}

impl WebFolder {
    /// Start from the page's click handler. Browsers without directory access offer multiple files.
    pub async fn pick(key: &str) -> Result<Selection, CoreError> {
        let picked = choose().await.map_err(browser_error)?;
        if let Some(files) = picked.dyn_ref::<Array>() {
            let files = files
                .iter()
                .map(|file| file.dyn_into::<File>().map_err(|_| invalid()))
                .collect::<Result<_, _>>()?;
            return PickedFiles::new(files).map(Selection::Files);
        }
        let handle = picked.dyn_into::<FileSystemDirectoryHandle>().map_err(|_| invalid())?;
        Self::remember(key, handle).await.map(Selection::Folder)
    }

    /// Also accepts an already chosen directory, e.g. from a drop.
    pub async fn remember(key: &str, root: FileSystemDirectoryHandle) -> Result<Self, CoreError> {
        let old = indexed::replace("folders", key, &root).await?;
        discard_copy(old).await;
        Ok(Self { root, copied: false })
    }

    /// Restore without prompting. Keep the handle even when [`Self::ensure_access`] says the
    /// browser needs a new gesture. A page can restore it and offer a reconnect button.
    pub async fn restore(key: &str) -> Result<Self, CoreError> {
        let stored = indexed::read("folders", key).await?;
        if stored.is_undefined() {
            return Err(CoreError::new(ErrorCode::NotFound, "no such saved music folder"));
        }
        let copied = stored.as_string();
        let handle = if let Some(id) = &copied {
            component(id)?;
            open_copy(id).await.map_err(browser_error)?
        } else {
            stored
        };
        let root = handle
            .dyn_into::<FileSystemDirectoryHandle>()
            .map_err(|_| CoreError::new(ErrorCode::Corrupt, "invalid saved music folder"))?;
        Ok(Self {
            root,
            copied: copied.is_some(),
        })
    }

    pub async fn forget(key: &str) -> Result<(), CoreError> {
        discard_copy(indexed::delete("folders", key).await?).await;
        Ok(())
    }

    pub async fn ensure_access(&self) -> Result<(), CoreError> {
        self.access(false).await
    }

    /// Only on a page gesture. Already-granted and denied handles never cause a prompt.
    pub async fn request_access(&self) -> Result<(), CoreError> {
        self.access(true).await
    }

    async fn access(&self, ask: bool) -> Result<(), CoreError> {
        if !self.copied {
            permission(&self.root, ask).await.map_err(browser_error)?;
        }
        Ok(())
    }

    pub async fn list(&self, path: &str) -> Result<Vec<FileInfo>, CoreError> {
        if !path.is_empty() {
            path.split('/').try_for_each(component)?;
        }
        listing(music_list(&self.root, path)).await
    }

    /// The caller can slice the File for tags and seeking without reading the entire track.
    pub async fn file(&self, path: &str) -> Result<File, CoreError> {
        let mut parts = path.split('/');
        let name = parts.next_back().ok_or_else(invalid)?;
        component(name)?;
        let mut dir = self.root.clone();
        for part in parts {
            component(part)?;
            dir = dir
                .get_directory_handle(part)
                .await
                .map_err(browser_error)?
                .dyn_into::<FileSystemDirectoryHandle>()
                .map_err(|_| invalid())?;
        }
        let handle = dir
            .get_file_handle(name)
            .await
            .map_err(browser_error)?
            .dyn_into::<FileSystemFileHandle>()
            .map_err(|_| invalid())?;
        handle
            .get_file()
            .await
            .map_err(browser_error)?
            .dyn_into::<File>()
            .map_err(|_| invalid())
    }
}

pub struct PickedFiles {
    files: Vec<File>,
}

impl PickedFiles {
    pub fn new(files: Vec<File>) -> Result<Self, CoreError> {
        if files.is_empty() {
            return Err(CoreError::new(ErrorCode::Cancelled, "no files chosen"));
        }
        let mut names = HashSet::new();
        for file in &files {
            let name = file.name();
            component(&name)?;
            if !names.insert(name) {
                return Err(CoreError::new(
                    ErrorCode::Conflict,
                    "two picked files have the same name",
                ));
            }
        }
        Ok(Self { files })
    }

    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|file| file.size() as u64).sum()
    }

    pub async fn copy_into(self, key: &str) -> Result<WebFolder, CoreError> {
        let files = Array::new();
        for file in self.files {
            files.push(&file);
        }
        let id = copy_files(&files).await.map_err(browser_error)?;
        match indexed::replace("folders", key, &id).await {
            Ok(old) => discard_copy(old).await,
            Err(error) => {
                discard_copy(id).await;
                return Err(error);
            }
        }
        WebFolder::restore(key).await
    }
}
