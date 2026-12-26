//! Private app files. The OPFS root for these is separate from SQLite and picked music.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{FileInfo, Files};
use au_contracts::rt::BoxFut;
use js_sys::{Array, Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use web_sys::FileSystemDirectoryHandle;

use super::browser_error;

// create:true makes a zero-byte entry visible even if the worker dies before close(). Use one
// prefix byte in every committed app file (including empty files). Never expose unfinished
// entries. User-picked files are plain Files and have no prefix.
//
// Hold the lock for the entire underlying operation even if Rust drops the waiting future.
#[wasm_bindgen(inline_js = r#"
async function locked(mode, action) {
    if (!navigator.locks || !navigator.storage?.getDirectory)
        throw new DOMException("", "NotSupportedError");
    return navigator.locks.request("aurestia-files", {mode}, async () => {
        const root = await navigator.storage.getDirectory();
        return action(await root.getDirectoryHandle("aurestia-files", {create:true}));
    });
}
async function folder(root, path, create = false) {
    for (const name of path.split("/")) {
        if (name) root = await root.getDirectoryHandle(name, {create});
    }
    return root;
}
async function parent(root, path, create = false) {
    const index = path.lastIndexOf("/");
    return [await folder(root, path.slice(0, index), create), path.slice(index + 1)];
}
async function committed(handle) {
    const file = await handle.getFile();
    if (!file.size) throw new DOMException("", "NotFoundError");
    return file;
}
export async function snapshot(path) {
    return locked("shared", async root => {
        const [dir, name] = await parent(root, path);
        const file = await committed(await dir.getFileHandle(name));
        return new File([file.slice(1)], name);
    });
}
export async function read_bytes(path, start, length) {
    return locked("shared", async root => {
        const [dir, name] = await parent(root, path);
        const file = await committed(await dir.getFileHandle(name));
        const first = Math.min(file.size, start + 1);
        const end = length < 0 ? file.size : Math.min(file.size, first + length);
        if (end - first > 0x7fffffff) throw new DOMException("", "DataError");
        return file.slice(first, end).arrayBuffer();
    });
}
async function write(handle, bytes, append, prefix) {
    const size = append ? (await handle.getFile()).size : 0;
    const stream = await handle.createWritable({keepExistingData:append});
    try {
        if (size) await stream.seek(size);
        else if (prefix) await stream.write(new Uint8Array([1]));
        await stream.write(bytes);
        await stream.close();
        return prefix ? Math.max(0, size - 1) + bytes.byteLength : bytes.size - 1;
    } catch (error) {
        try { await stream.abort(); } catch {}
        throw error;
    }
}
export async function store_bytes(path, bytes, append) {
    return locked("exclusive", async root => {
        const [dir, name] = await parent(root, path, true);
        const handle = await dir.getFileHandle(name, {create:true});
        try { return await write(handle, bytes, append, true); }
        catch (error) {
            // A refused first write must not block making a directory with this name later.
            try { if (!(await handle.getFile()).size) await dir.removeEntry(name); } catch {}
            throw error;
        }
    });
}
async function entry(dir, name) {
    try {
        const handle = await dir.getFileHandle(name);
        await committed(handle);
        return handle;
    } catch (error) {
        if (error.name !== "TypeMismatchError") throw error;
        return dir.getDirectoryHandle(name);
    }
}
export async function remove_entry(path) {
    return locked("exclusive", async root => {
        const [dir, name] = await parent(root, path);
        await entry(dir, name);
        await dir.removeEntry(name, {recursive:true});
    });
}
// Directory moves and FileSystemHandle.move are not available in every browser.
// Copy through Blob handles to avoid loading a download into Wasm memory.
async function copy(source, target, name) {
    if (source.kind === "file") {
        const file = await committed(source);
        await write(await target.getFileHandle(name, {create:true}), file, false, false);
        return;
    }
    try {
        await target.getDirectoryHandle(name);
        throw new DOMException("", "InvalidModificationError");
    } catch (error) { if (error.name !== "NotFoundError") throw error; }
    const dest = await target.getDirectoryHandle(name, {create:true});
    try {
        for await (const child of source.values()) {
            if (child.kind === "file" && !(await child.getFile()).size) continue;
            await copy(child, dest, child.name);
        }
    } catch (error) {
        try { await target.removeEntry(name, {recursive:true}); } catch {}
        throw error;
    }
}
export async function rename_entry(from, to) {
    return locked("exclusive", async root => {
        const [dir, name] = await parent(root, from);
        const source = await entry(dir, name);
        if (from === to) return;
        if (to.startsWith(from + "/")) throw new DOMException("", "DataError");
        const [dest, next] = await parent(root, to, true);
        if (source.kind === "file" && source.move) return source.move(dest, next);
        await copy(source, dest, next);
        await dir.removeEntry(name, {recursive:true});
    });
}
async function entries(dir, prefix) {
    const rows = [];
    for await (const handle of dir.values()) {
        if (handle.kind === "directory") rows.push([handle.name, true, 0, 0]);
        else {
            const file = await handle.getFile();
            if (file.size >= prefix) rows.push([file.name, false, file.size - prefix, file.lastModified]);
        }
    }
    return rows;
}
export async function app_list(path) {
    return locked("shared", async root => entries(await folder(root, path), 1));
}
export async function music_list(root, path) {
    return entries(await folder(root, path), 0);
}
"#)]
extern "C" {
    fn snapshot(path: &str) -> Promise;
    fn read_bytes(path: &str, start: f64, length: f64) -> Promise;
    fn store_bytes(path: &str, bytes: Uint8Array, append: bool) -> Promise;
    fn remove_entry(path: &str) -> Promise;
    fn rename_entry(from: &str, to: &str) -> Promise;
    fn app_list(path: &str) -> Promise;
    pub(super) fn music_list(root: &FileSystemDirectoryHandle, path: &str) -> Promise;
}

fn invalid() -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, "this file name cannot be used")
}

