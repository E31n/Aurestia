//! The colours of the app, and how one set of them becomes the next.

use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use au_contracts::engine::ThemeSlice;
use au_contracts::ids::CoverId;
use au_contracts::theme::{Rgba, ThemeTokens};
use gpui_kit::base::{ReduceMotionPreference, set_reduce_motion_preference};
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use gpui_kit::{App, Global, Hsla, Task};
use serde_json::json;

mod accents;
mod appearance;
mod popover;

pub(crate) use appearance::{album, set_album};

use self::accents::AccentStops;
use crate::motion::Category;

/// How long the colours of one album take to become those of the next.
pub const BLEND: Duration = Duration::from_millis(400);
const STEP: Duration = Duration::from_millis(16);

/// The bundled face, also used by lyrics and skins that ask for the app's default.
pub const FONT: &str = "Inter Variable";

/// Global fill preference. Keep the original key for existing installations.
pub const GRADIENT_SETTING: &str = "visualizer.gradient";

/// What DirectWrite calls it: it takes the optical size for a part of the name.
const FONT_ON_WINDOWS: &str = "Inter Variable Text";

static FAMILY: OnceLock<&str> = OnceLock::new();

/// The name under which this system knows our font.
pub fn font_family() -> &'static str {
    FAMILY.get().copied().unwrap_or(FONT)
}

/// Set the inherited interface face. Explicit fonts and the bundled fallback stay independent.
pub fn set_ui_font(installed: Option<&str>, cx: &mut App) {
    let family = installed.unwrap_or(font_family());
    if cx.global::<Colours>().ui_font == family {
        return;
    }
    let colours = cx.global_mut::<Colours>();
    family.clone_into(&mut colours.ui_font);
    let shown = colours.shown;
    dress(&shown, cx);
}

/// Once the font is there.
pub(crate) fn find_font(cx: &App) {
    let there = |name: &str| cx.text_system().all_font_names().iter().any(|known| known == name);
    let _ = FAMILY.set(if there(FONT_ON_WINDOWS) { FONT_ON_WINDOWS } else { FONT });
}

macro_rules! tokens {
    ($($name:ident),+ $(,)?) => {
        /// The colours of the moment, ready to draw with. What each one is for: `plan/contracts/10-ui.md`.
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Tokens {
            $(pub $name: Hsla,)+
            stops: Option<AccentStops>,
        }

        impl From<&ThemeTokens> for Tokens {
            fn from(from: &ThemeTokens) -> Self {
                Self { $($name: colour(from.$name),)+ stops: None }.with_gradient(true)
            }
        }

        impl Tokens {
            /// `share` 0 is `self`, 1 is `to`.
            fn blend(&self, to: &Self, share: f32) -> Self {
                Self { $($name: mix(self.$name, to.$name, share),)+ stops: None }
                    .with_gradient(to.stops.is_some())
            }
        }
    };
}

/// The contrast in percent from which things have lines around them again.
const LINES_FROM: u8 = 34;

tokens! {
    background, surface, surface_raised, overlay, scrim, border, border_strong, ink, ink_muted, ink_subtle, accent,
    accent_ink, accent_soft, accent_soft_ink, positive, warning, danger, focus, selection, lyric_active, lyric_idle,
    viz1, viz2, viz3, veil, sheet, sheet_strong, sheet_edge, hover, press,
}

impl Tokens {
    /// Every screen takes its colours from here, each time it draws.
    pub fn get(cx: &App) -> &Self {
        &cx.global::<Colours>().shown
    }

    /// Lines around things are for those who asked for contrast. Everybody else sees shades: a surface on the page,
    /// something raised on the surface. The lines stay in every layout, they only have no colour.
    fn lines_from(mut self, contrast: u8) -> Self {
        if contrast < LINES_FROM {
            self.border.a = 0.0;
        }
        self
    }

    /// Whether lines are drawn. What has only a line to show where it is needs a shade instead.
    pub fn lined(&self) -> bool {
        self.border.a > 0.0
    }

    /// The shade of something to press or to type into. It can be told from the page, a surface and an overlay.
    pub fn pressable(&self, share: f32) -> Hsla {
        mix(self.surface, self.ink, share)
    }

    fn is_dark(&self) -> bool {
        self.background.l < 0.5
    }
}

pub fn colour(from: Rgba) -> Hsla {
    gpui_kit::rgba(from.0).into()
}

