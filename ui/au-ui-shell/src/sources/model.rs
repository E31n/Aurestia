//! Pure helpers for source configuration, URL checks, error guidance, and display formatting.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use au_contracts::engine::{SourceIntent, SourceState, SourceStatus};
use au_contracts::error::ErrorCode;
use au_contracts::ids::{SourceId, UnixMs};
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_ui_kit::{IconName, t};
use gpui_kit::SharedString;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// One folder belonging to a local source. `id` stays unchanged when other folders change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LocalRoot {
    pub(crate) id: String,
    pub(crate) path: String,
}

/// Reads local folder roots from `SourceConfig.options`.
pub(crate) fn parse_roots(options: &Value) -> Vec<LocalRoot> {
    options
        .get("roots")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let id = item.get("id")?.as_str()?.trim();
                    let path = item.get("path")?.as_str()?.trim();
                    (!id.is_empty() && !path.is_empty()).then(|| LocalRoot {
                        id: id.to_owned(),
                        path: path.to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Encodes local folder roots in the exact shape the engine validates.
pub(crate) fn roots_options(roots: &[LocalRoot]) -> Value {
    let items: Vec<Value> = roots
        .iter()
        .map(|root| json!({ "id": root.id, "path": root.path }))
        .collect();
    json!({ "roots": items })
}

/// Returns a deterministic id that does not collide with any existing root.
/// Uses `"root"` for the first folder, then `"root-2"`, `"root-3"`, ...
#[cfg(not(target_family = "wasm"))]
pub(crate) fn next_root_id(existing: &[LocalRoot]) -> String {
    if !existing.iter().any(|root| root.id == "root") {
        return "root".to_owned();
    }
    let mut index = 2usize;
    loop {
        let candidate = format!("root-{index}");
        if !existing.iter().any(|root| root.id == candidate) {
            return candidate;
        }
        index += 1;
    }
}

/// True for the engine's special local source holding individually opened files.
pub(crate) fn is_opened_files(cfg: &SourceConfig) -> bool {
    cfg.kind == SourceKind::Local && cfg.options.get("opened").and_then(Value::as_bool) == Some(true)
}

/// Last path component for default source names.
pub(crate) fn folder_display_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
        .to_owned()
}

/// Result of cleaning a user-typed server or plugin address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NormalizedUrl {
    pub(crate) url: String,
    pub(crate) assumed_https: bool,
    pub(crate) insecure_http: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UrlProblem {
    Empty,
    BadScheme,
    Invalid,
}

/// Normalizes a server address the same way the engine does:
/// accepts addresses without a scheme (assuming `https://`) and strips trailing slashes
/// plus `/rest` or `/web` suffixes.
pub(crate) fn normalize_url(raw: &str) -> Result<NormalizedUrl, UrlProblem> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(UrlProblem::Empty);
    }
    let (scheme, rest, assumed_https) = if let Some((scheme, rest)) = trimmed.split_once("://") {
        let lower = scheme.to_ascii_lowercase();
        if lower != "http" && lower != "https" {
            return Err(UrlProblem::BadScheme);
        }
        (lower, rest, false)
    } else {
        ("https".to_owned(), trimmed, true)
    };
    if rest.contains('?') || rest.contains('#') || rest.contains(char::is_whitespace) {
        return Err(UrlProblem::Invalid);
    }
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, path),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err(UrlProblem::Invalid);
    }
    let host = extract_host(authority).ok_or(UrlProblem::Invalid)?;
    let path_trimmed = path.trim_end_matches('/');
    let path_trimmed = if path_trimmed.eq_ignore_ascii_case("rest") || path_trimmed.eq_ignore_ascii_case("web") {
        ""
    } else if let Some(prefix) = path_trimmed.strip_suffix("/rest") {
        prefix.trim_end_matches('/')
    } else if let Some(prefix) = path_trimmed.strip_suffix("/web") {
        prefix.trim_end_matches('/')
    } else {
        path_trimmed
    };
    let url = if path_trimmed.is_empty() {
        format!("{scheme}://{authority}")
    } else {
        format!("{scheme}://{authority}/{path_trimmed}")
    };
    let insecure_http = scheme == "http" && !is_local_host(host);
    Ok(NormalizedUrl {
        url,
        assumed_https,
        insecure_http,
    })
}

