use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use au_contracts::audio::PcmTap;
use au_contracts::engine::{EngineApi, Intent, Notice, Query, QueryResult, Slices, UiRequest};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::{BoxFut, Runtime};
use au_contracts::widget::WidgetFrame;
use tokio::sync::{oneshot, watch};

use crate::line::Line;
use crate::outbox::Outbox;
use crate::protocol::{self, Down, SEEK_PREFETCH, SliceKind, Up};
use crate::slices::{self, SliceSenders};
use crate::{Link, lock};

type Answer = Result<QueryResult, CoreError>;
type PendingQueries = Arc<Mutex<BTreeMap<u64, oneshot::Sender<Answer>>>>;

/// The stand-in a screen sees in place of the engine.
pub struct ScreenSide {
    rt: Arc<dyn Runtime>,
    tap: Option<Arc<dyn PcmTap>>,
    outbox: Arc<Outbox>,
    slices: Slices,
    senders: SliceSenders,
    frames: Mutex<BTreeMap<String, watch::Sender<Arc<WidgetFrame>>>>,
    queries: PendingQueries,
    notices: Arc<Line<Notice>>,
    requests: Arc<Line<UiRequest>>,
    clock_offset: AtomicU64,
    next_query: AtomicU64,
    seek: Mutex<SeekState>,
}

#[derive(Default)]
struct SeekState {
    numbers: VecDeque<u64>,
    requested: bool,
}

impl ScreenSide {
    pub fn new(link: Arc<dyn Link>, rt: Arc<dyn Runtime>, tap: Option<Arc<dyn PcmTap>>) -> Arc<Self> {
        let (senders, slices) = slices::channels();
        Arc::new(Self {
            rt,
            tap,
            outbox: Outbox::new(link),
            slices,
            senders,
            frames: Mutex::new(BTreeMap::new()),
            queries: Arc::new(Mutex::new(BTreeMap::new())),
            notices: Line::new(16),
            requests: Line::new(16),
            clock_offset: AtomicU64::new(0),
            next_query: AtomicU64::new(1),
            seek: Mutex::new(SeekState::default()),
        })
    }

    /// Handles one message from the engine. Malformed messages are logged and dropped.
    pub fn receive(&self, message: &[u8]) {
        // A decoder error can quote the contents of the message.
        let Ok(decoded) = protocol::decode::<Down>(message) else {
            tracing::error!(bytes = message.len(), "refusing a message that cannot be read");
            return;
        };

        match decoded {
            Down::Welcome { mono_ms, seek } => {
                let offset = mono_ms.wrapping_sub(self.rt.mono_ms());
                self.clock_offset.store(offset, Ordering::Relaxed);
                self.add_seek(seek);
            }
            Down::Seek { numbers } => self.add_seek(numbers),
            Down::Playback { seq, value } => {
                self.publish_slice(&self.senders.playback, value, SliceKind::Playback, seq);
            }
            Down::Queue { seq, value } => {
                self.publish_slice(&self.senders.queue, value, SliceKind::Queue, seq);
            }
            Down::Library { seq, value } => {
                self.publish_slice(&self.senders.library, value, SliceKind::Library, seq);
            }
            Down::Sources { seq, value } => {
                self.publish_slice(&self.senders.sources, value, SliceKind::Sources, seq);
            }
            Down::Lyrics { seq, value } => {
                self.publish_slice(&self.senders.lyrics, value, SliceKind::Lyrics, seq);
            }
            Down::Theme { seq, value } => {
                self.publish_slice(&self.senders.theme, value, SliceKind::Theme, seq);
            }
            Down::Home { seq, value } => {
                self.publish_slice(&self.senders.home, value, SliceKind::Home, seq);
            }
            Down::Widgets { seq, value } => {
                self.publish_slice(&self.senders.widgets, value, SliceKind::Widgets, seq);
            }
            Down::Downloads { seq, value } => {
                self.publish_slice(&self.senders.downloads, value, SliceKind::Downloads, seq);
            }
            Down::Settings { seq, value } => {
                self.publish_slice(&self.senders.settings, value, SliceKind::Settings, seq);
            }
            Down::Connect { seq, value } => {
                self.publish_slice(&self.senders.connect, value, SliceKind::Connect, seq);
            }
            Down::Sound { seq, value } => {
                self.publish_slice(&self.senders.sound, value, SliceKind::Sound, seq);
            }
            Down::System { seq, value } => {
                self.publish_slice(&self.senders.system, value, SliceKind::System, seq);
            }
            Down::Frame { instance, seq, frame } => self.take_frame(instance, seq, frame),
            Down::Answer { id, result } => {
                let waiting = {
                    let mut queries = lock(&self.queries);
                    queries.remove(&id)
                };
                if let Some(waiting) = waiting {
                    let _ = waiting.send(result);
                } else {
                    tracing::debug!(id = id, "answer for a query that is no longer waiting");
                }
            }
            Down::Notice(notice) => self.notices.push(notice),
            Down::Request(request) => self.requests.push(request),
        }
    }