pub(crate) fn mix(from: Hsla, to: Hsla, share: f32) -> Hsla {
    if share == 0.0 {
        return from;
    }
    if share == 1.0 {
        return to;
    }
    let (from, to) = (gpui_kit::Rgba::from(from), gpui_kit::Rgba::from(to));
    let between = |a: f32, b: f32| a + (b - a) * share;
    gpui_kit::Rgba {
        r: between(from.r, to.r),
        g: between(from.g, to.g),
        b: between(from.b, to.b),
        a: between(from.a, to.a),
    }
    .into()
}

fn ease_out_cubic(share: f32) -> f32 {
    let left = 1.0 - share.clamp(0.0, 1.0);
    1.0 - left * left * left
}

struct Colours {
    appearance: appearance::Appearance,
    ui_font: String,
    shown: Tokens,
    goal: Tokens,
    backdrop: Option<CoverId>,
    paused: bool,
    system_before_override: Option<bool>,
    /// Runs while they change. Dropping it stops the change.
    blend: Option<Task<()>>,
}

impl Global for Colours {}

/// The target tokens of the current theme, independent of any ongoing colour transition.
pub(crate) fn goal(cx: &App) -> &Tokens {
    &cx.global::<Colours>().goal
}

/// The cover requested for the shared blurred backdrop by the latest [`ThemeSlice`].
pub(crate) fn backdrop_cover(cx: &App) -> Option<CoverId> {
    cx.global::<Colours>().backdrop
}

/// Before the engine has sent the first colours: the gold of the app on its near black.
pub(crate) fn brand() -> ThemeTokens {
    ThemeTokens {
        background: Rgba(0x0F1117FF),
        surface: Rgba(0x171A21FF),
        surface_raised: Rgba(0x1F232CFF),
        overlay: Rgba(0x232833FF),
        scrim: Rgba(0x000000A6),
        border: Rgba(0x2B303BFF),
        border_strong: Rgba(0x434A58FF),
        ink: Rgba(0xF2F3F5FF),
        ink_muted: Rgba(0xB1B7C3FF),
        ink_subtle: Rgba(0x868D9BFF),
        accent: Rgba(0xE9B44CFF),
        accent_ink: Rgba(0x1D1503FF),
        accent_soft: Rgba(0xE9B44C2E),
        accent_soft_ink: Rgba(0xF4DCA8FF),
        positive: Rgba(0x5DC98AFF),
        warning: Rgba(0xF0A63CFF),
        danger: Rgba(0xF0716AFF),
        focus: Rgba(0xF4CC7CFF),
        selection: Rgba(0xE9B44C4D),
        lyric_active: Rgba(0xF2F3F5FF),
        lyric_idle: Rgba(0x868D9BFF),
        viz1: Rgba(0xE9B44CFF),
        viz2: Rgba(0xD9775FFF),
        viz3: Rgba(0x7FA6E8FF),
        veil: Rgba(0x0F111799),
        sheet: Rgba(0x171A21C7),
        sheet_strong: Rgba(0x171A21E0),
        sheet_edge: Rgba(0xF2F3F51F),
        hover: Rgba(0xF2F3F514),
        press: Rgba(0xF2F3F521),
    }
}

pub(crate) fn init(cx: &mut App) {
    let shown = Tokens::from(&brand());
    cx.set_global(Colours {
        appearance: appearance::Appearance::default(),
        ui_font: font_family().to_owned(),
        shown,
        goal: shown,
        backdrop: None,
        paused: false,
        system_before_override: None,
        blend: None,
    });
    dress(&shown, cx);
}

pub fn set_gradient(enabled: bool, cx: &mut App) {
    let colours = cx.global_mut::<Colours>();
    if colours.goal.stops.is_some() == enabled {
        return;
    }
    colours.shown = colours.shown.with_gradient(enabled);
    colours.goal = colours.goal.with_gradient(enabled);
    let shown = colours.shown;
    dress(&shown, cx);
    cx.refresh_windows();
}

/// Stops colour animations while the window is hidden. When paused, pending changes jump straight to their goal.
pub fn set_theme_paused(paused: bool, cx: &mut App) {
    cx.global_mut::<Colours>().paused = paused;
    if paused {
        finish_blend(cx);
    }
}

pub(crate) fn finish_blend(cx: &mut App) {
    let goal = {
        let colours = cx.global_mut::<Colours>();
        if colours.blend.take().is_none() || colours.shown == colours.goal {
            return;
        }
        colours.shown = colours.goal;
        colours.shown
    };
    dress(&goal, cx);
}

