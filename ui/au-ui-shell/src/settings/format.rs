//! Reading settings, their defaults and how values read as words.

use au_contracts::engine::{CloseAction, Quality, SettingKey, SettingsSlice, ShuffleRules, TranslateService};
use au_contracts::home::Accent;
use au_contracts::lyrics::LyricLayers;
use au_contracts::theme::{Rgba, ThemeMode};
use au_ui_kit::backdrop::ColorStyle;
use au_ui_kit::motion::Category;
use au_ui_kit::{strings, t};
use gpui_kit::SharedString;
use serde::de::DeserializeOwned;
use serde_json::Value;

pub(super) fn style_label(style: ColorStyle) -> SharedString {
    match style {
        ColorStyle::Tonal => t!("settings.colour-tonal"),
        ColorStyle::Vibrant => t!("settings.colour-vibrant"),
        ColorStyle::Expressive => t!("settings.colour-expressive"),
        ColorStyle::Faithful => t!("settings.colour-faithful"),
        ColorStyle::Mono => t!("settings.colour-mono"),
    }
}

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// Shared defaults for open boolean settings. Resetting restores the same
/// value shown by the switch and the modified-settings filter.
pub(super) fn toggle_default(key: &SettingKey) -> Option<bool> {
    let SettingKey::Ui(name) = key else { return None };
    match name.as_str() {
        SettingsSlice::LIGHTWEIGHT_TRAY | super::SIDEBAR_DETAILS => Some(true),
        au_ui_kit::cover::MEMORY_SETTING
        | SettingsSlice::SONG_MEMORY
        | SettingsSlice::DATA_SAVER
        | SettingsSlice::PREFER_ONLINE_LYRICS => Some(false),
        _ => None,
    }
}

/// What the setting is now. A missing or invalid value reads as the default.
pub(super) fn effective(key: &SettingKey, settings: &SettingsSlice) -> Value {
    if super::is_color_style(key) {
        return au_ui_kit::Tokens::preferred_style(settings).name().into();
    }
    if matches!(key, SettingKey::Ui(name) if name == au_ui_kit::backdrop::BLUR_SETTING) {
        return au_ui_kit::backdrop::blur_percent(settings).into();
    }
    if let Some(default) = toggle_default(key) {
        return settings
            .values
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(default)
            .into();
    }
    settings
        .values
        .get(key)
        .filter(|value| key.check(value).is_ok())
        .cloned()
        .unwrap_or_else(|| key.default_value())
}

pub(super) fn parse<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

pub(super) fn is_changed(key: &SettingKey, settings: &SettingsSlice) -> bool {
    if super::is_color_style(key) {
        return au_ui_kit::Tokens::preferred_style(settings) != ColorStyle::default();
    }
    if matches!(key, SettingKey::Ui(name) if name == au_ui_kit::backdrop::BLUR_SETTING) {
        return au_ui_kit::backdrop::blur_percent(settings) != au_ui_kit::backdrop::DEFAULT_BLUR;
    }
    if let Some(default) = toggle_default(key) {
        return effective(key, settings).as_bool() != Some(default);
    }
    if Category::from_key(key).is_some() || matches!(key, SettingKey::Ui(name) if name == super::VISUAL_GRADIENT) {
        return effective(key, settings).as_bool() == Some(false);
    }
    effective(key, settings) != key.default_value()
}

/// Settings that configure an outside service, so Offline only blocks them.
pub(super) fn is_network_key(key: &SettingKey) -> bool {
    matches!(
        key,
        SettingKey::LyricsOnline
            | SettingKey::CoversOnline
            | SettingKey::LyricsTranslateService
            | SettingKey::ScrobbleListenbrainz
            | SettingKey::ScrobbleLastfm
            | SettingKey::ServerStatus
            | SettingKey::ArtZerochanUser
            | SettingKey::ConnectRelay
            | SettingKey::DiscordPresence
    )
}

pub(super) fn cache_mib(bytes: u64) -> f32 {
    (bytes / MIB).clamp(128, 16_384) as f32
}

pub(super) fn cache_bytes(mib: f32) -> u64 {
    mib.round().clamp(128.0, 16_384.0) as u64 * MIB
}

