//! The settings pages this crate brings, written as plain data.

use au_contracts::engine::SettingKey;
use au_ui_kit::motion::Category;
use au_ui_kit::{Control, SettingRow, SettingsPage};

use super::{about, cache, info, login, plugins, shortcuts};

fn row(label: &'static str, help: &'static str, control: Control) -> SettingRow {
    SettingRow { label, help, control }
}

fn page(id: &'static str, title: &'static str, icon: &'static str, order: u16, rows: Vec<SettingRow>) -> SettingsPage {
    SettingsPage {
        id,
        title,
        icon,
        order,
        rows,
    }
}

pub(super) fn all() -> Vec<SettingsPage> {
    vec![
        playback(),
        lyrics(),
        appearance(),
        animations(),
        scrobbling(),
        downloads(),
        plugins_page(),
        privacy(),
        shortcuts_page(),
        about_page(),
    ]
}

fn animations() -> SettingsPage {
    let mut rows = vec![row(
        "settings.animations.enabled-label",
        "settings.animations.enabled-help",
        Control::Key(SettingKey::ThemeReduceMotion),
    )];
    rows.extend(Category::ALL.map(|category| {
        let (label, help) = match category {
            Category::Hover => ("settings.animations.hover-label", "settings.animations.hover-help"),
            Category::Controls => (
                "settings.animations.controls-label",
                "settings.animations.controls-help",
            ),
            Category::Dropdowns => (
                "settings.animations.dropdowns-label",
                "settings.animations.dropdowns-help",
            ),
            Category::Menus => ("settings.animations.menus-label", "settings.animations.menus-help"),
            Category::Navigation => (
                "settings.animations.navigation-label",
                "settings.animations.navigation-help",
            ),
            Category::Selection => (
                "settings.animations.selection-label",
                "settings.animations.selection-help",
            ),
            Category::Stats => ("settings.animations.stats-label", "settings.animations.stats-help"),
            Category::Player => ("settings.animations.player-label", "settings.animations.player-help"),
            Category::Titles => ("settings.animations.titles-label", "settings.animations.titles-help"),
            Category::Waveform => (
                "settings.animations.waveform-label",
                "settings.animations.waveform-help",
            ),
            Category::Loading => ("settings.animations.loading-label", "settings.animations.loading-help"),
            Category::Lyrics => ("settings.animations.lyrics-label", "settings.animations.lyrics-help"),
            Category::Visualizer => (
                "settings.animations.visualizer-label",
                "settings.animations.visualizer-help",
            ),
            Category::Covers => ("settings.animations.covers-label", "settings.animations.covers-help"),
            Category::Theme => ("settings.animations.theme-label", "settings.animations.theme-help"),
            Category::Splash => ("settings.animations.splash-label", "settings.animations.splash-help"),
        };
        row(label, help, Control::Key(category.key()))
    }));
    page("animations", "settings.page.animations", "wind", 55, rows)
}

fn plugins_page() -> SettingsPage {
    page(
        "plugins",
        "settings.page.plugins",
        "widget",
        75,
        vec![
            #[cfg(not(any(target_family = "wasm", target_os = "android")))]
            row(
                "settings.plugins.auto-update",
                "settings.plugins.auto-update-help",
                Control::Key(SettingKey::PluginsAutoUpdate),
            ),
            // Without an explanation it gets the whole width and brings its own.
            row("settings.plugins.list-label", "", Control::Custom(plugins::list)),
            row(
                "settings.plugins.keep-label",
                "settings.plugins.keep-help",
                Control::Key(SettingKey::LibraryKeepWhenOff),
            ),
        ],
    )
}

