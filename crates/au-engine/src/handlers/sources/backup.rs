//! Portable preferences. No provider is built, probed or signed in during an import.
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use au_contracts::engine::{NoticeLevel, Query, QueryResult, RestorePreview, SettingKey, SourceState, SourceStatus};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::platform::Private;
use au_contracts::provider::{SourceConfig, SourceKind};
use au_store::settings::SettingsRepo;
use au_store::sources::SourceRepo;
use au_theme::palette::visualizer::ColorStyle;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::oneshot;

use super::{Inbox, Message, config};
use crate::handlers::{settings::Writes, sound::Profiles};
use crate::spine::{EngineCx, notice, unfilled};

const LIMIT: usize = 2 * 1024 * 1024;
const FORMAT: &str = "aurestia.preferences";
/// In bytes.
const LONGEST_NAME: usize = 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preferences {
    format: String,
    version: u32,
    settings: BTreeMap<SettingKey, Value>,
    sources: Vec<Source>,
}

// Intentionally no source ID, enabled bit, sync cursor or authentication material.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Source {
    name: String,
    kind: SourceKind,
    priority: i32,
    base_url: Option<String>,
    username: Option<String>,
    options: Value,
}

fn invalid() -> CoreError {
    CoreError::new(
        ErrorCode::InvalidInput,
        "invalid or unsupported Aurestia preferences backup",
    )
}

// Only public display and playback preferences. Never export arbitrary UI, plugin,
// account, path, search history, telemetry opt-in or custom service settings.
fn portable(key: &SettingKey, value: &Value) -> bool {
    use SettingKey::*;
    match key {
        PlaybackQualityWifi
        | PlaybackQualityMetered
        | PlaybackDsp
        | PlaybackAutoplay
        | PlaybackAutomix
        | PlaybackSeekStep
        | ShuffleRules
        | DownloadsQuality
        | LibraryAnalysis
        | LibraryKeepWhenOff
        | LyricsLayers
        | LyricsTranslateTo
        | ThemeMode
        | ThemeAccent
        | ThemeContrast
        | ThemeReduceMotion
        | HomeShowOnStart
        | DesktopCloseAction
        | AppLanguage => true,
        Ui(name) => {
            let reset = value.is_null();
            match name.as_str() {
                "font.family" => {
                    reset
                        || value
                            .as_str()
                            .is_some_and(|s| s.len() <= 512 && !s.chars().any(char::is_control))
                }
                "font.size" => reset || matches!(value.as_u64(), Some(8..=24)),
                "zoom" => reset || value.as_f64().is_some_and(|v| (0.5..=2.5).contains(&v)),
                ColorStyle::SETTING => {
                    reset || ColorStyle::ALL.iter().any(|style| value.as_str() == Some(style.name()))
                }
                "backdrop.blur" => reset || matches!(value.as_u64(), Some(0..=100)),
                "lyrics-size" => reset || matches!(value.as_u64(), Some(85 | 100 | 120 | 145)),
                "player-bar" | "now-playing" | "visualizer" | "lyrics.style" => reset || value.is_object(),
                "lyrics.scale" => reset || matches!(value.as_u64(), Some(50..=300)),
                "lyrics.bold"
                | "lyrics.italic"
                | "lyrics.roomy"
                | "sidebar.details"
                | "visualizer.gradient"
                | "lyrics.prefer_online"
                | "swipeLike"
                | "swipeQueue"
                | "tray.lightweight"
                | "songs.keep_in_memory"
                | "covers.keep_in_memory" => reset || value.is_boolean(),
                name if name.starts_with("animations.") => value.is_boolean() || reset,
                _ => false,
            }
        }
        _ => false,
    }
}

/// Adding a source does not check its name, but an import does. Without this, one odd name stops the whole export.
fn portable_name(name: &str) -> String {
    let clean = name.replace(char::is_control, " ");
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return "Music".into();
    }
    trimmed[..trimmed.floor_char_boundary(LONGEST_NAME)]
        .trim_end()
        .to_owned()
}

impl Source {
    fn from_stored(mut cfg: SourceConfig) -> Result<Option<Self>, CoreError> {
        // Local document grants, opened files and managed plugin endpoints belong to one installation.
        if cfg.options["opened"] == true
            || cfg.options.get("plugin").is_some()
            || (cfg.kind == SourceKind::Local && cfg!(any(target_os = "android", target_family = "wasm")))
        {
            return Ok(None);
        }
        if let Some(fields) = cfg.options.as_object_mut() {
            fields.remove("certificateSha256");
            fields.remove("userId");
            fields.remove("opened");
        }
        config::clean(&mut cfg)?;
        if cfg.kind == SourceKind::Local {
            cfg.username = None;
        }
        Ok(Some(Self {
            name: portable_name(&cfg.name),
            kind: cfg.kind,
            priority: cfg.priority,
            base_url: cfg.base_url,
            username: cfg.username,
            options: cfg.options,
        }))
    }

