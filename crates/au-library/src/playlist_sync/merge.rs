//! Pure three-way merge. An item key identifies a song, its occurrence identifies a place.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merge<T> {
    pub items: Vec<T>,
    pub conflicts: Vec<Conflict>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    Order,
}

type Place<'a, T> = (&'a T, usize);

fn number<T: Ord>(items: &[T]) -> Vec<Place<'_, T>> {
    let mut counts = BTreeMap::new();
    items
        .iter()
        .map(|item| {
            let count = counts.entry(item).or_default();
            *count += 1;
            (item, *count)
        })
        .collect()
}

/// The nth copy on each side denotes the same occurrence. A removal beats a
/// move, and equal additions agree. When both reorder the surviving originals
/// differently, return a local-order preview and let the caller ask the user.
pub fn merge<T: Clone + Ord>(base: &[T], mine: &[T], theirs: &[T]) -> Merge<T> {
    let base = number(base);
    let mut mine = number(mine);
    let mut theirs = number(theirs);
    let original: BTreeSet<_> = base.iter().copied().collect();
    let here: BTreeSet<_> = mine.iter().copied().collect();
    let there: BTreeSet<_> = theirs.iter().copied().collect();
    mine.retain(|p| !original.contains(p) || there.contains(p));
    theirs.retain(|p| !original.contains(p) || here.contains(p));

    let survivors: Vec<_> = base
        .into_iter()
        .filter(|p| here.contains(p) && there.contains(p))
        .collect();
    let local: Vec<_> = mine.iter().copied().filter(|p| original.contains(p)).collect();
    let remote: Vec<_> = theirs.iter().copied().filter(|p| original.contains(p)).collect();
    let mut conflicts = Vec::new();
    if local != remote && local != survivors && remote != survivors {
        conflicts.push(Conflict::Order);
    }
    if local == survivors && remote != survivors {
        std::mem::swap(&mut mine, &mut theirs);
    }

    // Weave the other side's additions in before their next surviving neighbour.
    // Appends have no such neighbour, even if the former last song moved.
    let chosen: BTreeSet<_> = mine.iter().copied().collect();
    let mut before = BTreeMap::new();
    let mut pending = Vec::new();
    for place in theirs {
        if !chosen.contains(&place) {
            pending.push(place.0.clone());
        } else if !pending.is_empty() {
            before.insert(place, std::mem::take(&mut pending));
        }
    }
    let mut items = Vec::with_capacity(mine.len());
    for place in mine {
        if let Some(additions) = before.remove(&place) {
            items.extend(additions);
        }
        items.push(place.0.clone());
    }
    items.extend(pending);
    Merge { items, conflicts }
}