/// Shows these colours from now on. They blend into each other, unless the user wants less motion.
///
/// The shell calls it for every new [`ThemeSlice`]. No screen has to do anything: it is drawn again and keeps its state.
pub fn set_theme(theme: &ThemeSlice, cx: &mut App) {
    let previous = cx.global::<Colours>().system_before_override;
    if theme.reduce_motion {
        if previous.is_none() {
            let system = cx.reduce_motion();
            cx.global_mut::<Colours>().system_before_override = Some(system);
        }
        set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx);
    } else {
        // System keeps the current flag if the platform has no reading (including
        // web). Restore the pre-override fallback first. A newer OS reading wins.
        if let Some(system) = previous {
            cx.global_mut::<Colours>().system_before_override = None;
            cx.set_reduce_motion(system);
        }
        set_reduce_motion_preference(ReduceMotionPreference::System, cx);
    }
    cx.global_mut::<Colours>().appearance.set_theme(theme);
    apply(theme, cx);
}

fn apply(theme: &ThemeSlice, cx: &mut App) {
    let mut goal = cx
        .global::<Colours>()
        .appearance
        .tokens(theme)
        .lines_from(theme.contrast);
    if cx.global::<Colours>().goal.stops.is_none() {
        goal.stops = None;
    }
    let backdrop = theme.backdrop;
    let (same_goal, same_backdrop, paused, from) = {
        let colours = cx.global::<Colours>();
        (
            colours.goal == goal,
            colours.backdrop == backdrop,
            colours.paused,
            colours.shown,
        )
    };
    let instant = !Category::Theme.enabled(cx) || paused;
    if same_goal && same_backdrop && (!instant || from == goal) {
        return;
    }
    if instant {
        let colours = cx.global_mut::<Colours>();
        colours.shown = goal;
        colours.goal = goal;
        colours.backdrop = backdrop;
        colours.blend = None;
        dress(&goal, cx);
        cx.refresh_windows();
        return;
    }
    if same_goal {
        cx.global_mut::<Colours>().backdrop = backdrop;
        cx.refresh_windows();
        return;
    }
    let began = cx.background_executor().now();
    let blend = cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(STEP).await;
            let arrived = cx.update(|cx| {
                let since = cx.background_executor().now().saturating_duration_since(began);
                let share = if !Category::Theme.enabled(cx) {
                    1.0
                } else {
                    (since.as_secs_f32() / BLEND.as_secs_f32()).min(1.0)
                };
                // A preference change during an album transition takes effect immediately.
                let goal = cx.global::<Colours>().goal;
                let shown = if share < 1.0 {
                    from.blend(&goal, ease_out_cubic(share))
                } else {
                    goal
                };
                cx.global_mut::<Colours>().shown = shown;
                dress(&shown, cx);
                share >= 1.0
            });
            if arrived {
                break;
            }
        }
    });
    let colours = cx.global_mut::<Colours>();
    colours.goal = goal;
    colours.backdrop = backdrop;
    colours.blend = Some(blend);
}