fn outside() -> CoreError {
    CoreError::new(ErrorCode::NotFound, "there is no such file")
}

fn reserved(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

fn path(raw: &str, allow_root: bool) -> Result<String, CoreError> {
    if raw.starts_with('/') || raw.contains(['\0', '\\']) {
        return Err(outside());
    }
    let mut parts = raw.split('/').filter(|part| !part.is_empty() && *part != ".");
    let mut clean = match parts.next() {
        Some(root @ ("data" | "cache" | "logs")) => root.to_owned(),
        _ => return Err(outside()),
    };
    for name in parts {
        if name == ".." {
            return Err(outside());
        }
        if reserved(name) || name.contains([':', '<', '>', '"', '|', '?', '*']) || name.ends_with(['.', ' ']) {
            return Err(invalid());
        }
        clean.push('/');
        clean.push_str(name);
    }
    if !allow_root && !clean.contains('/') {
        return Err(CoreError::new(ErrorCode::InvalidInput, "this is a folder"));
    }
    Ok(clean)
}

pub(super) async fn listing(request: Promise) -> Result<Vec<FileInfo>, CoreError> {
    let rows = request
        .await
        .map_err(browser_error)?
        .dyn_into::<Array>()
        .map_err(|_| invalid())?;
    let mut entries = Vec::new();
    for row in rows.iter() {
        let row = row.dyn_into::<Array>().map_err(|_| invalid())?;
        entries.push(FileInfo {
            name: row.get(0).as_string().ok_or_else(invalid)?,
            folder: row.get(1).as_bool().ok_or_else(invalid)?,
            bytes: row.get(2).as_f64().ok_or_else(invalid)? as u64,
            modified_at: row.get(3).as_f64().ok_or_else(invalid)? as i64,
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

async fn read(raw: &str, start: u64, length: f64) -> Result<Vec<u8>, CoreError> {
    let buffer = read_bytes(&path(raw, false)?, start as f64, length)
        .await
        .map_err(browser_error)?;
    Ok(Uint8Array::new(&buffer).to_vec())
}

async fn store(raw: &str, bytes: Vec<u8>, append: bool) -> Result<u64, CoreError> {
    let path = path(raw, false)?;
    let data = Uint8Array::from(bytes.as_slice());
    drop(bytes);
    let size = store_bytes(&path, data, append).await.map_err(browser_error)?;
    Ok(size.as_f64().ok_or_else(invalid)? as u64)
}

#[derive(Clone, Copy, Default)]
pub struct WebFiles;

impl WebFiles {
    /// Open a committed download in a dedicated worker without buffering it in memory.
    pub async fn open(raw: &str) -> Result<super::WorkerFile, CoreError> {
        let file = snapshot(&path(raw, false)?).await.map_err(browser_error)?;
        super::WorkerFile::new(&file.unchecked_into())
    }
}

impl Files for WebFiles {
    fn read<'a>(&'a self, raw: &'a str) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(read(raw, 0, -1.0))
    }

    fn read_at<'a>(&'a self, raw: &'a str, start: u64, len: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(read(raw, start, f64::from(len)))
    }

    fn write<'a>(&'a self, raw: &'a str, bytes: Vec<u8>) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move { store(raw, bytes, false).await.map(|_| ()) })
    }

    fn append<'a>(&'a self, raw: &'a str, bytes: Vec<u8>) -> BoxFut<'a, Result<u64, CoreError>> {
        Box::pin(store(raw, bytes, true))
    }

    fn rename<'a>(&'a self, from: &'a str, to: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move {
            rename_entry(&path(from, false)?, &path(to, false)?)
                .await
                .map_err(browser_error)?;
            Ok(())
        })
    }

    fn remove<'a>(&'a self, raw: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move {
            remove_entry(&path(raw, false)?).await.map_err(browser_error)?;
            Ok(())
        })
    }

    fn list<'a>(&'a self, raw: &'a str) -> BoxFut<'a, Result<Vec<FileInfo>, CoreError>> {
        Box::pin(async move {
            match listing(app_list(&path(raw, true)?)).await {
                Err(error) if error.code == ErrorCode::NotFound => Ok(Vec::new()),
                result => result,
            }
        })
    }
}
