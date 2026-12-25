//! Small structured-clone records shared by page and worker. A write is successful only after commit.

use au_contracts::error::CoreError;
use js_sys::Promise;
use wasm_bindgen::prelude::*;

use super::browser_error;

// The second request must be issued synchronously in the first request's success callback.
// In particular, two workers racing to create a key must both get the winner's CryptoKey.
#[wasm_bindgen(inline_js = r#"
async function open() {
    return new Promise((resolve, reject) => {
        const request = indexedDB.open("aurestia-platform", 1);
        request.onupgradeneeded = () => {
            for (const name of ["keys", "secrets", "folders"]) request.result.createObjectStore(name);
        };
        request.onblocked = () => reject(new DOMException("", "InvalidStateError"));
        request.onerror = () => reject(request.error);
        request.onsuccess = () => resolve(request.result);
    });
}
export async function transact(table, name, operation, value) {
    const db = await open();
    try {
        return await new Promise((resolve, reject) => {
            const tx = db.transaction(table, operation === "read" ? "readonly" : "readwrite");
            const store = tx.objectStore(table);
            let result;
            tx.onabort = () => reject(tx.error);
            tx.oncomplete = () => resolve(result);
            const read = store.get(name);
            read.onsuccess = () => {
                result = read.result;
                try {
                    switch (operation) {
                        case "delete": store.delete(name); break;
                        case "replace": store.put(value, name); break;
                        case "init":
                            if (result === undefined) {
                                store.add(value, name);
                                result = value;
                            }
                            break;
                    }
                } catch (error) { tx.abort(); reject(error); }
            };
        });
    } finally { db.close(); }
}
"#)]
extern "C" {
    fn transact(table: &str, name: &str, operation: &str, value: &JsValue) -> Promise;
}

pub(super) async fn read(table: &str, name: &str) -> Result<JsValue, CoreError> {
    transact(table, name, "read", &JsValue::UNDEFINED)
        .await
        .map_err(browser_error)
}

pub(super) async fn replace(table: &str, name: &str, value: &JsValue) -> Result<JsValue, CoreError> {
    transact(table, name, "replace", value).await.map_err(browser_error)
}

pub(super) async fn delete(table: &str, name: &str) -> Result<JsValue, CoreError> {
    transact(table, name, "delete", &JsValue::UNDEFINED)
        .await
        .map_err(browser_error)
}

pub(super) async fn install_key(value: &JsValue) -> Result<JsValue, CoreError> {
    transact("keys", "aes", "init", value).await.map_err(browser_error)
}
