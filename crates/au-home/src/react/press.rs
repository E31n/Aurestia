//! Caller supplies monotonic milliseconds and the platform's double-click distance decision.

use au_contracts::home::{Point, Reaction, Trigger};

use super::pick;

const HOLD_MS: u64 = 500;
const DOUBLE_MS: u64 = 300;

struct Down {
    at: Point,
    hold_at: Option<u64>,
    double: Option<usize>,
    second: bool,
    tap: bool,
}

struct Pending {
    at: Point,
    until: u64,
    double: usize,
    tap: bool,
}

/// Pass each answer to Stage::fire. Schedule tick at deadline, even if the picture is still.
#[derive(Default)]
pub struct Press {
    down: Option<Down>,
    pending: Option<Pending>,
}

impl Press {
    /// A different target or a late second press can release a pending single tap.
    pub fn down(&mut self, list: &[Reaction], at: Point, now: u64, repeat: bool) -> Option<(Trigger, Point)> {
        let double = pick(list, Trigger::Double, Some(at));
        let first = self.pending.take();
        let second = repeat
            && first
                .as_ref()
                .is_some_and(|p| now <= p.until && Some(p.double) == double);
        self.down = Some(Down {
            at,
            hold_at: pick(list, Trigger::Hold, Some(at)).map(|_| now.saturating_add(HOLD_MS)),
            double,
            second,
            tap: pick(list, Trigger::Tap, Some(at)).is_some(),
        });
        first.filter(|p| p.tap && !second).map(|p| (Trigger::Tap, p.at))
    }

    pub fn up(&mut self, now: u64) -> Option<(Trigger, Point)> {
        let down = self.down.take()?;
        if down.hold_at.is_some_and(|deadline| now >= deadline) {
            return Some((Trigger::Hold, down.at));
        }
        if down.second {
            return Some((Trigger::Double, down.at));
        }
        if let Some(double) = down.double {
            self.pending = Some(Pending {
                at: down.at,
                until: now.saturating_add(DOUBLE_MS),
                double,
                tap: down.tap,
            });
            return None;
        }
        down.tap.then_some((Trigger::Tap, down.at))
    }

    pub fn deadline(&self) -> Option<u64> {
        self.down
            .as_ref()
            .and_then(|d| d.hold_at)
            .or_else(|| self.pending.as_ref().map(|p| p.until))
    }

    pub fn tick(&mut self, now: u64) -> Option<(Trigger, Point)> {
        if now < self.deadline()? {
            return None;
        }
        if let Some(down) = self.down.take() {
            return Some((Trigger::Hold, down.at));
        }
        self.pending.take().filter(|p| p.tap).map(|p| (Trigger::Tap, p.at))
    }

    /// Drag, pointer capture lost, or a platform long press handled separately.
    pub fn cancel(&mut self) {
        *self = Self::default();
    }
}
