//! What has to be true, whatever has happened.

use std::collections::BTreeSet;

use au_contracts::engine::{EngineApi, PlayStatus, Query, QueryResult, QueuePage, RepeatMode};
use au_contracts::ids::TrackId;
use au_contracts::rt::Runtime;
use au_engine::spine::Event;

use super::Chaos;

impl Chaos {
    /// At every moment.
    pub fn look(&mut self) {
        let warnings = self.world.engine.slices().system.borrow().warnings.len();
        self.must(warnings == 0, "a part broke. What it said is further up");
        for event in self.world.events() {
            self.hear(event);
        }
        let (now, mono_ms) = (self.world.now(), self.world.rt.mono_ms());
        self.must(now.play >= self.before.play, "an old play is back");
        self.before.play = now.play;

        let is_free = matches!(now.status, PlayStatus::Idle | PlayStatus::Failed) || mono_ms < self.before.moved_until;
        let time = (!is_free).then(|| (now.play, now.position_at(mono_ms)));
        if let (Some((old, was)), Some((play, is))) = (self.before.time, time)
            && old == play
        {
            self.must(is >= was, "the time goes back");
        }
        self.before.time = time;
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::PlayStarted { play, .. } => {
                self.must(self.before.open.is_none(), "it begins before the last one has ended");
                self.must(play > self.before.newest, "two plays have the same number");
                self.before.open = Some(play);
                self.before.newest = play;
                self.before.began += 1;
            }
            Event::PlayEnded { play, .. } => {
                self.must(self.before.open == Some(play), "it ends without having begun, or twice");
                self.before.open = None;
            }
            _ => {}
        }
    }

    /// When everybody knows everything.
    pub fn compare(&mut self) {
        self.calm_down();
        self.look();
        let (now, queue) = (self.world.now(), self.world.queue());
        let shown = now.track.as_ref().map(|track| track.id);
        match self.world.audio.sounds() {
            None => self.must(now.status != PlayStatus::Playing, "the screen says that it plays"),
            Some(sound) => {
                let status = if sound.dry {
                    PlayStatus::Buffering
                } else {
                    PlayStatus::Playing
                };
                let fits = now.status == status && shown == Some(sound.song);
                self.must(fits, "the screen does not show what sounds");
            }
        }
        let current = queue.current.as_ref().map(|item| item.track);
        self.must(shown == current, "the slices show two songs");
        let known = shown.and_then(|song| self.world.shelf.get(song));
        self.must(now.track == known, "the screen shows something old about the song");

        let page = self.page();
        let place = queue.place.map(|place| place as usize);
        let behind = &page.items[place.map_or(0, |place| place + 1)..];
        let is_same = page.revision == queue.revision
            && page.total == queue.count
            && place.and_then(|place| page.items.get(place)) == queue.current.as_ref()
            && behind.iter().take(50).eq(&queue.next);
        self.must(is_same, "the pages show another queue than the slice");
        self.must(queue.revision >= self.before.revision, "the revision goes back");
        self.before.revision = queue.revision;

        let names: BTreeSet<u32> = page.items.iter().map(|item| item.ordinal).collect();
        self.must(names.len() == page.items.len(), "two entries have the same name");
        for item in &page.items {
            let first = *self.before.names.entry(item.ordinal).or_insert(item.track);
            self.must(first == item.track, "a name means another song than before");
        }

        if let Some(next) = self.world.audio.follows() {
            let can_follow = match queue.repeat {
                RepeatMode::One => current == Some(next),
                RepeatMode::All => page.items.iter().any(|item| item.track == next),
                _ => behind.iter().any(|item| item.track == next),
            };
            self.must(can_follow, "a song was prepared that does not follow");
        }
    }

    fn page(&self) -> QueuePage {
        let query = Query::Queue {
            queue: None,
            offset: 0,
            limit: 500,
        };
        match self.world.rt.block_on(self.world.engine.query(query)) {
            Ok(QueryResult::Queue(page)) => page,
            other => panic!("{other:?}"),
        }
    }
}