fn playback() -> SettingsPage {
    page(
        "playback",
        "settings.page.playback",
        "music-note",
        20,
        vec![
            row(
                "settings.playback.quality-wifi-label",
                "settings.playback.quality-wifi-help",
                Control::Key(SettingKey::PlaybackQualityWifi),
            ),
            row(
                "settings.playback.quality-metered-label",
                "settings.playback.quality-metered-help",
                Control::Key(SettingKey::PlaybackQualityMetered),
            ),
            #[cfg(not(any(target_family = "wasm", target_os = "android")))]
            row(
                "settings.playback.data-saver-label",
                "settings.playback.data-saver-help",
                Control::Key(SettingKey::Ui(au_contracts::engine::SettingsSlice::DATA_SAVER.into())),
            ),
            row(
                "settings.playback.autoplay-label",
                "settings.playback.autoplay-help",
                Control::Key(SettingKey::PlaybackAutoplay),
            ),
            row(
                "settings.playback.automix-label",
                "settings.playback.automix-help",
                Control::Key(SettingKey::PlaybackAutomix),
            ),
            row(
                "settings.playback.seek-step-label",
                "settings.playback.seek-step-help",
                Control::Key(SettingKey::PlaybackSeekStep),
            ),
            row(
                "settings.playback.shuffle-label",
                "settings.playback.shuffle-help",
                Control::Key(SettingKey::ShuffleRules),
            ),
            row(
                "settings.playback.analysis-label",
                "settings.playback.analysis-help",
                Control::Key(SettingKey::LibraryAnalysis),
            ),
            row(
                "settings.playback.close-label",
                "settings.playback.close-help",
                Control::Key(SettingKey::DesktopCloseAction),
            ),
            #[cfg(windows)]
            row(
                "settings.playback.light-tray-label",
                "settings.playback.light-tray-help",
                Control::Key(SettingKey::Ui(
                    au_contracts::engine::SettingsSlice::LIGHTWEIGHT_TRAY.into(),
                )),
            ),
        ],
    )
}

fn lyrics() -> SettingsPage {
    page(
        "lyrics",
        "settings.page.lyrics",
        "chat-square-quote",
        40,
        vec![
            row(
                "settings.lyrics.prefer-online-label",
                "settings.lyrics.prefer-online-help",
                Control::Key(SettingKey::Ui(
                    au_contracts::engine::SettingsSlice::PREFER_ONLINE_LYRICS.into(),
                )),
            ),
            row(
                "settings.lyrics.translate-always-label",
                "settings.lyrics.translate-always-help",
                Control::Key(SettingKey::LyricsTranslateAlways),
            ),
            row(
                "settings.lyrics.translate-to-label",
                "settings.lyrics.translate-to-help",
                Control::Key(SettingKey::LyricsTranslateTo),
            ),
            row(
                "settings.lyrics.layers-label",
                "settings.lyrics.layers-help",
                Control::Key(SettingKey::LyricsLayers),
            ),
        ],
    )
}

fn appearance() -> SettingsPage {
    page(
        "appearance",
        "settings.page.appearance",
        "palette",
        50,
        vec![
            row(
                "settings.appearance.home-label",
                "settings.appearance.home-help",
                Control::Custom(super::view::lobbies),
            ),
            row(
                "settings.appearance.mode-label",
                "settings.appearance.mode-help",
                Control::Key(SettingKey::ThemeMode),
            ),
            row(
                "settings.appearance.accent-label",
                "settings.appearance.accent-help",
                Control::Key(SettingKey::ThemeAccent),
            ),
            row(
                "settings.appearance.contrast-label",
                "settings.appearance.contrast-help",
                Control::Key(SettingKey::ThemeContrast),
            ),
            row(
                "settings.appearance.blur-label",
                "settings.appearance.blur-help",
                Control::Key(SettingKey::Ui(au_ui_kit::backdrop::BLUR_SETTING.into())),
            ),
            row(
                "settings.appearance.colour-style-label",
                "settings.appearance.colour-style-help",
                Control::Key(SettingKey::Ui(super::COLOR_STYLE.into())),
            ),
            row(
                "settings.appearance.accent-colours",
                "settings.appearance.visualizer-help",
                Control::Key(SettingKey::Ui(super::VISUAL_GRADIENT.into())),
            ),
            row(
                "settings.appearance.sidebar-details-label",
                "settings.appearance.sidebar-details-help",
                Control::Key(SettingKey::Ui(super::SIDEBAR_DETAILS.into())),
            ),
            row(
                "settings.appearance.language-label",
                "settings.appearance.language-help",
                Control::Key(SettingKey::AppLanguage),
            ),
            row(
                "settings.appearance.font-label",
                "settings.appearance.font-help",
                Control::Custom(super::fonts::picker),
            ),
            row(
                "settings.appearance.font-size-label",
                "settings.appearance.font-size-help",
                Control::Custom(super::fonts::size::picker),
            ),
        ],
    )
}