pub(crate) fn is_insecure_url(raw: &str) -> bool {
    normalize_url(raw).is_ok_and(|normalized| normalized.insecure_http)
}

fn extract_host(authority: &str) -> Option<&str> {
    if let Some(after_bracket) = authority.strip_prefix('[') {
        let (ip, rest) = after_bracket.split_once(']')?;
        if ip.is_empty() || ip.parse::<Ipv6Addr>().is_err() {
            return None;
        }
        if !rest.is_empty() {
            let port = rest.strip_prefix(':')?;
            if port.is_empty() || port.parse::<u16>().is_err() {
                return None;
            }
        }
        return Some(ip);
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => (host, Some(port)),
        _ => (authority, None),
    };
    if host.is_empty() {
        return None;
    }
    if let Some(port) = port
        && (port.is_empty() || port.parse::<u16>().is_err())
    {
        return None;
    }
    Some(host)
}

fn is_local_host(host: &str) -> bool {
    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    if lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".home.arpa")
    {
        return true;
    }
    match lower.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => !is_public_v4(ip),
        Ok(IpAddr::V6(ip)) => !is_public_v6(ip),
        Err(_) => false,
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || (a == 100 && (64..=127).contains(&b)))
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_public_v4(mapped);
    }
    let first = ip.segments()[0];
    !(ip.is_loopback()
        || ip.is_unspecified()
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
        || ip.is_multicast())
}

/// Builds clean server options preserving valid existing entries for the kind.
pub(crate) fn build_server_options(kind: SourceKind, existing: &Value, cert_sha256: Option<&str>) -> Value {
    let mut map = Map::new();
    if let Some(obj) = existing.as_object() {
        match kind {
            SourceKind::HttpPlugin => {
                if let Some(id) = obj.get("plugin").and_then(Value::as_str) {
                    map.insert("plugin".to_owned(), Value::String(id.to_owned()));
                }
            }
            SourceKind::Subsonic => {
                if let Some(api_key) = obj.get("apiKey").and_then(Value::as_bool) {
                    map.insert("apiKey".to_owned(), Value::Bool(api_key));
                }
            }
            SourceKind::Jellyfin => {
                if let Some(user_id) = obj.get("userId").and_then(Value::as_str) {
                    map.insert("userId".to_owned(), Value::String(user_id.to_owned()));
                }
            }
            _ => {}
        }
        if matches!(kind, SourceKind::Jellyfin | SourceKind::Subsonic)
            && let Some(ids) = obj.get("libraryIds")
        {
            map.insert("libraryIds".to_owned(), ids.clone());
        }
        if cert_sha256.is_none()
            && let Some(pin) = obj.get("certificateSha256").and_then(Value::as_str)
            && !pin.is_empty()
        {
            map.insert("certificateSha256".to_owned(), Value::String(pin.to_owned()));
        }
    }
    if let Some(pin) = cert_sha256
        && !pin.trim().is_empty()
    {
        map.insert("certificateSha256".to_owned(), Value::String(pin.trim().to_owned()));
    }
    Value::Object(map)
}

/// Plain-language problem text and next step for a connection or source error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ErrorGuidance {
    pub(crate) message: SharedString,
    pub(crate) next_step: SharedString,
    pub(crate) certificate_sha256: Option<String>,
}

