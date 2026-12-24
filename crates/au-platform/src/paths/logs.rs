//! Rotating log files and keeping secrets and home paths out of them.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};

use super::home_dir;

/// The size at which the active log rotates.
pub const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
/// The number of files kept, including the active one.
pub const MAX_LOG_FILES: usize = 5;

const ACTIVE_LOG: &str = "aurestia.log";
const MAX_PENDING: usize = 1024 * 1024;

/// Writes log lines into rotating files under one folder. Clones share the same files.
#[derive(Clone)]
pub struct LogWriter {
    inner: Arc<Mutex<LogState>>,
    home: Option<PathBuf>,
}

struct LogState {
    dir: PathBuf,
    current: Option<File>,
    size: u64,
    pending: Vec<u8>,
}

impl LogWriter {
    pub fn new(logs_dir: &Path) -> Result<Self, CoreError> {
        Self::with_home(logs_dir, home_dir())
    }

    /// As [`LogWriter::new`], with the home folder to hide. Tests pass a made-up home.
    pub fn with_home(logs_dir: &Path, home: Option<PathBuf>) -> Result<Self, CoreError> {
        std::fs::create_dir_all(logs_dir).map_err(|err| log_error(&err))?;
        let active = logs_dir.join(ACTIVE_LOG);
        let current = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&active)
            .map_err(|err| log_error(&err))?;
        let size = current.metadata().map_err(|err| log_error(&err))?.len();
        let mut state = LogState {
            dir: logs_dir.to_path_buf(),
            current: Some(current),
            size,
            pending: Vec::new(),
        };
        if state.size >= MAX_LOG_BYTES {
            state.rotate().map_err(|err| log_error(&err))?;
        }
        Ok(Self {
            inner: Arc::new(Mutex::new(state)),
            home,
        })
    }
}

impl Write for LogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut state = lock_state(&self.inner);
        state.pending.extend_from_slice(buf);
        self.drain_lines(&mut state)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let mut state = lock_state(&self.inner);
        self.drain_pending(&mut state)?;
        state.flush()
    }
}

impl Drop for LogWriter {
    fn drop(&mut self) {
        if Arc::strong_count(&self.inner) == 1 {
            let mut state = lock_state(&self.inner);
            let _ = self.drain_pending(&mut state);
            let _ = state.flush();
        }
    }
}

impl LogWriter {
    fn drain_lines(&self, state: &mut LogState) -> std::io::Result<()> {
        while let Some(position) = state.pending.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = state.pending.drain(..=position).collect();
            let text = String::from_utf8_lossy(&line);
            let redacted = redact(&text, self.home.as_deref());
            state.append(redacted.as_bytes())?;
        }
        if state.pending.len() > MAX_PENDING {
            self.drain_pending(state)?;
        }
        state.flush()
    }

    fn drain_pending(&self, state: &mut LogState) -> std::io::Result<()> {
        if state.pending.is_empty() {
            return Ok(());
        }
        let chunk = std::mem::take(&mut state.pending);
        let text = String::from_utf8_lossy(&chunk);
        let redacted = redact(&text, self.home.as_deref());
        state.append(redacted.as_bytes())
    }
}

