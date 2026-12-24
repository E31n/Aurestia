//! How things move: springs only, and at once when the user wants less motion.

use std::f32::consts::TAU;
use std::time::Duration;

use gpui_kit::base::motion::{self, Spring, TransitionId};
use gpui_kit::{App, SpringConfig, SpringTarget, Window};

/// The three springs of the app, by stiffness and damping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// Controls that answer a press.
    Snappy,
    /// Panels and pages.
    Smooth,
    /// Large, calm things.
    Soft,
}

impl Preset {
    pub const ALL: [Self; 3] = [Self::Snappy, Self::Smooth, Self::Soft];

    const fn stiffness_and_damping(self) -> (f32, f32) {
        match self {
            Self::Snappy => (420.0, 34.0),
            Self::Smooth => (260.0, 28.0),
            Self::Soft => (140.0, 20.0),
        }
    }

    /// After this time it is within half a percent of its end, and stays there.
    pub const fn settles_in(self) -> Duration {
        Duration::from_millis(match self {
            Self::Snappy => 350,
            Self::Smooth => 440,
            Self::Soft => 600,
        })
    }
}

impl From<Preset> for Spring {
    fn from(preset: Preset) -> Self {
        let (stiffness, damping) = preset.stiffness_and_damping();
        let (rate, share) = SpringConfig::new(stiffness, damping, 1.0).canonical();
        Self::new(Duration::from_secs_f32(TAU / rate)).with_damping(share)
    }
}

/// Follows `target`, frame by frame. `id` tells apart what moves within one element. With reduced motion it is there at once.
///
/// Call it while drawing. When the target changes on the way, the movement turns around without a jump.
pub fn spring<T: SpringTarget>(
    id: impl Into<TransitionId>,
    target: T,
    preset: Preset,
    window: &mut Window,
    cx: &mut App,
) -> T::Output {
    motion::spring(id, target, preset.into(), window, cx)
}
