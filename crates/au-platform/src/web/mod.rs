//! Browser adapters. Give each side of the platform its own end of a MessageChannel.
//! The engine bridge and the audio worker have separate ports.

mod files;
mod folder;
mod indexed;
mod media;
mod platform;
mod reader;
mod runtime;
mod secrets;

use au_contracts::error::{CoreError, ErrorCode};
use js_sys::Reflect;
use wasm_bindgen::JsValue;

pub use self::files::WebFiles;
pub use self::folder::{PickedFiles, Selection, WebFolder};
pub use self::media::WebMediaSession;
pub use self::platform::{PageSide, WebPlatform};
pub use self::reader::WorkerFile;
pub use self::runtime::WebRuntime;
pub use self::secrets::WebSecrets;

// Browser errors can contain a path or input value. Only the exception class crosses into Rust errors.
fn browser_error(error: JsValue) -> CoreError {
    let name = Reflect::get(&error, &"name".into()).ok().and_then(|v| v.as_string());
    let (code, message) = match name.as_deref() {
        Some("QuotaExceededError") => (ErrorCode::StorageFull, "browser storage is full"),
        Some("NotFoundError") => (ErrorCode::NotFound, "there is no such file or entry"),
        Some("NotAllowedError" | "SecurityError" | "NoModificationAllowedError") => {
            (ErrorCode::PermissionDenied, "the browser denied access")
        }
        Some("InvalidStateError" | "ConstraintError" | "InvalidModificationError") => {
            (ErrorCode::Conflict, "the browser resource is already in use")
        }
        Some("TypeMismatchError" | "DataError") => (ErrorCode::InvalidInput, "invalid browser entry"),
        Some("NotSupportedError" | "TypeError") => (ErrorCode::Unsupported, "browser feature unavailable"),
        Some("AbortError") => (ErrorCode::Cancelled, "browser operation cancelled"),
        _ => (ErrorCode::Internal, "browser operation failed"),
    };
    CoreError::new(code, message)
}
