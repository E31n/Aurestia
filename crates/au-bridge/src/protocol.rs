//! The messages, and how they become bytes.

use std::io::Cursor;
use std::sync::Arc;

use au_contracts::engine::{
    ConnectSlice, DownloadsSlice, HomeSlice, Intent, LibrarySlice, LyricsSlice, Notice, PlaybackSlice, Query,
    QueryResult, QueueSlice, SettingsSlice, SoundSlice, SourcesSlice, SystemSlice, ThemeSlice, UiRequest, WidgetsSlice,
};
use au_contracts::error::CoreError;
use au_contracts::platform::crossing;
use au_contracts::widget::WidgetFrame;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::outbox::Outbox;

/// Largest message accepted from the other side. A page of 500 songs is under 0.5 MiB; the largest documents and
/// pictures the contracts allow stay below this.
#[cfg(not(test))]
pub(crate) const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;

// Exercise both ends of the bridge without allocating multi-megabyte fixtures in unit tests.
#[cfg(test)]
pub(crate) const MAX_MESSAGE_BYTES: usize = 64 * 1024;

/// Deepest nesting accepted. Widget frames are limited to depth 12 and documents are shallow; anything deeper is
/// nonsense or an attack.
pub(crate) const MAX_DEPTH: usize = 64;

/// How many seek numbers may remain before the page asks for the next block.
pub(crate) const SEEK_PREFETCH: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SliceKind {
    Playback,
    Queue,
    Library,
    Sources,
    Lyrics,
    Theme,
    Home,
    Widgets,
    Downloads,
    Settings,
    Connect,
    Sound,
    System,
}

impl SliceKind {
    pub(crate) const COUNT: usize = 13;

    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Playback => 0,
            Self::Queue => 1,
            Self::Library => 2,
            Self::Sources => 3,
            Self::Lyrics => 4,
            Self::Theme => 5,
            Self::Home => 6,
            Self::Widgets => 7,
            Self::Downloads => 8,
            Self::Settings => 9,
            Self::Connect => 10,
            Self::Sound => 11,
            Self::System => 12,
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Playback => "slice.playback",
            Self::Queue => "slice.queue",
            Self::Library => "slice.library",
            Self::Sources => "slice.sources",
            Self::Lyrics => "slice.lyrics",
            Self::Theme => "slice.theme",
            Self::Home => "slice.home",
            Self::Widgets => "slice.widgets",
            Self::Downloads => "slice.downloads",
            Self::Settings => "slice.settings",
            Self::Connect => "slice.connect",
            Self::Sound => "slice.sound",
            Self::System => "slice.system",
        }
    }
}

/// Messages from a screen to the engine.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
#[allow(clippy::large_enum_variant)]
pub(crate) enum Up {
    Intent(Intent),
    Query {
        id: u64,
        query: Query,
    },
    Cancel {
        id: u64,
    },
    SliceAck {
        slice: SliceKind,
        seq: u64,
    },
    FrameAck {
        instance: String,
        seq: u64,
    },
    WatchFrame {
        instance: String,
    },
    /// Nobody looks at this tile any more.
    LeaveFrame {
        instance: String,
    },
    MoreSeek,
}

/// Messages from the engine to a screen.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
#[allow(clippy::large_enum_variant)]
pub(crate) enum Down {
    /// The first message: the engine's clock and a block of seek numbers reserved for this screen.
    Welcome {
        mono_ms: u64,
        seek: Vec<u64>,
    },
    Seek {
        numbers: Vec<u64>,
    },
    Playback {
        seq: u64,
        value: Arc<PlaybackSlice>,
    },
    Queue {
        seq: u64,
        value: Arc<QueueSlice>,
    },
    Library {
        seq: u64,
        value: Arc<LibrarySlice>,
    },
    Sources {
        seq: u64,
        value: Arc<SourcesSlice>,
    },
    Lyrics {
        seq: u64,
        value: Arc<LyricsSlice>,
    },
    Theme {
        seq: u64,
        value: Arc<ThemeSlice>,
    },
    Home {
        seq: u64,
        value: Arc<HomeSlice>,
    },
    Widgets {
        seq: u64,
        value: Arc<WidgetsSlice>,
    },
    Downloads {
        seq: u64,
        value: Arc<DownloadsSlice>,
    },
    Settings {
        seq: u64,
        value: Arc<SettingsSlice>,
    },
    Connect {
        seq: u64,
        value: Arc<ConnectSlice>,
    },
    Sound {
        seq: u64,
        value: Arc<SoundSlice>,
    },
    System {
        seq: u64,
        value: Arc<SystemSlice>,
    },
    Frame {
        instance: String,
        seq: u64,
        frame: Arc<WidgetFrame>,
    },
    Answer {
        id: u64,
        result: Result<QueryResult, CoreError>,
    },
    Notice(Notice),
    Request(UiRequest),
}

