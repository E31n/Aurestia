use std::sync::Arc;

use au_contracts::engine::{
    ConnectSlice, DownloadsSlice, HomeSlice, LibrarySlice, LyricsSlice, PlaybackSlice, QueueSlice, SettingsSlice,
    Slices, SoundSlice, SourcesSlice, SystemSlice, ThemeSlice, WidgetsSlice,
};
use tokio::sync::watch;

/// The write side of every slice the screen reads. A message from the engine publishes into one of these.
pub(crate) struct SliceSenders {
    pub(crate) playback: watch::Sender<Arc<PlaybackSlice>>,
    pub(crate) queue: watch::Sender<Arc<QueueSlice>>,
    pub(crate) library: watch::Sender<Arc<LibrarySlice>>,
    pub(crate) sources: watch::Sender<Arc<SourcesSlice>>,
    pub(crate) lyrics: watch::Sender<Arc<LyricsSlice>>,
    pub(crate) theme: watch::Sender<Arc<ThemeSlice>>,
    pub(crate) home: watch::Sender<Arc<HomeSlice>>,
    pub(crate) widgets: watch::Sender<Arc<WidgetsSlice>>,
    pub(crate) downloads: watch::Sender<Arc<DownloadsSlice>>,
    pub(crate) settings: watch::Sender<Arc<SettingsSlice>>,
    pub(crate) connect: watch::Sender<Arc<ConnectSlice>>,
    pub(crate) sound: watch::Sender<Arc<SoundSlice>>,
    pub(crate) system: watch::Sender<Arc<SystemSlice>>,
}

/// A screen starts with every slice holding its valid default, before a single message arrives.
pub(crate) fn channels() -> (SliceSenders, Slices) {
    let playback = watch::channel(Arc::new(PlaybackSlice::default()));
    let queue = watch::channel(Arc::new(QueueSlice::default()));
    let library = watch::channel(Arc::new(LibrarySlice::default()));
    let sources = watch::channel(Arc::new(SourcesSlice::default()));
    let lyrics = watch::channel(Arc::new(LyricsSlice::default()));
    let theme = watch::channel(Arc::new(ThemeSlice::default()));
    let home = watch::channel(Arc::new(HomeSlice::default()));
    let widgets = watch::channel(Arc::new(WidgetsSlice::default()));
    let downloads = watch::channel(Arc::new(DownloadsSlice::default()));
    let settings = watch::channel(Arc::new(SettingsSlice::default()));
    let connect = watch::channel(Arc::new(ConnectSlice::default()));
    let sound = watch::channel(Arc::new(SoundSlice::default()));
    let system = watch::channel(Arc::new(SystemSlice::default()));

    (
        SliceSenders {
            playback: playback.0,
            queue: queue.0,
            library: library.0,
            sources: sources.0,
            lyrics: lyrics.0,
            theme: theme.0,
            home: home.0,
            widgets: widgets.0,
            downloads: downloads.0,
            settings: settings.0,
            connect: connect.0,
            sound: sound.0,
            system: system.0,
        },
        Slices {
            playback: playback.1,
            queue: queue.1,
            library: library.1,
            sources: sources.1,
            lyrics: lyrics.1,
            theme: theme.1,
            home: home.1,
            widgets: widgets.1,
            downloads: downloads.1,
            settings: settings.1,
            connect: connect.1,
            sound: sound.1,
            system: system.1,
        },
    )
}
