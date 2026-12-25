//! A switch changes which queue plays without rebuilding any of them.
#![cfg(test)]

use std::time::{Duration, Instant};

use au_contracts::engine::{ItemOrigin, QueueEntry, QueueSummary, RepeatMode, ShuffleMode};
use au_contracts::error::ErrorCode;
use au_contracts::ids::{QueueId, TrackId};
use au_queue::contexts::Contexts;
use au_queue::order::Queue;

fn summary(id: i64) -> QueueSummary {
    QueueSummary {
        id: QueueId(id),
        name: format!("List {id}"),
        icon: "music".into(),
        count: 0,
        current_title: None,
        position_ms: 0,
        speed: 1.0,
    }
}

#[test]
fn delete_active_switches_first() {
    let mut queues = Contexts::new(summary(3), "album");
    queues.create(summary(4), "gym").unwrap();
    queues.create(summary(7), "work").unwrap();
    queues.rename(QueueId(3), "Home".into()).unwrap();
    queues.switch(QueueId(4)).unwrap();
    assert_eq!(queues.replacement(QueueId(4)).unwrap(), QueueId(7));
    queues.delete(QueueId(4)).unwrap();
    assert_eq!(queues.active(), QueueId(7));
    assert_eq!(queues.list().next().unwrap().name, "Home");
    assert_eq!(queues.switch(QueueId(4)).unwrap_err().code, ErrorCode::NotFound);
    queues.delete(QueueId(3)).unwrap();
    assert_eq!(queues.delete(QueueId(7)).unwrap_err().code, ErrorCode::Conflict);
    assert_eq!(*queues.get(queues.active()).unwrap(), "work");
}

#[test]
fn twenty_queues_of_5000() {
    let make = |id| {
        let entries = (0..5_000)
            .map(|index| QueueEntry {
                track: TrackId(id * 5_000 + index),
                artist: None,
                album: None,
                duration_ms: 180_000,
                origin: ItemOrigin::Context,
                rating: None,
                last_played_at: None,
            })
            .collect();
        Queue::new(entries, 123, ShuffleMode::Tracks, RepeatMode::All, 7)
    };
    let mut queues = Contexts::new(summary(1), make(1));
    for id in 2..=20 {
        queues.create(summary(id), make(id)).unwrap();
    }
    let started = Instant::now();
    queues.switch(QueueId(1)).unwrap();
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_millis(50), "switch took {elapsed:?}");
    let active = queues.get(queues.active()).unwrap();
    assert_eq!(active.current().unwrap().entry.track, TrackId(5_123));
    assert_eq!(active.in_play_order().len(), 5_000);
    assert_eq!(queues.list().count(), 20);
}
