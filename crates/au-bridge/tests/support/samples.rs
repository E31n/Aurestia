#![cfg(test)]

use std::collections::BTreeMap;

use au_contracts::engine::{
    ConnectSlice, DownloadsSlice, HomeSlice, Intent, LibrarySlice, LoginService, LoginState, LoginStatus, LyricsSlice,
    Notice, NoticeLevel, PlaybackIntent, PlaybackSlice, PlayStatus, QueueSlice, RepeatMode, SettingsSlice, ShuffleMode,
    Slices, SoundSlice, SourceState, SourceStatus, SourcesSlice, SystemSlice, SystemWarning, ThemeSlice, UiRequest,
    WidgetsSlice,
};
use au_contracts::ids::{EqProfileId, QueueId, SourceId, TrackId};
use au_contracts::json::Problem;
use au_contracts::platform::Private;
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_contracts::widget::{Block, Node, WidgetFrame};
use au_testkit::FakeEngine;

pub(crate) struct SampleSlices {
    playback: PlaybackSlice,
    queue: QueueSlice,
    library: LibrarySlice,
    sources: SourcesSlice,
    lyrics: LyricsSlice,
    theme: ThemeSlice,
    home: HomeSlice,
    widgets: WidgetsSlice,
    downloads: DownloadsSlice,
    settings: SettingsSlice,
    connect: ConnectSlice,
    sound: SoundSlice,
    system: SystemSlice,
}

pub(crate) fn sample_slices() -> SampleSlices {
    SampleSlices {
        playback: PlaybackSlice {
            status: PlayStatus::Playing,
            play: 4,
            position_ms: 1_500,
            at_mono_ms: 7_000,
            seek_sequence: 3,
            duration_ms: 240_000,
            stop_after_current: true,
            ..PlaybackSlice::default()
        },
        queue: QueueSlice {
            active: QueueId(2),
            count: 12,
            after_current_ms: 34_000,
            shuffle: ShuffleMode::Albums,
            repeat: RepeatMode::One,
            revision: 9,
            ..QueueSlice::default()
        },
        library: LibrarySlice {
            tracks: 5,
            albums: 2,
            artists: 1,
            total_ms: 12_345,
            analysed: 3,
            revision: 8,
        },
        sources: SourcesSlice {
            sources: vec![SourceStatus {
                config: sample_config(),
                state: SourceState::Syncing {
                    done: 3,
                    total: Some(10),
                },
                tracks: 8,
                last_sync_at: Some(1_767_225_600_000),
                capabilities: Capabilities::INDEXABLE | Capabilities::LIKES,
            }],
        },
        lyrics: LyricsSlice {
            track: Some(TrackId(3)),
            offset_ms: 250,
            ..LyricsSlice::default()
        },
        theme: ThemeSlice {
            contrast: 40,
            reduce_motion: true,
            ..ThemeSlice::default()
        },
        home: HomeSlice {
            can_undo: true,
            copy_on_edit: true,
            ..HomeSlice::default()
        },
        widgets: WidgetsSlice {
            problems: BTreeMap::from([(
                "clock".to_owned(),
                vec![Problem {
                    path: "tile".to_owned(),
                    message: "broken".to_owned(),
                }],
            )]),
            ..WidgetsSlice::default()
        },
        downloads: DownloadsSlice {
            used_bytes: 42,
            cache_bytes: 100,
            cache_limit: 1_000,
            free_bytes: Some(500),
            paused: true,
            ..DownloadsSlice::default()
        },
        settings: SettingsSlice {
            values: Default::default(),
            logins: vec![LoginStatus {
                service: LoginService::LastFm,
                state: LoginState::On {
                    name: "me".to_owned(),
                },
            }],
        },
        connect: ConnectSlice {
            controlling: Some("laptop".to_owned()),
            ..ConnectSlice::default()
        },
        sound: SoundSlice {
            active_eq: Some(EqProfileId(7)),
            ..SoundSlice::default()
        },
        system: SystemSlice {
            version: "0.1.0".to_owned(),
            warnings: vec![SystemWarning::StorageMayBeCleared],
            ..SystemSlice::default()
        },
    }
}

impl SampleSlices {
    pub(crate) fn set(&self, fake: &FakeEngine) {
        fake.set_playback(self.playback.clone());
        fake.set_queue(self.queue.clone());
        fake.set_library(self.library);
        fake.set_sources(self.sources.clone());
        fake.set_lyrics(self.lyrics.clone());
        fake.set_theme(self.theme.clone());
        fake.set_home(self.home.clone());
        fake.set_widgets(self.widgets.clone());
        fake.set_downloads(self.downloads.clone());
        fake.set_settings(self.settings.clone());
        fake.set_connect(self.connect.clone());
        fake.set_sound(self.sound.clone());
        fake.set_system(self.system.clone());
    }

    pub(crate) fn assert_visible(&self, slices: &Slices) {
        assert_eq!(&**slices.playback.borrow(), &self.playback);
        assert_eq!(&**slices.queue.borrow(), &self.queue);
        assert_eq!(&**slices.library.borrow(), &self.library);
        assert_eq!(&**slices.sources.borrow(), &self.sources);
        assert_eq!(&**slices.lyrics.borrow(), &self.lyrics);
        assert_eq!(&**slices.theme.borrow(), &self.theme);
        assert_eq!(&**slices.home.borrow(), &self.home);
        assert_eq!(&**slices.widgets.borrow(), &self.widgets);
        assert_eq!(&**slices.downloads.borrow(), &self.downloads);
        assert_eq!(&**slices.settings.borrow(), &self.settings);
        assert_eq!(&**slices.connect.borrow(), &self.connect);
        assert_eq!(&**slices.sound.borrow(), &self.sound);
        assert_eq!(&**slices.system.borrow(), &self.system);
    }
}

pub(crate) fn sample_config() -> SourceConfig {
    SourceConfig {
        id: SourceId(1),
        kind: SourceKind::Subsonic,
        name: "Home".to_owned(),
        enabled: true,
        priority: 2,
        base_url: Some("https://music.example".to_owned()),
        username: Some("me".to_owned()),
        options: Default::default(),
    }
}

pub(crate) fn sample_frame(revision: u64, size: f32) -> WidgetFrame {
    WidgetFrame {
        root: Node {
            block: Block::Emblem { size },
            ..Node::default()
        },
        revision,
    }
}

pub(crate) fn sample_notice(key: &str) -> Notice {
    Notice {
        level: NoticeLevel::Success,
        key: key.to_owned(),
        args: BTreeMap::from([("name".to_owned(), "Aurestia".to_owned())]),
        action: Some(Intent::Playback(PlaybackIntent::Play)),
    }
}

pub(crate) fn sample_request() -> UiRequest {
    UiRequest::Browse {
        url: Private::new("https://example.com/private?token=abc"),
        ask: true,
    }
}