impl LogState {
    fn append(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let mut offset = 0usize;
        while offset < bytes.len() {
            if self.size >= MAX_LOG_BYTES {
                self.rotate()?;
            }
            let room = (MAX_LOG_BYTES - self.size) as usize;
            let take = room.min(bytes.len() - offset);
            let file = self
                .current
                .as_mut()
                .ok_or_else(|| std::io::Error::other("the log file is not open"))?;
            file.write_all(&bytes[offset..offset + take])?;
            self.size += take as u64;
            offset += take;
        }
        Ok(())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self.current.as_mut() {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }

    fn rotate(&mut self) -> std::io::Result<()> {
        if let Some(mut file) = self.current.take() {
            file.flush()?;
            drop(file);
        }
        for index in (1..MAX_LOG_FILES - 1).rev() {
            let from = archive_path(&self.dir, index);
            let to = archive_path(&self.dir, index + 1);
            if from.exists() {
                remove_if_exists(&to)?;
                std::fs::rename(&from, &to)?;
            }
        }
        let first = archive_path(&self.dir, 1);
        remove_if_exists(&first)?;
        let active = self.dir.join(ACTIVE_LOG);
        if active.exists() {
            std::fs::rename(&active, &first)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(&active)?;
        self.current = Some(file);
        self.size = 0;
        Ok(())
    }
}

fn archive_path(dir: &Path, index: usize) -> PathBuf {
    dir.join(format!("{ACTIVE_LOG}.{index}"))
}

fn remove_if_exists(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn lock_state(inner: &Arc<Mutex<LogState>>) -> MutexGuard<'_, LogState> {
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

fn log_error(err: &std::io::Error) -> CoreError {
    let code = match err.kind() {
        std::io::ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
        std::io::ErrorKind::StorageFull => ErrorCode::StorageFull,
        _ => ErrorCode::Internal,
    };
    CoreError::new(code, "the log file could not be opened")
}

/// Removes tokens, passwords and the home folder path from a log line.
pub fn redact(text: &str, home: Option<&Path>) -> String {
    match home {
        Some(home) => {
            let hidden = redact_home(text, home);
            redact_secrets(&hidden)
        }
        None => redact_secrets(text),
    }
}

fn redact_home(text: &str, home: &Path) -> String {
    let mut current = text.to_owned();
    for variant in home_variants(home) {
        current = replace_home(&current, &variant);
    }
    current
}

fn home_variants(home: &Path) -> Vec<String> {
    let raw = home.to_string_lossy();
    let trimmed = raw.trim_end_matches(|ch| ch == '/' || ch == '\\');
    if trimmed.is_empty() || trimmed == "/" || trimmed == "\\" {
        return Vec::new();
    }
    let mut variants = Vec::new();
    for variant in [
        trimmed.to_owned(),
        trimmed.replace('\\', "/"),
        trimmed.replace('/', "\\"),
    ] {
        if !variant.is_empty() && !variants.contains(&variant) {
            variants.push(variant);
        }
    }
    variants
}

#[cfg(windows)]
fn replace_home(text: &str, variant: &str) -> String {
    replace_ascii_case_insensitive(text, variant, "~")
}

#[cfg(not(windows))]
fn replace_home(text: &str, variant: &str) -> String {
    text.replace(variant, "~")
}

#[cfg(windows)]
fn replace_ascii_case_insensitive(text: &str, needle: &str, replacement: &str) -> String {
    let haystack = text.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < haystack.len() {
        if index + needle.len() <= haystack.len()
            && haystack[index..index + needle.len()]
                .iter()
                .zip(needle)
                .all(|(left, right)| left.eq_ignore_ascii_case(right))
        {
            out.push_str(replacement);
            index += needle.len();
        } else {
            let Some(ch) = text[index..].chars().next() else {
                break;
            };
            out.push(ch);
            index += ch.len_utf8();
        }
    }
    out
}

struct SecretValue {
    start: usize,
    end: usize,
}

fn redact_secrets(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        if is_ident_start(bytes[index]) {
            let mut word_end = index + 1;
            while word_end < bytes.len() && is_ident_char(bytes[word_end]) {
                word_end += 1;
            }
            let word = &text[index..word_end];
            if is_sensitive(word)
                && let Some(value) = find_secret_value(bytes, word, word_end)
                && value.end > value.start
            {
                out.push_str(&text[copied..value.start]);
                out.push_str("***");
                copied = value.end;
                index = value.end;
                continue;
            }
            index = word_end;
            continue;
        }
        if bytes[index] < 0x80 {
            index += 1;
            continue;
        }
        let Some(ch) = text[index..].chars().next() else {
            break;
        };
        index += ch.len_utf8();
    }
    if copied == 0 {
        return text.to_owned();
    }
    out.push_str(&text[copied..]);
    out
}

fn find_secret_value(bytes: &[u8], word: &str, word_end: usize) -> Option<SecretValue> {
    let lower_word = word.to_ascii_lowercase();
    let mut cursor = word_end;
    if cursor < bytes.len() && matches!(bytes[cursor], b'"' | b'\'') {
        cursor += 1;
    }
    while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t') {
        cursor += 1;
    }
    if cursor >= bytes.len() || !matches!(bytes[cursor], b'=' | b':') {
        return None;
    }
    cursor += 1;
    while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t') {
        cursor += 1;
    }
    if cursor >= bytes.len() {
        return None;
    }

    if matches!(bytes[cursor], b'"' | b'\'') {
        let quote = bytes[cursor];
        let start = cursor + 1;
        let mut end = start;
        while end < bytes.len() {
            if bytes[end] == b'\\' {
                end = end.saturating_add(2);
                continue;
            }
            if bytes[end] == quote || matches!(bytes[end], b'\r' | b'\n') {
                break;
            }
            end += 1;
        }
        return Some(SecretValue {
            start,
            end: end.min(bytes.len()),
        });
    }

    let start = cursor;
    let long_value = is_header_key(&lower_word)
        || starts_with_ignore_ascii_case(&bytes[start..], b"bearer ")
        || starts_with_ignore_ascii_case(&bytes[start..], b"basic ");
    let mut end = start;
    while end < bytes.len() {
        let byte = bytes[end];
        let stop = if long_value {
            matches!(byte, b'\r' | b'\n' | b'"' | b'\'')
        } else {
            matches!(
                byte,
                b'&' | b';'
                    | b','
                    | b' '
                    | b'\t'
                    | b'\r'
                    | b'\n'
                    | b'"'
                    | b'\''
                    | b')'
                    | b']'
                    | b'}'
                    | b'`'
            )
        };
        if stop {
            break;
        }
        end += 1;
    }
    Some(SecretValue { start, end })
}

fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_ident_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

fn is_sensitive(word: &str) -> bool {
    if word.len() > 64 {
        return false;
    }
    let lower = word.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "pwd" | "auth" | "pass" | "passwd" | "password" | "secret" | "token" | "session" | "sessionid"
    ) {
        return true;
    }
    [
        "token",
        "password",
        "passwd",
        "secret",
        "api_key",
        "api-key",
        "apikey",
        "auth",
        "authorization",
        "cookie",
        "session",
        "session_id",
    ]
    .iter()
    .copied()
    .any(|suffix| lower.ends_with(suffix))
}

fn is_header_key(word: &str) -> bool {
    word.ends_with("authorization") || word.ends_with("cookie")
}

fn starts_with_ignore_ascii_case(bytes: &[u8], prefix: &[u8]) -> bool {
    bytes.len() >= prefix.len()
        && bytes[..prefix.len()]
            .iter()
            .zip(prefix)
            .all(|(left, right)| left.eq_ignore_ascii_case(right))
}
