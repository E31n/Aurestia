//! Bringing saved queues back.

use au_contracts::engine::{ItemOrigin, QueueEntry, RepeatMode, ShuffleMode};
use au_contracts::error::CoreError;
use au_contracts::ids::{AlbumId, ArtistId, QueueId, TrackId};
use au_contracts::rt::BoxFut;

use super::{LoadedQueue, QueueRepo, QueueSlot};

impl QueueRepo {
    /// Every queue in switcher order, with its entries and where it stopped.
    pub fn load_all(&self) -> BoxFut<'static, Result<Vec<LoadedQueue>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db
                .read(|conn| {
                    let mut queues: Vec<LoadedQueue> = Vec::new();
                    let mut play_orders: Vec<Vec<(i64, u32)>> = Vec::new();
                    {
                        let mut stmt = conn.prepare(
                            "SELECT q.id, q.name, q.icon, q.sort, q.active, q.current_ordinal, q.position_ms, q.shuffle, q.shuffle_seed, q.repeat_mode, q.speed, q.updated_at, i.ordinal, i.play_order, i.track_id, i.origin, t.album_id, t.duration_ms, ta.artist_id, ts.rating, ts.last_played_at FROM queues q LEFT JOIN queue_items i ON i.queue_id = q.id LEFT JOIN tracks t ON t.id = i.track_id LEFT JOIN track_artists ta ON ta.track_id = i.track_id AND ta.position = 0 LEFT JOIN track_state ts ON ts.track_id = i.track_id ORDER BY q.sort, q.id, i.base_order, i.ordinal",
                        )?;
                        let mut rows = stmt.query([])?;
                        while let Some(row) = rows.next()? {
                            let id = QueueId(row.get::<_, i64>(0)?);
                            if queues.last().is_none_or(|queue| queue.id != id) {
                                queues.push(LoadedQueue {
                                    id,
                                    name: row.get(1)?,
                                    icon: row.get(2)?,
                                    sort: row.get(3)?,
                                    active: row.get(4)?,
                                    base: Vec::new(),
                                    play: Vec::new(),
                                    current: row.get(5)?,
                                    position_ms: row.get(6)?,
                                    shuffle: parse_shuffle(&row.get::<_, String>(7)?)?,
                                    seed: row.get::<_, i64>(8)? as u64,
                                    repeat: parse_repeat(&row.get::<_, String>(9)?)?,
                                    speed: row.get::<_, f64>(10)? as f32,
                                    updated_at: row.get(11)?,
                                });
                                play_orders.push(Vec::new());
                            }
                            let (Some(queue), Some(pairs)) = (queues.last_mut(), play_orders.last_mut())
                            else {
                                continue;
                            };
                            let Some(ordinal) = row.get::<_, Option<u32>>(12)? else {
                                continue;
                            };
                            let item = (
                                row.get::<_, Option<i64>>(13)?,
                                row.get::<_, Option<i64>>(14)?,
                                row.get::<_, Option<String>>(15)?,
                                row.get::<_, Option<u32>>(17)?,
                            );
                            let (Some(play_order), Some(track_id), Some(origin), Some(duration_ms)) = item
                            else {
                                continue;
                            };
                            queue.base.push(QueueSlot {
                                ordinal,
                                entry: QueueEntry {
                                    track: TrackId(track_id),
                                    album: row.get::<_, Option<i64>>(16)?.map(AlbumId),
                                    artist: row.get::<_, Option<i64>>(18)?.map(ArtistId),
                                    duration_ms,
                                    origin: parse_origin(&origin)?,
                                    rating: row.get::<_, Option<u8>>(19)?,
                                    last_played_at: row.get::<_, Option<i64>>(20)?,
                                },
                            });
                            pairs.push((play_order, ordinal));
                        }
                    }
                    for (queue, mut pairs) in queues.iter_mut().zip(play_orders) {
                        pairs.sort_unstable();
                        queue.play = pairs.into_iter().map(|(_, ordinal)| ordinal).collect();
                    }
                    Ok(queues)
                })
                .await
        })
    }
}

fn corrupted(message: &str) -> rusqlite::Error {
    rusqlite::Error::InvalidColumnType(0, message.to_owned(), rusqlite::types::Type::Text)
}

fn parse_shuffle(text: &str) -> rusqlite::Result<ShuffleMode> {
    match text {
        "off" => Ok(ShuffleMode::Off),
        "tracks" => Ok(ShuffleMode::Tracks),
        "albums" => Ok(ShuffleMode::Albums),
        "smart" => Ok(ShuffleMode::Smart),
        other => Err(corrupted(&format!("unknown shuffle mode: {other}"))),
    }
}

fn parse_repeat(text: &str) -> rusqlite::Result<RepeatMode> {
    match text {
        "off" => Ok(RepeatMode::Off),
        "all" => Ok(RepeatMode::All),
        "one" => Ok(RepeatMode::One),
        other => Err(corrupted(&format!("unknown repeat mode: {other}"))),
    }
}

fn parse_origin(text: &str) -> rusqlite::Result<ItemOrigin> {
    match text {
        "context" => Ok(ItemOrigin::Context),
        "userNext" => Ok(ItemOrigin::UserNext),
        "autoplay" => Ok(ItemOrigin::Autoplay),
        other => Err(corrupted(&format!("unknown queue entry origin: {other}"))),
    }
}
