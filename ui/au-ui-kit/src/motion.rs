//! How things move: springs only, and at once when the user wants less motion.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::f32::consts::TAU;
use std::rc::{Rc, Weak};
use std::time::Duration;

use au_contracts::engine::{SettingKey, SettingsSlice};
use gpui_kit::base::motion::{self, Spring, TransitionId};
use gpui_kit::component::{MotionTokens, Theme};
use gpui_kit::{AnyWindowHandle, App, EntityId, Global, SpringAnimation, SpringConfig, SpringTarget, Window};

struct Pending {
    views: RefCell<Vec<EntityId>>,
    due: Cell<u64>,
}

#[derive(Default)]
struct PlaybackFrames(Vec<(AnyWindowHandle, Weak<Pending>)>);
impl Global for PlaybackFrames {}

type WidgetViews = RefCell<Vec<EntityId>>;

#[derive(Default)]
struct WidgetFrames(Vec<(AnyWindowHandle, Weak<WidgetViews>)>);
impl Global for WidgetFrames {}

/// Timed scene transforms are paced by GPUI only when there are no pending
/// next-frame callbacks. Sleep between widget samples so the ornaments don't
/// cause a presentation at the monitor's refresh rate while we wait.
pub fn widget_frame(window: &Window, cx: &mut App) {
    if !window.is_visible() {
        return;
    }
    let handle = window.window_handle();
    let id = window.current_view();
    let frames = &mut cx.default_global::<WidgetFrames>().0;
    frames.retain(|(_, weak)| weak.strong_count() != 0);
    if let Some(pending) = frames
        .iter()
        .find(|(key, _)| *key == handle)
        .and_then(|(_, weak)| weak.upgrade())
    {
        let mut views = pending.borrow_mut();
        if !views.contains(&id) {
            views.push(id);
        }
        return;
    }
    let pending = Rc::new(RefCell::new(vec![id]));
    frames.push((handle, Rc::downgrade(&pending)));
    let fps = if Category::Visualizer.enabled(cx) { 30 } else { 15 };
    let now = crate::UiCx::shared(cx).map_or(0, |ui| ui.engine.mono_ms());
    // Leave a few milliseconds for the platform to request a paint. A paint
    // already inside that lead time belongs to the next slot.
    let delay = frame_deadline(now + 3, fps).saturating_sub(now + 3);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(delay)).await;
        // A window update may paint synchronously. Expire the weak entry
        // before notifying views so that paint can arm the following tick.
        let Some(views) = Rc::into_inner(pending) else { return };
        let _ = handle.update(cx, |_, window, cx| {
            if window.is_visible() {
                for view in views.into_inner() {
                    cx.notify(view);
                }
            }
        });
    })
    .detach();
}

fn frame_deadline(now: u64, fps: u64) -> u64 {
    ((now + 3) * fps / 1000 + 1) * 1000 / fps
}

/// Continuous playback decoration shares one clock per window. A display
/// callback can run without dirtying a view: skip the draw and presentation
/// between ticks. Input, layout and finite transitions still draw immediately.
pub fn playback_frame(window: &Window, cx: &mut App) {
    schedule_frame(window, cx, 30);
}

pub(crate) fn spectrum_frame(window: &Window, cx: &mut App) {
    schedule_frame(window, cx, 60);
}

fn schedule_frame(window: &Window, cx: &mut App, target: u64) {
    if !window.is_visible() {
        return;
    }
    let Some(ui) = crate::UiCx::shared(cx) else {
        window.request_animation_frame();
        return;
    };
    let now = ui.engine.mono_ms();
    let fps = if Category::Visualizer.enabled(cx) { target } else { 15 };
    let due = frame_deadline(now, fps);
    let handle = window.window_handle();
    let id = window.current_view();
    let frames = &mut cx.default_global::<PlaybackFrames>().0;
    frames.retain(|(_, weak)| weak.strong_count() != 0);
    if let Some(views) = frames
        .iter()
        .find(|(key, _)| *key == handle)
        .and_then(|(_, weak)| weak.upgrade())
    {
        // A seek bar can request a slower tick before the spectrum paints.
        // Promote the pending frame instead of starting a second clock.
        views.due.set(views.due.get().min(due));
        let mut views = views.views.borrow_mut();
        if !views.contains(&id) {
            views.push(id);
        }
        return;
    }
    let views = Rc::new(Pending {
        views: RefCell::new(vec![id]),
        due: Cell::new(due),
    });
    frames.push((handle, Rc::downgrade(&views)));
    playback_tick(window, views);
}