fn scrobbling() -> SettingsPage {
    page(
        "scrobbling",
        "settings.page.scrobbling",
        "star",
        70,
        vec![
            row(
                "settings.privacy.server-status-label",
                "settings.privacy.server-status-help",
                Control::Key(SettingKey::ServerStatus),
            ),
            row(
                "settings.privacy.listenbrainz-label",
                "settings.privacy.listenbrainz-help",
                Control::Key(SettingKey::ScrobbleListenbrainz),
            ),
            row(
                "settings.scrobble.listenbrainz-label",
                "settings.scrobble.listenbrainz-help",
                Control::Custom(login::listenbrainz),
            ),
            row(
                "settings.privacy.lastfm-label",
                "settings.privacy.lastfm-help",
                Control::Key(SettingKey::ScrobbleLastfm),
            ),
            row(
                "settings.scrobble.lastfm-label",
                "settings.scrobble.lastfm-help",
                Control::Custom(login::lastfm),
            ),
            row(
                "settings.scrobble.discord-label",
                "settings.scrobble.discord-help",
                Control::Key(SettingKey::DiscordPresence),
            ),
        ],
    )
}

fn downloads() -> SettingsPage {
    page(
        "downloads",
        "settings.page.downloads",
        "cloud-download",
        80,
        vec![
            row(
                "settings.storage.quality-label",
                "settings.storage.quality-help",
                Control::Key(SettingKey::DownloadsQuality),
            ),
            row(
                "settings.storage.folder-label",
                "settings.storage.folder-help",
                Control::Key(SettingKey::DownloadsFolder),
            ),
            row(
                "settings.storage.metered-label",
                "settings.storage.metered-help",
                Control::Key(SettingKey::DownloadsMetered),
            ),
            #[cfg(not(any(target_family = "wasm", target_os = "android")))]
            row(
                "settings.storage.song-memory-label",
                "settings.storage.song-memory-help",
                Control::Key(SettingKey::Ui(au_contracts::engine::SettingsSlice::SONG_MEMORY.into())),
            ),
            row(
                "settings.storage.cache-label",
                "settings.storage.cache-help",
                Control::Key(SettingKey::CacheLimitBytes),
            ),
            row(
                "settings.storage.clear-label",
                "settings.storage.clear-help",
                Control::Custom(cache::clear),
            ),
            row(
                "settings.storage.cover-memory-label",
                "settings.storage.cover-memory-help",
                Control::Key(SettingKey::Ui(au_ui_kit::cover::MEMORY_SETTING.into())),
            ),
            #[cfg(not(any(target_family = "wasm", target_os = "android")))]
            row(
                "settings.storage.backup-label",
                "settings.storage.backup-help",
                Control::Custom(super::backup::preferences),
            ),
        ],
    )
}

fn privacy() -> SettingsPage {
    page(
        "privacy",
        "settings.page.privacy",
        "shield-keyhole",
        90,
        vec![
            row(
                "settings.privacy.offline-label",
                "settings.privacy.offline-help",
                Control::Key(SettingKey::PrivacyOfflineOnly),
            ),
            row(
                "settings.privacy.sources-label",
                "settings.privacy.sources-help",
                Control::Custom(info::sources),
            ),
            row(
                "settings.privacy.lrclib-label",
                "settings.privacy.lrclib-help",
                Control::Key(SettingKey::LyricsOnline),
            ),
            row(
                "settings.privacy.covers-label",
                "settings.privacy.covers-help",
                Control::Key(SettingKey::CoversOnline),
            ),
            row(
                "settings.privacy.art-label",
                "settings.privacy.art-help",
                Control::Key(SettingKey::ArtZerochanUser),
            ),
            row(
                "settings.privacy.translate-label",
                "settings.privacy.translate-help",
                Control::Key(SettingKey::LyricsTranslateService),
            ),
            row(
                "settings.privacy.relay-label",
                "settings.privacy.relay-help",
                Control::Custom(info::relay),
            ),
            row(
                "settings.privacy.assets-label",
                "settings.privacy.assets-help",
                Control::Custom(info::assets),
            ),
        ],
    )
}

fn shortcuts_page() -> SettingsPage {
    page(
        "shortcuts",
        "settings.page.shortcuts",
        "keyboard",
        100,
        vec![row(
            "settings.shortcuts.row-label",
            "settings.shortcuts.row-help",
            Control::Custom(shortcuts::view),
        )],
    )
}

fn about_page() -> SettingsPage {
    page(
        "about",
        "settings.page.about",
        "info-circle",
        110,
        vec![
            row("settings.about.version-label", "", Control::Custom(about::version)),
            row(
                "settings.about.licences-label",
                "settings.about.licences-help",
                Control::Custom(about::licences),
            ),
        ],
    )
}