pub(crate) fn intent_kind(intent: &Intent) -> &'static str {
    match intent {
        Intent::Playback(_) => "intent.playback",
        Intent::Queue(_) => "intent.queue",
        Intent::Library(_) => "intent.library",
        Intent::Playlist(_) => "intent.playlist",
        Intent::Source(_) => "intent.source",
        Intent::Lyrics(_) => "intent.lyrics",
        Intent::Theme(_) => "intent.theme",
        Intent::Home(_) => "intent.home",
        Intent::Widget(_) => "intent.widget",
        Intent::Download(_) => "intent.download",
        Intent::Settings(_) => "intent.settings",
        Intent::Sound(_) => "intent.sound",
        Intent::Connect(_) => "intent.connect",
        _ => "intent.other",
    }
}

fn check_len(len: usize) -> Result<(), String> {
    if len > MAX_MESSAGE_BYTES {
        return Err(format!("a message of {len} bytes is too large"));
    }
    Ok(())
}

pub(crate) fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>, String> {
    let bytes = crossing(|| rmp_serde::to_vec_named(message)).map_err(|error| error.to_string())?;
    check_len(bytes.len())?;
    Ok(bytes)
}

pub(crate) fn decode<T: DeserializeOwned>(message: &[u8]) -> Result<T, String> {
    check_len(message.len())?;
    let mut deserializer = rmp_serde::Deserializer::new(Cursor::new(message));
    deserializer.set_max_depth(MAX_DEPTH);
    let decoded = T::deserialize(&mut deserializer).map_err(|error| error.to_string())?;
    // One byte can be a whole message. With more behind it, it was none.
    if deserializer.position() != message.len() as u64 {
        return Err("there is more behind the message".to_owned());
    }
    Ok(decoded)
}

/// Writes a message and logs only what kind it was and how long it was. Never a message or an intent as `Debug`,
/// because both can hold passwords, private text or settings.
pub(crate) fn send<T: Serialize>(outbox: &Outbox, message: &T, kind: &'static str) -> bool {
    match encode(message) {
        Ok(bytes) => {
            tracing::trace!(kind = kind, bytes = bytes.len(), "sending a message");
            outbox.send(bytes);
            true
        }
        Err(_) => {
            tracing::error!(kind = kind, "could not write a message");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EngineSide, Link, ScreenSide, lock};
    use au_contracts::engine::EngineApi;
    use au_contracts::error::ErrorCode;
    use au_testkit::{FakeEngine, FakeRuntime};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Wire(Mutex<Vec<Vec<u8>>>);

    impl Link for Wire {
        fn send(&self, message: Vec<u8>) {
            lock(&self.0).push(message);
        }
    }

    impl Wire {
        fn deliver(&self, mut receive: impl FnMut(&[u8])) {
            let messages = std::mem::take(&mut *lock(&self.0));
            for message in messages {
                receive(&message);
            }
        }
    }

    #[test]
    fn oversized_queries_and_answers_finish_with_an_error() {
        let rt = FakeRuntime::new();
        let fake = FakeEngine::new();
        let up = Arc::new(Wire::default());
        let down = Arc::new(Wire::default());
        let screen = ScreenSide::new(up.clone(), rt.clone(), None);
        let engine = EngineSide::new(fake.clone(), down.clone(), rt.clone());

        let huge = Query::Search {
            text: "x".repeat(MAX_MESSAGE_BYTES),
            limit: 1,
        };
        assert_eq!(
            rt.block_on(screen.query(huge)).unwrap_err().code,
            ErrorCode::InvalidInput
        );
        assert!(lock(&up.0).is_empty());

        let query = Query::Blob { path: "cover".into() };
        fake.answer(query.clone(), QueryResult::Bytes(vec![0; MAX_MESSAGE_BYTES]));
        let answer = screen.query(query);
        up.deliver(|bytes| engine.receive(bytes));
        rt.run_until_idle();
        down.deliver(|bytes| screen.receive(bytes));
        assert_eq!(rt.block_on(answer).unwrap_err().code, ErrorCode::Internal);
    }

    #[test]
    fn an_oversized_slice_does_not_block_the_next_update() {
        let rt = FakeRuntime::new();
        let fake = FakeEngine::new();
        let down = Arc::new(Wire::default());
        let screen = ScreenSide::new(Arc::new(Wire::default()), rt.clone(), None);
        fake.set_sources(SourcesSlice {
            plugin_folder: Some("x".repeat(MAX_MESSAGE_BYTES)),
            ..SourcesSlice::default()
        });
        let _engine = EngineSide::new(fake.clone(), down.clone(), rt.clone());
        rt.run_until_idle();
        fake.set_sources(SourcesSlice {
            plugin_folder: Some("plugins".into()),
            ..SourcesSlice::default()
        });
        rt.run_until_idle();
        down.deliver(|bytes| screen.receive(bytes));
        assert_eq!(
            screen.slices().sources.borrow().plugin_folder.as_deref(),
            Some("plugins")
        );
    }

    #[test]
    fn a_message_longer_than_the_limit_is_refused_before_it_is_read() {
        assert!(check_len(MAX_MESSAGE_BYTES + 1).is_err());
        assert!(check_len(MAX_MESSAGE_BYTES).is_ok());
    }
}