/// Maps every `ErrorCode` to its own text and next step. Returns `None` for `Cancelled`.
pub(crate) fn error_guidance(code: &ErrorCode) -> Option<ErrorGuidance> {
    let (message, next_step, certificate_sha256) = match code {
        ErrorCode::Cancelled => return None,
        ErrorCode::Offline => (t!("sources.error-offline"), t!("sources.error-offline-next"), None),
        ErrorCode::Timeout => (t!("sources.error-timeout"), t!("sources.error-timeout-next"), None),
        ErrorCode::Unauthorized => (
            t!("sources.error-unauthorized"),
            t!("sources.error-unauthorized-next"),
            None,
        ),
        ErrorCode::PermissionDenied => (
            t!("sources.error-permission-denied"),
            t!("sources.error-permission-denied-next"),
            None,
        ),
        ErrorCode::NotFound => (t!("sources.error-not-found"), t!("sources.error-not-found-next"), None),
        ErrorCode::Unsupported => (
            t!("sources.error-unsupported"),
            t!("sources.error-unsupported-next"),
            None,
        ),
        ErrorCode::RateLimited { retry_after_ms } => {
            let next = match retry_after_ms {
                Some(ms) if *ms >= 1000 => {
                    let seconds = (*ms).div_ceil(1000);
                    t!("sources.error-rate-limited-wait", seconds = seconds)
                }
                _ => t!("sources.error-rate-limited-next"),
            };
            (t!("sources.error-rate-limited"), next, None)
        }
        ErrorCode::Conflict => (t!("sources.error-conflict"), t!("sources.error-conflict-next"), None),
        ErrorCode::InvalidInput => (
            t!("sources.error-invalid-input"),
            t!("sources.error-invalid-input-next"),
            None,
        ),
        ErrorCode::MediaUnplayable => (
            t!("sources.error-media-unplayable"),
            t!("sources.error-media-unplayable-next"),
            None,
        ),
        ErrorCode::DeviceUnavailable => (
            t!("sources.error-device-unavailable"),
            t!("sources.error-device-unavailable-next"),
            None,
        ),
        ErrorCode::StorageFull => (
            t!("sources.error-storage-full"),
            t!("sources.error-storage-full-next"),
            None,
        ),
        ErrorCode::Corrupt => (t!("sources.error-corrupt"), t!("sources.error-corrupt-next"), None),
        ErrorCode::Internal => (t!("sources.error-internal"), t!("sources.error-internal-next"), None),
        ErrorCode::Certificate { sha256 } => (
            t!("sources.error-certificate"),
            t!("sources.error-certificate-next"),
            Some(sha256.clone()),
        ),
        ErrorCode::BlockedByBrowser => (
            t!("sources.error-blocked-by-browser"),
            t!("sources.error-blocked-by-browser-next"),
            None,
        ),
        _ => (t!("sources.error-unknown"), t!("sources.error-unknown-next"), None),
    };
    Some(ErrorGuidance {
        message,
        next_step,
        certificate_sha256,
    })
}

pub(crate) fn kind_label(kind: SourceKind) -> SharedString {
    match kind {
        SourceKind::Local => t!("sources.kind-local"),
        SourceKind::Subsonic => t!("sources.kind-subsonic"),
        SourceKind::Jellyfin => t!("sources.kind-jellyfin"),
        SourceKind::HttpPlugin => t!("sources.kind-plugin"),
        _ => t!("sources.page-title"),
    }
}

pub(crate) fn kind_icon(kind: SourceKind) -> IconName {
    match kind {
        SourceKind::Local => IconName::Monitor,
        SourceKind::HttpPlugin => IconName::PlugCircle,
        _ => IconName::Server,
    }
}

