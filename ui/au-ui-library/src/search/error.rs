//! What a failed search or folder read tells the user.

use au_contracts::error::{CoreError, ErrorCode};
use au_ui_kit::t;
use gpui_kit::SharedString;

/// The text for an error of the engine, chosen by its code. The message is for logs.
pub(crate) fn error_text(error: &CoreError) -> SharedString {
    match &error.code {
        ErrorCode::Offline => t!("find.error-offline"),
        ErrorCode::Timeout => t!("find.error-timeout"),
        ErrorCode::Unauthorized => t!("find.error-unauthorized"),
        ErrorCode::PermissionDenied => t!("find.error-permission-denied"),
        ErrorCode::NotFound => t!("find.error-not-found"),
        ErrorCode::Unsupported => t!("find.error-unsupported"),
        ErrorCode::RateLimited { .. } => t!("find.error-rate-limited"),
        ErrorCode::BlockedByBrowser => t!("find.error-blocked"),
        ErrorCode::Certificate { .. } => t!("find.error-certificate"),
        _ => t!("find.error-other"),
    }
}