fn playback_tick(window: &Window, views: Rc<Pending>) {
    let viewport = window.visual_viewport_bounds();
    window.on_next_frame(move |window, cx| {
        if !window.is_visible() {
            return;
        }
        // A viewport change needs one immediate paint to drop offscreen
        // clients. Otherwise this request could outlive the visible content.
        if viewport == window.visual_viewport_bounds()
            && crate::UiCx::shared(cx).is_some_and(|ui| ui.engine.mono_ms() + 3 < views.due.get())
        {
            playback_tick(window, views);
            return;
        }
        for view in views.views.borrow_mut().drain(..) {
            cx.notify(view);
        }
    });
}

/// Independently saved effects. Keep the storage names stable across releases.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Hover,
    Controls,
    Dropdowns,
    Menus,
    Navigation,
    Selection,
    Stats,
    Player,
    Titles,
    Waveform,
    Loading,
    Lyrics,
    Visualizer,
    Covers,
    Theme,
    Splash,
}

impl Category {
    pub const ALL: [Self; 16] = [
        Self::Hover,
        Self::Controls,
        Self::Dropdowns,
        Self::Menus,
        Self::Navigation,
        Self::Selection,
        Self::Stats,
        Self::Player,
        Self::Titles,
        Self::Waveform,
        Self::Loading,
        Self::Lyrics,
        Self::Visualizer,
        Self::Covers,
        Self::Theme,
        Self::Splash,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Hover => "animations.hover",
            Self::Controls => "animations.controls",
            Self::Dropdowns => "animations.dropdowns",
            Self::Menus => "animations.menus",
            Self::Navigation => "animations.navigation",
            Self::Selection => "animations.selection",
            Self::Stats => "animations.stats",
            Self::Player => "animations.player",
            Self::Titles => "animations.titles",
            Self::Waveform => "animations.waveform",
            Self::Loading => "animations.loading",
            Self::Lyrics => "animations.lyrics",
            Self::Visualizer => "animations.visualizer",
            Self::Covers => "animations.covers",
            Self::Theme => "animations.theme",
            Self::Splash => "animations.splash",
        }
    }

    pub fn key(self) -> SettingKey {
        SettingKey::Ui(self.name().into())
    }

    /// Before the shell starts, the splash reads its preference directly.
    pub fn preferred(self, settings: &SettingsSlice) -> bool {
        settings.ui::<bool>(self.name()) != Some(false)
    }

    pub fn from_key(key: &SettingKey) -> Option<Self> {
        let SettingKey::Ui(name) = key else { return None };
        Self::ALL.into_iter().find(|category| category.name() == name)
    }

    /// Saved choices survive the master switch and the system accessibility override.
    pub fn enabled(self, cx: &App) -> bool {
        !cx.reduce_motion()
            && cx
                .try_global::<Preferences>()
                .is_none_or(|prefs| !prefs.disabled.contains(&self))
    }

    /// Keep sampling while disabled so a cancelled transition cannot replay on reset.
    pub fn spring<T: SpringTarget>(
        self,
        id: impl Into<TransitionId>,
        target: T,
        preset: Preset,
        window: &mut Window,
        cx: &mut App,
    ) -> T::Output {
        spring_with_travel(id, target, preset, self.enabled(cx), window, cx)
    }
}

/// One snapshot shared by all windows. Only explicit false values turn off effects.
#[derive(Default, PartialEq, Eq)]
pub struct Preferences {
    disabled: BTreeSet<Category>,
}

impl Global for Preferences {}

impl From<&SettingsSlice> for Preferences {
    fn from(settings: &SettingsSlice) -> Self {
        Self {
            disabled: Category::ALL
                .into_iter()
                .filter(|category| !category.preferred(settings))
                .collect(),
        }
    }
}

impl Preferences {
    pub fn apply(self, cx: &mut App) {
        let previous = cx.try_global::<Self>();
        if previous == Some(&self) {
            return;
        }
        let controls = !self.disabled.contains(&Category::Controls);
        let previous_controls = previous.is_none_or(|prefs| !prefs.disabled.contains(&Category::Controls));
        let finish_blend = self.disabled.contains(&Category::Theme);
        cx.set_global(self);
        if controls != previous_controls {
            // Switch supplies its own travel flag. A zero response also pins that thumb.
            Theme::update(cx, |theme| {
                let defaults = MotionTokens::default();
                let instant = Spring::new(Duration::ZERO);
                theme.motion.spring_move = if controls { defaults.spring_move } else { instant };
                theme.motion.spring_control = if controls { defaults.spring_control } else { instant };
            });
        }
        if finish_blend {
            crate::theme::finish_blend(cx);
        }
        cx.refresh_windows();
    }
}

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