    fn into_config(self) -> Result<SourceConfig, CoreError> {
        let mut cfg = SourceConfig {
            id: SourceId(0),
            name: self.name,
            kind: self.kind,
            priority: self.priority,
            base_url: self.base_url,
            username: self.username,
            options: self.options,
            enabled: false,
        };
        if cfg.name.trim().is_empty()
            || cfg.name.len() > LONGEST_NAME
            || cfg.name.chars().any(char::is_control)
            || ["certificateSha256", "userId", "plugin", "opened"]
                .iter()
                .any(|k| cfg.options.get(k).is_some())
        {
            return Err(invalid());
        }
        config::clean(&mut cfg)?;
        if cfg.kind == SourceKind::Local {
            let roots = cfg.options["roots"]
                .as_array()
                .filter(|r| !r.is_empty())
                .ok_or_else(invalid)?;
            let mut ids = BTreeSet::new();
            for root in roots {
                let id = root["id"].as_str().ok_or_else(invalid)?;
                if !ids.insert(id)
                    || id.contains(['/', '\\', '\0'])
                    || root["path"].as_str().is_none_or(|p| p.contains('\0'))
                {
                    return Err(invalid());
                }
            }
            cfg.username = None;
        }
        Ok(cfg)
    }
}

async fn export(cx: &EngineCx) -> Result<QueryResult, CoreError> {
    let db = cx.db()?;
    let settings = SettingsRepo::new(db.clone())
        .all()
        .await?
        .into_iter()
        .filter(|(key, value)| portable(key, value))
        .collect();
    // A file we write must always be readable by this version. One damaged source must not cost all the others.
    let mut sources = Vec::new();
    let mut damaged = 0;
    for row in SourceRepo::new(db.clone()).list().await? {
        match Source::from_stored(row.config) {
            Ok(None) => continue,
            Ok(Some(source)) if source.clone().into_config().is_ok() => sources.push(source),
            _ => damaged += 1,
        }
    }
    let backup = Preferences {
        format: FORMAT.into(),
        version: 1,
        settings,
        sources,
    };
    let data = serde_json::to_string_pretty(&backup).map_err(|_| invalid())?;
    validate(&data)?;
    if damaged > 0 {
        tracing::warn!(count = damaged, "invalid sources omitted from preferences backup");
        cx.notice(notice(NoticeLevel::Warning, "sources.preferences-incomplete"));
    }
    Ok(QueryResult::PreferencesBackup(Private::new(data)))
}

fn validate(data: &str) -> Result<Preferences, CoreError> {
    if data.len() > LIMIT {
        return Err(invalid());
    }
    let backup: Preferences = serde_json::from_str(data).map_err(|_| invalid())?;
    if backup.format != FORMAT || backup.version != 1 || backup.sources.len() > 512 || backup.settings.len() > 1024 {
        return Err(invalid());
    }
    for (key, value) in &backup.settings {
        if !portable(key, value) || key.check(value).is_err() {
            return Err(invalid());
        }
    }
    Ok(backup)
}

fn path_key(path: &str) -> String {
    let path = path.trim_end_matches(['/', '\\']);
    if cfg!(windows) {
        path.replace('\\', "/").to_lowercase()
    } else {
        path.to_owned()
    }
}

async fn missing(repo: &SourceRepo, sources: Vec<Source>) -> Result<Vec<SourceConfig>, CoreError> {
    let mut servers = BTreeSet::new();
    let mut folders = BTreeSet::new();
    let identity = |cfg: &SourceConfig| (cfg.kind, cfg.base_url.clone(), cfg.username.clone());
    for row in repo.list().await? {
        let mut cfg = row.config;
        if cfg.kind == SourceKind::Local {
            if cfg.options["opened"] == true {
                continue;
            }
            if let Some(roots) = cfg.options["roots"].as_array() {
                folders.extend(roots.iter().filter_map(|r| r["path"].as_str()).map(path_key));
            }
        } else if config::clean(&mut cfg).is_ok() {
            servers.insert(identity(&cfg));
        }
    }
    let mut added = Vec::new();
    for source in sources {
        let mut cfg = source.into_config()?;
        if cfg.kind == SourceKind::Local {
            if cfg!(any(target_os = "android", target_family = "wasm")) {
                continue;
            }
            let roots = cfg.options["roots"].as_array_mut().ok_or_else(invalid)?;
            roots.retain(|r| {
                r["path"]
                    .as_str()
                    .is_some_and(|path| std::path::Path::new(path).is_absolute() && folders.insert(path_key(path)))
            });
            if roots.is_empty() {
                continue;
            }
        } else if !servers.insert(identity(&cfg)) {
            continue;
        }
        added.push(cfg);
    }
    Ok(added)
}

