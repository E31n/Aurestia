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
const MAX_PENDING: usize = MAX_LOG_BYTES as usize;

/// Writes log lines into rotating files under one folder. Clones share the same files.
/// Flush publishes complete lines. A partial line stays together for redaction
/// until its newline or the final writer is dropped.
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
    skipping_line: bool,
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
        // A full file rotates on the next write, which tries again if another program holds the file.
        let state = LogState {
            dir: logs_dir.to_path_buf(),
            current: Some(current),
            size,
            pending: Vec::new(),
            skipping_line: false,
        };
        Ok(Self {
            inner: Arc::new(Mutex::new(state)),
            home,
        })
    }
}

impl Write for LogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut state = lock_state(&self.inner);
        for part in buf.split_inclusive(|&b| b == b'\n') {
            let complete = part.ends_with(b"\n");
            if state.skipping_line {
                state.skipping_line = !complete;
                continue;
            }
            // Never split a value across two independent redaction passes.
            if part.len() - usize::from(complete) > MAX_PENDING - state.pending.len() {
                state.pending.clear();
                state.skipping_line = !complete;
                state.append(b"[oversized log line omitted]\n")?;
                continue;
            }
            state.pending.extend_from_slice(part);
            if complete {
                self.drain_pending(&mut state)?;
            }
        }
        state.flush()?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let mut state = lock_state(&self.inner);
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
            if let Err(err) = file.write_all(&bytes[offset..offset + take]) {
                // Part of it may have been written. Count that too, or the file outgrows its limit.
                self.size = file.metadata().map_or(self.size, |info| info.len());
                return Err(err);
            }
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

    /// Can stop at any step and be called again: a retry never pushes out another archive.
    fn rotate(&mut self) -> std::io::Result<()> {
        if let Some(mut file) = self.current.take() {
            file.flush()?;
            drop(file);
        }
        let active = self.dir.join(ACTIVE_LOG);
        if active.exists() {
            // Move archives only up to the first free number. An attempt that failed leaves one.
            let oldest = MAX_LOG_FILES - 1;
            let free = (1..=oldest)
                .find(|&index| !archive_path(&self.dir, index).exists())
                .unwrap_or(oldest);
            remove_if_exists(&archive_path(&self.dir, free))?;
            for index in (1..free).rev() {
                std::fs::rename(archive_path(&self.dir, index), archive_path(&self.dir, index + 1))?;
            }
            std::fs::rename(&active, archive_path(&self.dir, 1))?;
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
    let trimmed = raw.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() || trimmed == "/" || trimmed == "\\" {
        return Vec::new();
    }
    let forward = trimmed.replace('\\', "/");
    let backward = trimmed.replace('/', "\\");
    let mut variants = Vec::new();
    for variant in [
        trimmed.to_owned(),
        // As in a file address.
        forward.replace(' ', "%20"),
        forward,
        // As `{:?}` and JSON write it.
        backward.replace('\\', "\\\\"),
        backward,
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
            if let Some(value) = sensitive_span(bytes, word, word_end)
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

fn sensitive_span(bytes: &[u8], word: &str, end: usize) -> Option<SecretValue> {
    if is_sensitive(word) {
        return find_secret_value(bytes, word, end);
    }
    let tail = &bytes[end..];
    if word.eq_ignore_ascii_case("bearer") && matches!(tail.first(), Some(b' ' | b'\t')) {
        let start = end + tail.iter().take_while(|&&b| matches!(b, b' ' | b'\t')).count();
        let len = bytes[start..]
            .iter()
            .take_while(|&&b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'='))
            .count();
        return Some(SecretValue {
            start,
            end: start + len,
        });
    }
    if let Some(rest) = tail.strip_prefix(b"://") {
        let authority = rest
            .split(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'?' | b'#'))
            .next()?;
        let start = end + 3;
        let at = authority.iter().rposition(|&b| b == b'@')?;
        return Some(SecretValue { start, end: start + at });
    }
    None
}

fn find_secret_value(bytes: &[u8], word: &str, word_end: usize) -> Option<SecretValue> {
    let lower_word = word.to_ascii_lowercase();
    let mut cursor = word_end;
    if let Some((_, escapes)) = quote_at(bytes, cursor) {
        cursor += escapes + 1;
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
    // `{:?}` of an optional value.
    if bytes[cursor..].starts_with(b"Some(") {
        cursor += b"Some(".len();
    }
    if cursor >= bytes.len() {
        return None;
    }

    if let Some((quote, escapes)) = quote_at(bytes, cursor) {
        let start = cursor + escapes + 1;
        return Some(SecretValue {
            start,
            end: quoted_end(bytes, start, quote, escapes),
        });
    }

    let start = cursor;
    let long_value = is_header_key(&lower_word)
        || starts_with_ignore_ascii_case(&bytes[start..], b"bearer ")
        || starts_with_ignore_ascii_case(&bytes[start..], b"basic ");
    let mut end = start;
    while end < bytes.len() {
        let byte = bytes[end];
        // `Digest username="…", response="…"`: a quoted part belongs to the header.
        if long_value && matches!(byte, b'"' | b'\'') && end > start && bytes[end - 1] == b'=' {
            end = quoted_end(bytes, end + 1, byte, 0);
            if bytes.get(end) == Some(&byte) {
                end += 1;
            }
            continue;
        }
        let stop = if long_value {
            matches!(byte, b'\r' | b'\n' | b'"' | b'\'')
        } else {
            matches!(
                byte,
                b'&' | b';' | b',' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b')' | b']' | b'}' | b'`'
            )
        };
        if stop {
            break;
        }
        end += 1;
    }
    Some(SecretValue { start, end })
}

/// The quote here and the backslashes before it, as in JSON that was logged as a string: `\"token\"`.
fn quote_at(bytes: &[u8], at: usize) -> Option<(u8, usize)> {
    let rest = &bytes[at..];
    let escapes = rest.iter().take_while(|&&byte| byte == b'\\').count();
    match rest.get(escapes) {
        Some(&quote @ (b'"' | b'\'')) => Some((quote, escapes)),
        _ => None,
    }
}

/// Where a quoted value ends: before the closing quote, which has as many backslashes as the opening one, or at the
/// end of the line. Escaped quotes inside the value have more.
fn quoted_end(bytes: &[u8], start: usize, quote: u8, escapes: usize) -> usize {
    let mut run = 0usize;
    for (at, &byte) in bytes.iter().enumerate().skip(start) {
        match byte {
            b'\\' => run += 1,
            b'\r' | b'\n' => return at,
            _ if byte == quote && run % (2 * (escapes + 1)) == escapes => return at - escapes,
            _ => run = 0,
        }
    }
    bytes.len()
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
    // `api_key`, `api-key` and `apiKey` are the same name.
    let mut name = word.to_ascii_lowercase();
    name.retain(|ch| !matches!(ch, '_' | '-'));
    matches!(name.as_str(), "pwd" | "pass")
        || [
            "token",
            "password",
            "passwd",
            "passphrase",
            "secret",
            "credential",
            "credentials",
            "apikey",
            "accesskey",
            "privatekey",
            "secretkey",
            "sessionkey",
            "auth",
            "authorization",
            "cookie",
            "session",
            "sessionid",
        ]
        .iter()
        .any(|suffix| name.ends_with(suffix))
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
