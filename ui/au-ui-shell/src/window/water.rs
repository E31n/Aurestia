//! The surface of the liquid in the logo: a row of springs that pull at each other, so a push runs along it as a wave.

const COLUMNS: usize = 48;
/// How strongly neighbours pull at each other: how fast a wave runs.
const PULL: f32 = 900.0;
/// How strongly it wants to be flat again.
const LEVEL: f32 = 34.0;
const DAMPING: f32 = 2.6;
/// Longer steps than this would make the springs unstable.
const STEP: f32 = 1.0 / 120.0;
/// In parts of the logo: no push throws the liquid further.
const HIGHEST: f32 = 0.09;
/// How wide the pointer pushes, in columns.
const REACH: f32 = 3.0;

/// Lengths are parts of the logo's side. Up is negative, as on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    heights: [f32; COLUMNS],
    speeds: [f32; COLUMNS],
}

impl Default for Water {
    fn default() -> Self {
        Self {
            heights: [0.0; COLUMNS],
            speeds: [0.0; COLUMNS],
        }
    }
}

impl Water {
    /// Something moves the surface at `x` with this speed.
    pub fn push(&mut self, x: f32, speed: f32) {
        let at = x * (COLUMNS - 1) as f32;
        for (i, own) in self.speeds.iter_mut().enumerate() {
            let away = (i as f32 - at) / REACH;
            *own += speed * (-away * away).exp();
        }
    }

    pub fn step(&mut self, seconds: f32) {
        let steps = (seconds.clamp(0.0, 0.1) / STEP).round() as usize;
        for _ in 0..steps {
            let before = self.heights;
            // The liquid moves, it does not become more: what rises here has to sink elsewhere.
            let mean = before.iter().sum::<f32>() / COLUMNS as f32;
            for (i, speed) in self.speeds.iter_mut().enumerate() {
                let left = before[i.saturating_sub(1)];
                let right = before[(i + 1).min(COLUMNS - 1)];
                let force = PULL * (left + right - 2.0 * before[i]) - LEVEL * (before[i] - mean);
                *speed += (force - DAMPING * *speed) * STEP;
            }
            for (height, speed) in self.heights.iter_mut().zip(&self.speeds) {
                *height = (*height + speed * STEP - mean * 0.1).clamp(-HIGHEST, HIGHEST);
            }
        }
    }

    pub fn at(&self, x: f32) -> f32 {
        let place = x.clamp(0.0, 1.0) * (COLUMNS - 1) as f32;
        let left = (place as usize).min(COLUMNS - 2);
        let share = place - left as f32;
        self.heights[left] * (1.0 - share) + self.heights[left + 1] * share
    }
}
