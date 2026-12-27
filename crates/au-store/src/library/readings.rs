//! Refresh every version so changing the preferred source cannot revive a
//! reading produced by the previous dictionary.
use std::collections::BTreeSet;
use std::sync::Arc;

use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::library::Readings;

use super::{BATCH, LibraryRepo, renew};
use crate::search::SearchRepo;

impl LibraryRepo {
    pub async fn refresh_readings(&self, reader: Arc<dyn Readings>, search: &SearchRepo) -> Result<(), CoreError> {
        let mut after = 0_i64;
        loop {
            let reader = reader.clone();
            let (last, batch) =
                self.db
                    .read(move |conn| {
                        let mut versions = conn.prepare_cached(
                    "SELECT id, track_id, title, meta_json FROM track_versions WHERE id > ?1 ORDER BY id LIMIT ?2")?;
                        let mut rows = versions.query((after, BATCH as i64))?;
                        let mut updates = Vec::new();
                        let mut last = after;
                        while let Some(row) = rows.next()? {
                            last = row.get(0)?;
                            let track: i64 = row.get(1)?;
                            let title: String = row.get(2)?;
                            let old: String = row.get(3)?;
                            let mut meta = renew::parse_meta(&old)?;
                            let reading = std::iter::once(title.as_str())
                                .chain(meta.artists.iter().map(|a| a.name.as_str()))
                                .map(|text| reader.for_search(text).trim().to_owned())
                                .filter(|text| !text.is_empty())
                                .collect::<Vec<_>>()
                                .join(" ");
                            if meta.reading != reading {
                                meta.reading = reading;
                                updates.push((last, track, title, old, renew::encode_meta(&meta)?));
                            }
                        }
                        Ok((last, updates))
                    })
                    .await?;
            if last == after {
                break;
            }
            after = last;
            if batch.is_empty() {
                continue;
            }
            let updated = self
                .db
                .write("refresh readings", move |tx| {
                    let mut tracks = BTreeSet::new();
                    // Leave a concurrently rescanned version alone.
                    let mut save = tx.prepare_cached(
                        "UPDATE track_versions SET meta_json=?1
                    WHERE id=?2 AND track_id=?3 AND title=?4 AND meta_json=?5",
                    )?;
                    for (id, track, title, old, new) in batch {
                        if save.execute((new, id, track, title, old))? != 0 {
                            tracks.insert(TrackId(track));
                        }
                    }
                    for track in &tracks {
                        renew::renew(tx, track.0)?;
                    }
                    Ok(tracks.into_iter().collect())
                })
                .await?;
            search.reindex(updated).await?;
        }
        Ok(())
    }
}
