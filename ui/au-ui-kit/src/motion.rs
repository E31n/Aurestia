//! How things move: springs only, and at once when the user wants less motion.

use std::f32::consts::TAU;
use std::time::Duration;

use gpui_kit::base::motion::{self, Spring, TransitionId};
use gpui_kit::{App, SpringAnimation, SpringConfig, SpringTarget, Window};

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

    /// For elements built outside a render context. GPUI's `with_spring` also
    /// honours the app motion flag and stops requesting frames at rest.
    pub fn toward(self, target: f32) -> SpringAnimation<f32> {
        let (stiffness, damping) = self.stiffness_and_damping();
        SpringAnimation::new(SpringConfig::new(stiffness, damping, 1.0)).to(target)
    }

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
    spring_with_travel(id, target, preset, true, window, cx)
}

/// Like [`spring`], but keep the spring pinned to its target while travel is disabled.
/// Skipping the call instead can leave an old movement waiting when travel resumes.
pub fn spring_with_travel<T: SpringTarget>(
    id: impl Into<TransitionId>,
    target: T,
    preset: Preset,
    travel: bool,
    window: &mut Window,
    cx: &mut App,
) -> T::Output {
    let travel = travel && window.is_visible();
    motion::spring(id, target, Spring::from(preset).with_travel(travel), window, cx)
}

/// An incoming item starts one step away. Replacing it again before it settles
/// keeps the spring's velocity, but never moves the new item more than one step.
#[derive(Default)]
pub struct Reveal {
    position: f32,
    target: f32,
}

impl Reveal {
    /// Call once when the displayed item changes, never for its initial mount.
    pub fn advance(&mut self) {
        // Take a step from the last sample toward the opposite half. Counting
        // visits in a growing f32 would eventually lose subpixel precision.
        self.target = if self.position > 0.0 {
            self.position - 1.0
        } else {
            self.position + 1.0
        };
    }

    /// The fraction of travel left, from one to zero. Sample on every render
    /// so the first frame and reduced-motion frames establish the resting value.
    pub fn remaining(
        &mut self,
        id: impl Into<TransitionId>,
        preset: Preset,
        travel: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> f32 {
        self.position = spring_with_travel(id, self.target, preset, travel, window, cx);
        (self.target - self.position).abs().min(1.0)
    }
}
