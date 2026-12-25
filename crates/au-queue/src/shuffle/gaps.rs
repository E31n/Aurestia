//! Keep the weighted order wherever possible. If an early choice leaves too many songs of
//! one artist at the end, schedule the groups by remaining length, keeping each group's draw.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::hash::Hash;

use au_contracts::engine::{QueueEntry, ShuffleRules};

// Searching the entire tail for each conflict would be quadratic on a single-artist list.
const LOOK_AHEAD: usize = 24;

pub(super) fn repair(items: &[QueueEntry], play: &mut [usize], rules: &ShuffleRules, pinned: bool) {
    let artist = |i: usize| items[i].artist;
    let album = |i: usize| items[i].album;
    let artist_gap = usize::from(rules.artist_gap);
    let album_gap = usize::from(rules.album_gap);
    let varied = artist_gap > 0 && space(play, artist, artist_gap, pinned);
    if album_gap == 0 {
        return;
    }
    if !varied {
        space(play, album, album_gap, pinned);
        return;
    }

    // An album may contain several artists. Only accept a second swap if it keeps both
    // artists clear of their neighbours. Artist spacing takes priority if the rules conflict.
    for at in 1..play.len() {
        if clear(play, at, at, album_gap, album) {
            continue;
        }
        for other in at + 1..play.len().min(at + LOOK_AHEAD + 1) {
            if clear(play, at, other, album_gap, album)
                && clear(play, other, at, album_gap, album)
                && (artist(play[at]) == artist(play[other])
                    || (clear(play, at, other, artist_gap, artist) && clear(play, other, at, artist_gap, artist)))
            {
                play.swap(at, other);
                break;
            }
        }
    }
}

fn clear<K: Eq>(play: &[usize], at: usize, from: usize, gap: usize, key: impl Fn(usize) -> Option<K>) -> bool {
    let Some(id) = key(play[from]) else {
        return true;
    };
    (at.saturating_sub(gap)..play.len().min(at + gap + 1))
        .all(|i| i == at || i == from || key(play[i]).as_ref() != Some(&id))
}

/// True if this gap constrains further swaps.
fn space<K: Eq + Hash>(
    play: &mut [usize],
    key: impl Fn(usize) -> Option<K>,
    gap: usize,
    pinned: bool,
) -> bool {
    let mut ids = HashMap::new();
    let mut groups: Vec<VecDeque<(usize, usize)>> = Vec::new();
    let mut ranks = Vec::with_capacity(play.len());
    for (rank, &song) in play.iter().enumerate() {
        let id = match key(song) {
            Some(k) => *ids.entry(k).or_insert(groups.len()),
            None => groups.len(),
        };
        if id == groups.len() {
            groups.push(VecDeque::new());
        }
        groups[id].push_back((rank, song));
        ranks.push(id);
    }
    if groups.len() <= 1 || groups.len() == play.len() {
        return false;
    }
    let most = groups.iter().map(VecDeque::len).max().unwrap_or(1);
    let tied = groups.iter().filter(|group| group.len() == most).count();
    // All but the final appearance of a most frequent artist need a complete interval.
    let distance = (play.len() - tied) / (most - 1);
    if distance > gap {
        let mut last = vec![None; groups.len()];
        for at in 0..play.len() {
            let stop = play.len().min(at + LOOK_AHEAD + 1);
            let fits = |&i: &usize| last[ranks[i]].is_none_or(|prev| at - prev > gap);
            let Some(other) = (at..stop).find(fits) else {
                schedule(play, groups, gap + 1, pinned, None);
                return true;
            };
            play.swap(at, other);
            ranks.swap(at, other);
            last[ranks[at]] = Some(at);
        }
    } else {
        schedule(play, groups, distance, pinned, Some((most, tied)));
    }
    true
}

fn schedule(
    play: &mut [usize],
    mut groups: Vec<VecDeque<(usize, usize)>>,
    distance: usize,
    pinned: bool,
    crowded: Option<(usize, usize)>,
) {
    // For an impossible gap, distribute the most frequent groups over the whole list.
    // Alternating floor and ceiling intervals avoids a run of leftovers at either end.
    let mut reserved = vec![None; play.len()];
    let mut ready = BinaryHeap::new();
    let mut waiting = VecDeque::new();
    // A pinned song from a smaller group leaves one fewer slot for the full intervals.
    let pin_separately = pinned && crowded.is_none_or(|(most, _)| groups[0].len() < most);
    let offset = usize::from(pin_separately);
    let mut column = 0;
    for (id, group) in groups.iter().enumerate() {
        if let Some((most, tied)) = crowded
            && group.len() == most
        {
            for round in 0..most {
                let span = play.len() - tied - offset;
                let start = (round as u64 * span as u64 / (most - 1) as u64) as usize;
                reserved[offset + start + column] = Some(id);
            }
            column += 1;
        } else if pin_separately && id == 0 {
            reserved[0] = Some(id);
        } else {
            ready.push((group.len(), Reverse(group[0].0), id));
        }
    }

    for (at, slot) in play.iter_mut().enumerate() {
        while waiting.front().is_some_and(|&(until, _)| until <= at) {
            if let Some((_, entry)) = waiting.pop_front() {
                ready.push(entry);
            }
        }
        let reserved = reserved[at];
        // A pinned song can itself make the requested spacing impossible. If no group is
        // ready, take the one that has waited longest.
        let next = reserved
            .or_else(|| ready.pop().map(|(_, _, id)| id))
            .or_else(|| waiting.pop_front().map(|(_, (_, _, id))| id));
        if let Some(id) = next {
            let group = &mut groups[id];
            if let Some((_, song)) = group.pop_front() {
                *slot = song;
            }
            if let Some(&(rank, _)) = group.front()
                && (reserved.is_none() || (pin_separately && at == 0))
            {
                waiting.push_back((at + distance, (group.len(), Reverse(rank), id)));
            }
        }
    }
}