fn channels(colour: Hsla) -> [u8; 4] {
    let c = gpui_kit::Rgba::from(colour);
    [c.r, c.g, c.b, c.a].map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The controls of `gpui-kit` have a theme of their own. This is the only place that fills it from ours.
fn dress(tokens: &Tokens, cx: &mut App) {
    let dark = tokens.is_dark();
    let popup = popover::colours(tokens);
    let hex = |colour: Hsla| {
        let [r, g, b, a] = channels(colour);
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    };
    let over = |share: f32| hex(mix(tokens.surface, tokens.ink, share));
    let config = json!({
        "name": "Aurestia",
        "mode": if dark { "dark" } else { "light" },
        "font.family": cx.global::<Colours>().ui_font,
        "mono_font.family": font_family(),
        "font.size": 14.0,
        "radius": 10,
        "radius.lg": 14,
        "shadow": true,
        "colors": {
            "background": hex(tokens.background),
            "foreground": hex(tokens.ink),
            // GPUI also uses this for menu group dividers. Inputs have a separate outline below.
            "border": hex(if tokens.lined() { tokens.border_strong } else { tokens.ink.opacity(0.12) }),
            "input.border": hex(if tokens.lined() { tokens.border_strong } else { tokens.border }),
            "ring": hex(tokens.focus),
            "caret": hex(tokens.accent),
            "selection.background": hex(tokens.selection),
            "primary.background": hex(tokens.accent),
            "primary.hover.background": hex(mix(tokens.accent, tokens.ink, 0.12)),
            "primary.active.background": hex(mix(tokens.accent, tokens.background, 0.16)),
            "primary.foreground": hex(tokens.accent_ink),
            "secondary.background": hex(tokens.surface_raised),
            "secondary.hover.background": over(0.12),
            "secondary.active.background": over(0.16),
            "secondary.foreground": hex(tokens.ink),
            "button.background": over(0.09),
            "button.hover.background": over(0.14),
            "button.active.background": over(0.19),
            "button.foreground": hex(tokens.ink),
            "accent.background": hex(popup.highlight),
            "accent.foreground": hex(popup.highlight_ink),
            "muted.background": hex(tokens.surface),
            "muted.foreground": hex(tokens.ink_muted),
            "popover.background": hex(popup.surface),
            "popover.foreground": hex(tokens.ink),
            "overlay": hex(tokens.scrim),
            "danger.background": hex(tokens.danger),
            "danger.foreground": hex(tokens.background),
            "warning.background": hex(tokens.warning),
            "warning.foreground": hex(tokens.background),
            "success.background": hex(tokens.positive),
            "success.foreground": hex(tokens.background),
            "info.background": hex(tokens.viz3),
            "info.foreground": hex(tokens.background),
            "link": hex(tokens.accent),
            "list.background": hex(tokens.background),
            "list.hover.background": hex(tokens.hover),
            "list.active.background": hex(tokens.accent_soft),
            "list.active.border": hex(tokens.accent),
            "slider.background": hex(tokens.accent),
            "slider.thumb.background": hex(tokens.accent),
            "switch.background": hex(tokens.border_strong),
            "skeleton.background": over(0.10),
            "progress.bar.background": hex(tokens.accent),
            // Popup scrollbars overlay the menu, including its rounded corners.
            "scrollbar.background": hex(tokens.background.opacity(0.)),
            "scrollbar.thumb.background": hex(tokens.border_strong),
            // The chosen part has the colour of the page, so the bar needs one that is clearly different.
            "tab_bar.segmented.background": over(0.12),
            "table.background": hex(tokens.background),
            "table.head.background": hex(tokens.background),
            "table.head.foreground": hex(tokens.ink_muted),
            "table.even.background": hex(mix(tokens.background, tokens.surface, 0.45)),
            "table.hover.background": over(0.06),
            "table.row.border": hex(tokens.border.opacity(0.)),
            "tab.foreground": hex(tokens.ink_muted),
            "tab.active.foreground": hex(tokens.ink),
            "title_bar.background": hex(tokens.background),
            "title_bar.border": hex(tokens.border),
            "sidebar.background": hex(tokens.surface),
            "sidebar.foreground": hex(tokens.ink),
        }
    });
    let config: Rc<ThemeConfig> = match serde_json::from_value(config) {
        Ok(config) => Rc::new(config),
        Err(error) => {
            tracing::error!(%error, "gpui-kit does not understand these colours");
            return;
        }
    };
    Theme::update(cx, |theme| {
        theme.mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
        if dark {
            theme.dark_theme = config.clone();
        } else {
            theme.light_theme = config.clone();
        }
        theme.apply_config(&config);
        // The schema caps table.active.background at 20%. Resolve the selected
        // row against the table surface to preserve the requested tint.
        let selected = mix(tokens.background, tokens.accent, 0.28);
        theme.colors.table_active = selected;
        theme.tokens.table_active = selected.into();
        tokens.apply_accents(theme);
    });
}

#[cfg(test)]
mod tests {
    use au_contracts::theme::ThemeMode;

    use super::*;

    #[test]
    fn lines_come_with_contrast() {
        let theme = crate::testing::theme(ThemeMode::Dark);
        let tokens = |contrast| Tokens::from(&*theme.tokens).lines_from(contrast);
        assert!(!tokens(0).lined());
        assert!(!tokens(LINES_FROM - 1).lined());
        assert!(tokens(LINES_FROM).lined());
        assert!(tokens(100).lined());
        assert_ne!(
            tokens(0).pressable(0.07),
            tokens(0).surface,
            "a field needs a shade of its own then"
        );
    }
}