    /// Shows a frame and asks for the next one, unless nobody looks at this tile any more.
    fn take_frame(&self, instance: String, seq: u64, frame: Arc<WidgetFrame>) {
        let watched = {
            let mut frames = lock(&self.frames);
            match frames.entry(instance.clone()) {
                Entry::Occupied(entry) if entry.get().receiver_count() == 0 => {
                    entry.remove();
                    false
                }
                Entry::Occupied(entry) => {
                    entry.get().send_if_modified(|current| {
                        let new = *current != frame;
                        *current = frame;
                        new
                    });
                    true
                }
                Entry::Vacant(_) => false,
            }
        };
        if watched {
            protocol::send(&self.outbox, &Up::FrameAck { instance, seq }, "frameAck");
        } else {
            protocol::send(&self.outbox, &Up::LeaveFrame { instance }, "leaveFrame");
        }
    }

    fn publish_slice<T: PartialEq>(&self, sender: &watch::Sender<Arc<T>>, value: Arc<T>, slice: SliceKind, seq: u64) {
        sender.send_if_modified(move |current| {
            if current.as_ref() == value.as_ref() {
                false
            } else {
                *current = value;
                true
            }
        });
        protocol::send(&self.outbox, &Up::SliceAck { slice, seq }, "sliceAck");
    }

    fn add_seek(&self, mut numbers: Vec<u64>) {
        numbers.sort_unstable();
        let low = {
            let mut seek = lock(&self.seek);
            seek.numbers.extend(numbers);
            seek.requested = false;
            seek.numbers.len() <= SEEK_PREFETCH
        };
        if low {
            self.ask_for_seek();
        }
    }

    fn ask_for_seek(&self) {
        let ask = {
            let mut seek = lock(&self.seek);
            if seek.requested {
                false
            } else {
                seek.requested = true;
                true
            }
        };
        if ask {
            protocol::send(&self.outbox, &Up::MoreSeek, "moreSeek");
        }
    }
}

impl EngineApi for ScreenSide {
    fn dispatch(&self, intent: Intent) {
        let kind = protocol::intent_kind(&intent);
        protocol::send(&self.outbox, &Up::Intent(intent), kind);
    }

    fn next_seek_sequence(&self) -> u64 {
        let (mut next, mut remaining) = {
            let mut seek = lock(&self.seek);
            let next = seek.numbers.pop_front();
            (next, seek.numbers.len())
        };
        if next.is_none() {
            self.ask_for_seek();
            let (value, left) = {
                let mut seek = lock(&self.seek);
                (seek.numbers.pop_front(), seek.numbers.len())
            };
            next = value;
            remaining = left;
        }
        let Some(value) = next else {
            tracing::debug!("no seek sequence block has arrived yet");
            return 0;
        };
        if remaining <= SEEK_PREFETCH {
            self.ask_for_seek();
        }
        value
    }

    fn slices(&self) -> &Slices {
        &self.slices
    }

    fn frame(&self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>> {
        let (receiver, first) = {
            let mut frames = lock(&self.frames);
            match frames.entry(instance.to_owned()) {
                Entry::Occupied(entry) => (entry.get().subscribe(), false),
                Entry::Vacant(entry) => {
                    let sender = watch::Sender::new(Arc::new(WidgetFrame::default()));
                    let receiver = sender.subscribe();
                    entry.insert(sender);
                    (receiver, true)
                }
            }
        };
        if first {
            protocol::send(
                &self.outbox,
                &Up::WatchFrame {
                    instance: instance.to_owned(),
                },
                "watchFrame",
            );
        }
        receiver
    }

    fn query(&self, query: Query) -> BoxFut<'static, Answer> {
        let id = self.next_query.fetch_add(1, Ordering::Relaxed);
        let (sender, answered) = oneshot::channel::<Answer>();
        {
            let mut queries = lock(&self.queries);
            queries.insert(id, sender);
        }
        if !protocol::send(&self.outbox, &Up::Query { id, query }, "query") {
            lock(&self.queries).remove(&id);
            return Box::pin(async { Err(CoreError::new(ErrorCode::InvalidInput, "cannot encode the query")) });
        }
        let waiting = Waiting {
            id,
            outbox: self.outbox.clone(),
            queries: self.queries.clone(),
        };
        Box::pin(async move {
            let _waiting = waiting;
            match answered.await {
                Ok(result) => result,
                Err(_) => Err(CoreError::new(ErrorCode::Internal, "the engine is gone")),
            }
        })
    }

    fn next_notice(&self) -> BoxFut<'static, Notice> {
        Box::pin(self.notices.clone().next())
    }

    fn next_request(&self) -> BoxFut<'static, UiRequest> {
        Box::pin(self.requests.clone().next())
    }

    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        self.tap.clone()
    }

    fn mono_ms(&self) -> u64 {
        self.rt
            .mono_ms()
            .wrapping_add(self.clock_offset.load(Ordering::Relaxed))
    }
}

/// Tells the engine when nobody waits for a query's answer any more.
struct Waiting {
    id: u64,
    outbox: Arc<Outbox>,
    queries: PendingQueries,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let removed = {
            let mut queries = lock(&self.queries);
            queries.remove(&self.id).is_some()
        };
        if removed {
            protocol::send(&self.outbox, &Up::Cancel { id: self.id }, "cancel");
        }
    }
}
