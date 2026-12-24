//! What the user reads when something did not work. The texts are in `notices.en.ftl`.

use std::collections::BTreeMap;

use au_contracts::engine::{Notice, NoticeLevel};
use au_contracts::error::{CoreError, ErrorCode};

/// Without arguments and without a button. `key` is `<folder>.<name>`: the text is the message `<name>` of
/// `notices.en.ftl` in the folder of the module.
pub fn notice(level: NoticeLevel, key: &str) -> Notice {
    Notice {
        level,
        key: key.into(),
        args: BTreeMap::new(),
        action: None,
    }
}

/// `None` for what was stopped on purpose.
pub(super) fn of_error(error: &CoreError) -> Option<Notice> {
    use NoticeLevel::{Error, Info, Warning};
    let (level, key) = match error.code {
        ErrorCode::Cancelled => return None,
        // Nothing is broken, a later version brings it.
        ErrorCode::Unsupported => (Info, "spine.not-here-yet"),
        ErrorCode::Offline => (Warning, "spine.offline"),
        ErrorCode::Timeout => (Warning, "spine.timeout"),
        ErrorCode::NotFound => (Warning, "spine.not-found"),
        ErrorCode::RateLimited { .. } => (Warning, "spine.rate-limited"),
        ErrorCode::Conflict => (Warning, "spine.conflict"),
        ErrorCode::Unauthorized => (Error, "spine.unauthorized"),
        ErrorCode::PermissionDenied => (Error, "spine.permission-denied"),
        ErrorCode::InvalidInput => (Error, "spine.invalid-input"),
        ErrorCode::MediaUnplayable => (Error, "spine.media-unplayable"),
        ErrorCode::DeviceUnavailable => (Error, "spine.device-unavailable"),
        ErrorCode::StorageFull => (Error, "spine.storage-full"),
        ErrorCode::Corrupt => (Error, "spine.corrupt"),
        ErrorCode::Certificate { .. } => (Error, "spine.certificate"),
        ErrorCode::BlockedByBrowser => (Error, "spine.blocked-by-browser"),
        _ => (Error, "spine.internal"),
    };
    Some(notice(level, key))
}