pub(super) fn quality_label(quality: Quality) -> SharedString {
    match quality {
        Quality::Original => t!("settings.quality-original"),
        Quality::Kbps320 => t!("settings.quality-kbps", kbps = 320),
        Quality::Kbps256 => t!("settings.quality-kbps", kbps = 256),
        Quality::Kbps192 => t!("settings.quality-kbps", kbps = 192),
        Quality::Kbps128 => t!("settings.quality-kbps", kbps = 128),
        Quality::Kbps96 => t!("settings.quality-kbps", kbps = 96),
        _ => t!("settings.quality-unknown"),
    }
}

pub(super) fn seek_label(seconds: u8) -> SharedString {
    t!("settings.seconds", value = seconds.to_string())
}

pub(super) fn close_label(action: CloseAction) -> SharedString {
    match action {
        CloseAction::Ask => t!("settings.close-ask"),
        CloseAction::Tray => t!("settings.close-tray"),
        CloseAction::Quit => t!("settings.close-quit"),
        _ => t!("settings.close-ask"),
    }
}

pub(super) fn mode_label(mode: ThemeMode) -> SharedString {
    match mode {
        ThemeMode::System => t!("settings.mode-system"),
        ThemeMode::Light => t!("settings.mode-light"),
        ThemeMode::Dark => t!("settings.mode-dark"),
        ThemeMode::Amoled => t!("settings.mode-amoled"),
        _ => t!("settings.mode-system"),
    }
}

pub(super) fn accent_display(value: &Value) -> String {
    match parse::<Accent>(value) {
        Some(Accent::Fixed { color }) => color.to_string(),
        _ => String::new(),
    }
}

pub(super) fn translate_label(service: &TranslateService) -> SharedString {
    match service {
        TranslateService::MyMemory => t!("settings.translate-mymemory"),
        TranslateService::LibreTranslate { url } => t!("settings.translate-libretranslate-url", url = url.clone()),
        _ => t!("settings.translate-mymemory"),
    }
}

pub(super) fn accent_from_text(text: &str) -> Option<Accent> {
    text.trim().parse::<Rgba>().ok().map(|color| Accent::Fixed { color })
}

/// The default or current value in words, for the undo line.
pub(super) fn format_value(key: &SettingKey, value: &Value) -> SharedString {
    match key {
        SettingKey::PlaybackQualityWifi | SettingKey::PlaybackQualityMetered | SettingKey::DownloadsQuality => {
            match parse::<Quality>(value) {
                Some(quality) => quality_label(quality),
                None => t!("settings.quality-unknown"),
            }
        }
        SettingKey::PlaybackSeekStep => seek_label(parse::<u8>(value).unwrap_or(5)),
        SettingKey::PlaybackAutoplay
        | SettingKey::PlaybackAutomix
        | SettingKey::DownloadsMetered
        | SettingKey::LibraryAnalysis
        | SettingKey::LibraryKeepWhenOff
        | SettingKey::PluginsAutoUpdate
        | SettingKey::LyricsOnline
        | SettingKey::CoversOnline
        | SettingKey::LyricsTranslateAlways
        | SettingKey::ScrobbleListenbrainz
        | SettingKey::ScrobbleLastfm
        | SettingKey::ServerStatus
        | SettingKey::HomeShowOnStart
        | SettingKey::DiscordPresence
        | SettingKey::PrivacyOfflineOnly => bool_label(value.as_bool().unwrap_or(false)),
        SettingKey::ShuffleRules => match parse::<ShuffleRules>(value) {
            Some(rules) => shuffle_label(&rules),
            None => t!("settings.value-unknown"),
        },
        SettingKey::CacheLimitBytes => bytes_label(value.as_u64().unwrap_or(0)),
        SettingKey::DownloadsFolder => string_or(value, t!("settings.folder-app")),
        SettingKey::LyricsLayers => match parse::<LyricLayers>(value) {
            Some(layers) => layers_label(&layers),
            None => t!("settings.layers-none"),
        },
        SettingKey::LyricsTranslateService => match parse::<TranslateService>(value) {
            Some(service) => translate_label(&service),
            None => t!("settings.translate-mymemory"),
        },
        SettingKey::ThemeMode => match parse::<ThemeMode>(value) {
            Some(mode) => mode_label(mode),
            None => t!("settings.mode-system"),
        },
        SettingKey::ThemeAccent => match parse::<Accent>(value) {
            Some(Accent::Fixed { color }) => SharedString::from(color.to_string()),
            Some(Accent::Neutral) => t!("settings.accent-neutral"),
            _ => t!("settings.accent-auto"),
        },
        SettingKey::Ui(name) if name == au_ui_kit::backdrop::BLUR_SETTING => {
            let percent = value.as_u64().unwrap_or(u64::from(au_ui_kit::backdrop::DEFAULT_BLUR));
            t!("settings.percent", value = percent.to_string())
        }
        SettingKey::ThemeContrast => t!("settings.percent", value = value.as_u64().unwrap_or(0).to_string()),
        SettingKey::ThemeReduceMotion => bool_label(!value.as_bool().unwrap_or(false)),
        SettingKey::ArtZerochanUser => string_or(value, t!("settings.account-none")),
        SettingKey::ConnectRelay => string_or(value, t!("settings.relay-none")),
        SettingKey::ConnectDeviceName => string_or(value, t!("settings.device-default")),
        SettingKey::DesktopCloseAction => match parse::<CloseAction>(value) {
            Some(action) => close_label(action),
            None => t!("settings.close-ask"),
        },
        SettingKey::AppLanguage | SettingKey::LyricsTranslateTo => match value.as_str() {
            Some(tag) if !tag.is_empty() => strings::language(tag),
            _ => t!("settings.language-system"),
        },
        SettingKey::PlaybackDsp => t!("settings.sound-default"),
        SettingKey::Ui(_) if Category::from_key(key).is_some() => bool_label(value.as_bool().unwrap_or(true)),
        key if super::is_color_style(key) => style_label(parse(value).unwrap_or_default()),
        SettingKey::Ui(name) if name == super::VISUAL_GRADIENT => {
            if value.as_bool().unwrap_or(true) {
                t!("settings.colour-gradient")
            } else {
                t!("settings.colour-single")
            }
        }
        key if toggle_default(key).is_some() => bool_label(value.as_bool().unwrap_or(false)),
        SettingKey::Ui(_) => t!("settings.ui-value"),
        _ => t!("settings.value-unknown"),
    }
}

