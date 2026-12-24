//! What is true right now, for the screens and for the other modules.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use au_contracts::engine::{
    ConnectSlice, DownloadsSlice, HomeSlice, LibrarySlice, LyricsSlice, PlaybackSlice, QueueSlice, SettingsSlice,
    Slices, SoundSlice, SourcesSlice, SystemSlice, ThemeSlice, WidgetsSlice,
};
use au_contracts::widget::WidgetFrame;
use tokio::sync::watch;

use super::lock;

/// Keeps the newest value of one slice. Nobody is woken by a change that leaves it as it was.
#[derive(Default)]
pub struct Publisher<T>(watch::Sender<Arc<T>>);

impl<T: Clone + PartialEq> Publisher<T> {
    pub fn get(&self) -> Arc<T> {
        self.0.borrow().clone()
    }

    pub fn set(&self, next: T) {
        self.replace(|_| next);
    }

    /// Changes some of it and keeps the rest, which may belong to another module: nobody comes in between. `change`
    /// must not look at the same slice again, it would wait for itself.
    pub fn update(&self, change: impl FnOnce(&mut T)) {
        self.replace(|now| {
            let mut next = now.clone();
            change(&mut next);
            next
        });
    }

    fn replace(&self, next: impl FnOnce(&T) -> T) {
        self.0.send_if_modified(|now| {
            let next = next(now);
            let differs = next != **now;
            if differs {
                *now = Arc::new(next);
            }
            differs
        });
    }

    pub fn watch(&self) -> watch::Receiver<Arc<T>> {
        self.0.subscribe()
    }
}

macro_rules! publishers {
    ($($slice:ident: $type:ident,)+) => {
        /// One publisher for each field of [`Slices`].
        #[derive(Default)]
        pub struct Publishers {
            $(pub $slice: Publisher<$type>,)+
        }

        impl Publishers {
            /// All of them, as a screen gets them.
            pub fn watch(&self) -> Slices {
                Slices {
                    $($slice: self.$slice.watch(),)+
                }
            }
        }
    };
}

publishers! {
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

/// What every tile shows. Each has its own watchers, so only the one that changed is drawn again.
#[derive(Default)]
pub struct Frames(Mutex<BTreeMap<String, watch::Sender<Arc<WidgetFrame>>>>);

impl Frames {
    /// An empty frame as long as nothing was drawn. Mounts nothing.
    pub fn watch(&self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>> {
        let mut frames = lock(&self.0);
        // Forgets the tiles that were only looked at.
        frames.retain(|_, frame| frame.receiver_count() > 0 || frame.borrow().revision > 0);
        frames.entry(instance.into()).or_default().subscribe()
    }

    /// Wakes nobody when the revision is the one that is there already.
    pub fn set(&self, instance: &str, frame: WidgetFrame) {
        let mut frames = lock(&self.0);
        frames.entry(instance.into()).or_default().send_if_modified(|now| {
            let differs = now.revision != frame.revision;
            if differs {
                *now = Arc::new(frame);
            }
            differs
        });
    }

    /// The tile is gone from the lobby. Whoever still looks at it sees an empty frame.
    pub fn remove(&self, instance: &str) {
        self.set(instance, WidgetFrame::default());
    }
}