pub(crate) fn capability_labels(caps: Capabilities) -> Vec<SharedString> {
    let entries = [
        (Capabilities::INDEXABLE, "sources.cap-indexable"),
        (Capabilities::LIVE_SEARCH, "sources.cap-live-search"),
        (Capabilities::LIKES, "sources.cap-likes"),
        (Capabilities::RATINGS, "sources.cap-ratings"),
        (Capabilities::PLAYLISTS_READ, "sources.cap-playlists-read"),
        (Capabilities::PLAYLISTS_WRITE, "sources.cap-playlists-write"),
        (Capabilities::LYRICS, "sources.cap-lyrics"),
        (Capabilities::WORD_LYRICS, "sources.cap-word-lyrics"),
        (Capabilities::SIMILAR, "sources.cap-similar"),
        (Capabilities::REPORT, "sources.cap-report"),
        (Capabilities::TRANSCODE, "sources.cap-transcode"),
        (Capabilities::QUEUE_SYNC, "sources.cap-queue-sync"),
        (Capabilities::CHANGE_FEED, "sources.cap-change-feed"),
    ];
    entries
        .into_iter()
        .filter(|(flag, _)| caps.contains(*flag))
        .map(|(_, key)| t!(key))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StateTone {
    Muted,
    Positive,
    Accent,
    Warning,
    Danger,
}

pub(crate) fn state_display(status: &SourceStatus) -> (SharedString, StateTone) {
    if !status.config.enabled {
        return (t!("sources.state-off"), StateTone::Muted);
    }
    match &status.state {
        SourceState::Idle => (t!("sources.state-idle"), StateTone::Positive),
        SourceState::Syncing { done: 0, total: None } => (t!("sources.state-syncing"), StateTone::Accent),
        SourceState::Syncing {
            done,
            total: Some(total),
        } => (
            t!("sources.state-syncing-progress", done = *done, total = *total),
            StateTone::Accent,
        ),
        SourceState::Syncing { done, total: None } => {
            (t!("sources.state-syncing-done", done = *done), StateTone::Accent)
        }
        SourceState::Offline => (t!("sources.state-offline"), StateTone::Warning),
        SourceState::NeedsLogin => (t!("sources.state-needs-login"), StateTone::Warning),
        SourceState::Failed { error } => {
            let reason = error_guidance(&error.code)
                .map(|guide| guide.message)
                .unwrap_or_else(|| t!("sources.error-unknown"));
            (t!("sources.state-failed", reason = reason.as_ref()), StateTone::Danger)
        }
        _ => (t!("sources.state-unknown"), StateTone::Muted),
    }
}

/// "5 minutes ago", and the day when it is more than a month.
pub(crate) fn format_last_sync(last_sync_at: Option<UnixMs>) -> SharedString {
    let Some(at) = last_sync_at else {
        return t!("sources.last-read-never");
    };
    let minutes = (unix_ms() - at).max(0) / 60_000;
    match (minutes, minutes / 60, minutes / 1_440) {
        (0, ..) => t!("sources.last-read-now"),
        (minutes, 0, _) => t!("sources.last-read-minutes", count = minutes),
        (_, hours, 0) => t!("sources.last-read-hours", count = hours),
        (.., days @ 1..=30) => t!("sources.last-read-days", count = days),
        _ => {
            let (year, month, day) = civil_from_days(at.div_euclid(86_400_000));
            t!("sources.last-read", time = format!("{year:04}-{month:02}-{day:02}"))
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn unix_ms() -> UnixMs {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |now| UnixMs::try_from(now.as_millis()).unwrap_or(UnixMs::MAX))
}

#[cfg(target_family = "wasm")]
fn unix_ms() -> UnixMs {
    js_sys::Date::now() as UnixMs
}

/// Howard Hinnant's Gregorian calendar conversion from Unix epoch days.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

/// Display order: highest priority first, then lowest source id first.
pub(crate) fn sorted_indices(sources: &[SourceStatus]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..sources.len()).collect();
    order.sort_by(|&a, &b| {
        let left = &sources[a].config;
        let right = &sources[b].config;
        right.priority.cmp(&left.priority).then_with(|| left.id.cmp(&right.id))
    });
    order
}

/// Computes `SetPriority` intents to move a source one slot up or down in display order.
pub(crate) fn reorder_intents(sources: &[SourceStatus], id: SourceId, up: bool) -> Vec<SourceIntent> {
    let mut order = sorted_indices(sources);
    let Some(pos) = order.iter().position(|&idx| sources[idx].config.id == id) else {
        return Vec::new();
    };
    let target = if up {
        let Some(prev) = pos.checked_sub(1) else {
            return Vec::new();
        };
        prev
    } else if pos + 1 < order.len() {
        pos + 1
    } else {
        return Vec::new();
    };
    let a = &sources[order[pos]].config;
    let b = &sources[order[target]].config;
    if a.priority != b.priority {
        return vec![
            SourceIntent::SetPriority {
                id: a.id,
                priority: b.priority,
            },
            SourceIntent::SetPriority {
                id: b.id,
                priority: a.priority,
            },
        ];
    }
    order.swap(pos, target);
    let total = order.len() as i32;
    let mut intents = Vec::new();
    for (rank, idx) in order.into_iter().enumerate() {
        let cfg = &sources[idx].config;
        let priority = total - rank as i32;
        if cfg.priority != priority {
            intents.push(SourceIntent::SetPriority { id: cfg.id, priority });
        }
    }
    intents
}

/// Display name for a source, falling back to its kind label when empty.
pub(crate) fn display_name(cfg: &SourceConfig) -> SharedString {
    if is_opened_files(cfg) {
        t!("sources.opened-files")
    } else if cfg.name.trim().is_empty() {
        kind_label(cfg.kind)
    } else {
        SharedString::from(cfg.name.clone())
    }
}