// Bind confirmation to the effective plan, including which folders would be added.
// Only a digest stays in the engine if the user dismisses the review.
#[derive(Default)]
struct Reviewed(Mutex<Option<[u8; 32]>>);

fn fingerprint(settings: &BTreeMap<SettingKey, Value>, sources: &[SourceConfig]) -> Result<[u8; 32], CoreError> {
    let normalized = serde_json::to_vec(&(settings, sources)).map_err(|_| invalid())?;
    Ok(Sha256::digest(normalized).into())
}

pub(crate) async fn answer(cx: &EngineCx, query: Query) -> Result<QueryResult, CoreError> {
    match query {
        Query::ExportPreferences => export(cx).await,
        Query::PreviewRestore { data } => {
            let backup = validate(data.expose())?;
            let count = backup.sources.len();
            let added = missing(&SourceRepo::new(cx.db()?.clone()), backup.sources).await?;
            let digest = fingerprint(&backup.settings, &added)?;
            *cx.state::<Reviewed>()
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(digest);
            Ok(QueryResult::RestorePreview(RestorePreview {
                settings: backup.settings.len() as u32,
                skipped: (count - added.len()) as u32,
                sources: added.into_iter().map(|s| s.name).collect(),
            }))
        }
        _ => unfilled(),
    }
}

pub(crate) async fn restore(cx: &EngineCx, data: Private) -> Result<(), CoreError> {
    let plan = validate(data.expose())?;
    // Serialize the duplicate check with additions and removals. The settings
    // dispatcher awaits this message, so other settings writes also stay ordered.
    if let Some(to) = cx.state::<Inbox>().0.get() {
        let stopped = || CoreError::new(ErrorCode::Cancelled, "source manager stopped");
        let (done, result) = oneshot::channel();
        to.send(Message::Restore(plan, done)).map_err(|_| stopped())?;
        result.await.map_err(|_| stopped())??;
    } else {
        apply(cx, plan).await?;
    }
    cx.notice(notice(NoticeLevel::Success, "sources.preferences-restored"));
    Ok(())
}

pub(super) async fn apply(cx: &EngineCx, plan: Preferences) -> Result<(), CoreError> {
    let repo = SourceRepo::new(cx.db()?.clone());
    let mut sources = missing(&repo, plan.sources).await?;
    let digest = fingerprint(&plan.settings, &sources)?;
    if cx
        .state::<Reviewed>()
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
        != Some(digest)
    {
        return Err(CoreError::new(ErrorCode::Conflict, "review this backup again"));
    }
    // The OS keychain may outlive a database reset. Never reuse an occupied
    // credential slot or clear a secret belonging to a different database.
    if !sources.is_empty() {
        let secrets = cx.platform.secrets();
        let mut last = repo.last_allocated_id().await?.0;
        for cfg in &mut sources {
            loop {
                last = last.checked_add(1).ok_or_else(invalid)?;
                let id = SourceId(last);
                let occupied = secrets.get(&config::key(id)).await.map_err(config::safe)?;
                if occupied.is_none() {
                    cfg.id = id;
                    break;
                }
            }
        }
    }
    let affects_library = plan.settings.contains_key(&SettingKey::LibraryKeepWhenOff);
    let inserted = {
        // Match sound's lock order and keep its flush out of the store-to-slice update.
        let profiles = cx.state::<Profiles>();
        let _writer = profiles.writing.lock().await;
        let writes = cx.state::<Writes>();
        let _writing = writes.0.lock().await;
        let inserted = repo
            .restore_preferences(&plan.settings, sources, cx.rt.unix_ms())
            .await?;
        profiles.restore_settings(&cx.slices, plan.settings);
        inserted
    };
    if !inserted.is_empty() {
        cx.slices.sources.update(|current| {
            current.sources.extend(inserted.into_iter().map(|config| SourceStatus {
                config,
                tracks: 0,
                last_sync_at: None,
                state: SourceState::Idle,
                capabilities: Default::default(),
            }))
        });
    }
    if affects_library {
        crate::handlers::library::shown_again(cx).await;
    }
    Ok(())
}

#[cfg(test)]
mod color_tests {
    use super::*;

    #[test]
    fn only_known_styles_and_reset_are_portable() {
        let key = SettingKey::Ui(ColorStyle::SETTING.into());
        for style in ColorStyle::ALL {
            assert!(portable(&key, &Value::from(style.name())));
        }
        assert!(portable(&key, &Value::Null));
        assert!(!portable(&key, &Value::from("other")));
        assert!(!portable(&key, &Value::Bool(false)));
    }
}
