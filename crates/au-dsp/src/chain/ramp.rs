//! Linear parameter ramp shared by the in-place stages.

#[derive(Clone, Copy, Debug)]
pub(crate) struct Ramp {
    current: f32,
    target: f32,
    step: f32,
    remaining: u32,
}

impl Ramp {
    pub(crate) fn new(value: f32) -> Self {
        Self {
            current: value,
            target: value,
            step: 0.0,
            remaining: 0,
        }
    }

    pub(crate) fn set_target(&mut self, target: f32, frames: u32, snap: bool) {
        if snap || target == self.current {
            self.current = target;
            self.target = target;
            self.step = 0.0;
            self.remaining = 0;
            return;
        }
        self.target = target;
        self.remaining = frames.max(1);
        self.step = (target - self.current) / self.remaining as f32;
    }

    pub(crate) fn snap_to_target(&mut self) {
        self.current = self.target;
        self.step = 0.0;
        self.remaining = 0;
    }

    pub(crate) fn advance(&mut self) -> f32 {
        if self.remaining > 0 {
            self.remaining -= 1;
            if self.remaining == 0 {
                self.current = self.target;
            } else {
                self.current += self.step;
            }
        }
        self.current
    }

    pub(crate) fn current(&self) -> f32 {
        self.current
    }

    pub(crate) fn is_settled(&self) -> bool {
        self.remaining == 0
    }
}