fn bool_label(on: bool) -> SharedString {
    if on { t!("settings.on") } else { t!("settings.off") }
}

fn string_or(value: &Value, empty: SharedString) -> SharedString {
    match value.as_str() {
        Some(text) if !text.is_empty() => SharedString::from(text.to_owned()),
        _ => empty,
    }
}

pub(super) fn used_bytes(bytes: u64) -> SharedString {
    if bytes >= GIB {
        t!(
            "settings.gigabytes",
            value = format!("{:.2}", bytes as f64 / GIB as f64)
        )
    } else if bytes >= MIB {
        t!(
            "settings.megabytes",
            value = format!("{:.1}", bytes as f64 / MIB as f64)
        )
    } else if bytes >= 1024 {
        t!("settings.kilobytes", value = format!("{:.1}", bytes as f64 / 1024.0))
    } else {
        bytes_label(bytes)
    }
}

fn bytes_label(bytes: u64) -> SharedString {
    if bytes >= GIB && bytes.is_multiple_of(GIB) {
        t!("settings.gigabytes", value = (bytes / GIB).to_string())
    } else if bytes >= MIB && bytes.is_multiple_of(MIB) {
        t!("settings.megabytes", value = (bytes / MIB).to_string())
    } else {
        t!("settings.bytes", value = bytes.to_string())
    }
}

fn layers_label(layers: &LyricLayers) -> SharedString {
    let mut parts = Vec::new();
    if layers.reading {
        parts.push(t!("settings.layers-reading").to_string());
    }
    if layers.romanized {
        parts.push(t!("settings.layers-romanized").to_string());
    }
    if layers.translation {
        parts.push(t!("settings.layers-translation").to_string());
    }
    if parts.is_empty() {
        t!("settings.layers-none")
    } else {
        SharedString::from(parts.join(", "))
    }
}

fn shuffle_label(rules: &ShuffleRules) -> SharedString {
    t!(
        "settings.shuffle-default-value",
        artist = rules.artist_gap.to_string(),
        album = rules.album_gap.to_string(),
        recent = (rules.recency_weight * 100.0).round().to_string(),
        under = rules.skip_under_s.to_string(),
        rating = rules.skip_rating_at_most.to_string(),
    )
}
