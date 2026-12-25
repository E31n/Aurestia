//! Seeded shuffle. The base order stays intact, including entries skipped for this draw.

mod gaps;

use std::collections::HashMap;

use au_contracts::engine::{QueueEntry, ShuffleMode, ShuffleRules};
use au_contracts::ids::UnixMs;
use fastrand::Rng;

const WEEK: UnixMs = 7 * 24 * 60 * 60 * 1_000;

/// Indices into `items`, in listening order. Only smart shuffle applies recency and spacing.
pub fn order(items: &[QueueEntry], mode: ShuffleMode, rules: &ShuffleRules, now: UnixMs, seed: u64) -> Vec<usize> {
    order_from(items, mode, rules, now, seed, None)
}

/// Like [`order`], with an optional song already playing. It counts towards the gaps even when
/// the skip rules would have kept it out of the draw.
pub fn order_from(
    items: &[QueueEntry],
    mode: ShuffleMode,
    rules: &ShuffleRules,
    now: UnixMs,
    seed: u64,
    first: Option<usize>,
) -> Vec<usize> {
    if mode == ShuffleMode::Off {
        return (0..items.len()).collect();
    }
    let first = first.filter(|&i| i < items.len());
    let mut play: Vec<_> = (0..items.len()).filter(|&i| eligible(&items[i], rules)).collect();
    if play.is_empty() {
        play.extend(0..items.len());
    } else if let Some(i) = first
        && !eligible(&items[i], rules)
    {
        play.push(i);
    }

    let mut rng = Rng::with_seed(seed);
    if mode == ShuffleMode::Albums {
        return albums(items, play, first, &mut rng);
    }
    if mode == ShuffleMode::Smart {
        // Efraimidis-Spirakis: larger u^(1/w) goes first. The default penalty gives a recent
        // song one fifth of the usual weight. Even at full strength it still gets a turn.
        let penalty = 1.0 + 8.0 * f64::from(rules.recency_weight.clamp(0.0, 1.0));
        let mut keys = vec![0.0; items.len()];
        for &i in &play {
            let u = 1.0 - rng.f64();
            let recent = items[i]
                .last_played_at
                .is_some_and(|at| (0..WEEK).contains(&now.saturating_sub(at)));
            keys[i] = if recent { u.powf(penalty) } else { u };
        }
        play.sort_unstable_by(|&a, &b| keys[b].total_cmp(&keys[a]));
    } else {
        rng.shuffle(&mut play);
    }
    if let Some(first) = first
        && let Some(at) = play.iter().position(|&i| i == first)
    {
        play[..=at].rotate_right(1);
    }
    if mode == ShuffleMode::Smart {
        gaps::repair(items, &mut play, rules, first.is_some());
    }
    play
}

pub(crate) fn eligible(item: &QueueEntry, rules: &ShuffleRules) -> bool {
    item.duration_ms >= u32::from(rules.skip_under_s) * 1_000
        && (rules.skip_rating_at_most == 0 || item.rating.is_none_or(|r| r > rules.skip_rating_at_most))
}

fn albums(items: &[QueueEntry], play: Vec<usize>, first: Option<usize>, rng: &mut Rng) -> Vec<usize> {
    let mut known = HashMap::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut chosen = None;
    for i in play {
        let group = match items[i].album {
            Some(id) => *known.entry(id).or_insert(groups.len()),
            None => groups.len(),
        };
        if group == groups.len() {
            groups.push(Vec::new());
        }
        if Some(i) == first {
            chosen = Some(group);
        } else {
            groups[group].push(i);
        }
    }
    let mut result = Vec::from_iter(first);
    if let Some(group) = chosen {
        result.extend(groups.swap_remove(group));
    }
    rng.shuffle(&mut groups);
    result.extend(groups.into_iter().flatten());
    result
}
