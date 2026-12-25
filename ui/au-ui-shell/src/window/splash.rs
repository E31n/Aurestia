//! What covers the window until the first page is there: the logo, into which the accent colour is poured.

use std::f32::consts::TAU;

use au_contracts::home::{ArtState, HomeDoc, Tile};
use au_contracts::nav::RouteKind;
use au_contracts::widget::WidgetState;
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Context, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, Render, Role, StatefulInteractiveElement as _, Styled as _, TransformationMatrix, Window, canvas, div, fill,
    linear_color_stop, linear_gradient, point, px, size, white,
};

const LOGO: &str = "icons/aurestia-star.svg";
/// The top and the lowest point of the star, as parts of its square.
const TOP: f32 = 33.0 / 1254.0;
const BOTTOM: f32 = 1205.0 / 1254.0;
/// Where its tip stands: the liquid is poured in there.
const TIP: f32 = 624.0 / 1254.0;

/// Seconds the first drop falls, before the level rises.
const FALL: f32 = 0.2;
/// The level waits here while something still loads.
const WAITS_AT: f32 = 0.84;
/// Whatever is missing after this time comes later, on the open lobby.
const PATIENCE: f32 = 3.0;
const FADE: f32 = 0.3;

/// How full the logo is. Time comes in as steps, so it can be tested without a clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pour {
    /// Seconds since the first picture.
    pub time: f32,
    /// 0 to 1.
    pub level: f32,
    /// Seconds since it was full.
    pub full: f32,
}

impl Pour {
    pub fn step(&mut self, seconds: f32, ready: bool, still: bool) {
        // A slow first picture must not swallow the whole pouring.
        let seconds = seconds.clamp(0.0, 0.05);
        self.time += seconds;
        if self.level >= 1.0 {
            self.full += seconds;
        } else if self.time > FALL {
            let ready = ready || self.time > PATIENCE;
            let speed = if still {
                if ready { 4.0 } else { 0.0 }
            } else if ready {
                1.1
            } else {
                1.1 * (1.0 - self.level / WAITS_AT).max(0.0)
            };
            self.level = (self.level + speed * seconds).min(1.0);
        }
    }

    /// How much of the splash is left to see.
    pub fn cover(&self) -> f32 {
        1.0 - ((self.full - 0.12) / FADE).clamp(0.0, 1.0)
    }

    pub fn done(&self) -> bool {
        self.cover() <= 0.0
    }
}

pub struct Splash {
    ui: UiCx,
    pour: Pour,
    last_ms: Option<u64>,
    skipped: bool,
}

impl Splash {
    pub fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        follow(&ui.engine.slices().home, cx, |_: &mut Self, _, _| {});
        Self {
            ui,
            pour: Pour::default(),
            last_ms: None,
            skipped: false,
        }
    }

    pub fn done(&self) -> bool {
        self.pour.done()
    }
}

/// The lobby is there when its pictures and all its tiles are. Any other first page is there at once.
fn ready(ui: &UiCx, window: &Window, cx: &App) -> bool {
    if ui.nav.current(cx).kind != RouteKind::Home {
        return true;
    }
    let slices = ui.engine.slices();
    let home = slices.home.borrow().clone();
    let loading = |art: &ArtState| matches!(art, ArtState::Loading { .. });
    if loading(&home.scene) || (home.doc.hero.is_some() && loading(&home.hero)) {
        return false;
    }
    let area = window.viewport_size();
    let widgets = slices.widgets.borrow().clone();
    tiles(&home.doc, area.width >= area.height).all(|tile| {
        let works = widgets
            .installed
            .iter()
            .any(|widget| widget.id.0 == tile.widget && matches!(widget.state, WidgetState::Ready));
        !works || ui.engine.frame(&tile.id).borrow().revision > 0
    })
}

fn tiles(doc: &HomeDoc, wide: bool) -> impl Iterator<Item = &Tile> {
    let layout = if wide { &doc.layouts.landscape } else { &doc.layouts.portrait };
    layout.tiles.iter().filter(|tile| !tile.hidden)
}

impl Render for Splash {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.pour.done() {
            return div().into_any_element();
        }
        let theme = self.ui.engine.slices().theme.borrow().clone();
        let still = theme.reduce_motion || cx.reduce_motion();
        let now = self.ui.engine.mono_ms();
        let passed = now.saturating_sub(self.last_ms.replace(now).unwrap_or(now)) as f32 / 1000.0;
        let ready = self.skipped || ready(&self.ui, window, cx);
        self.pour.step(passed, ready, still);
        window.request_animation_frame();

        let tokens = *Tokens::get(cx);
        // Without a song there is no colour of its own yet, and the logo is white.
        let ink = if theme.backdrop.is_some() { tokens.accent } else { mark(&tokens) };
        div()
            .id("splash")
            .role(Role::ProgressIndicator)
            .aria_label(t!("shell.opening"))
            .absolute()
            .inset_0()
            .occlude()
            .bg(tokens.background)
            .opacity(self.pour.cover())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|splash, _, _, cx| {
                    splash.skipped = true;
                    splash.pour.level = 1.0;
                    cx.notify();
                }),
            )
            .child(logo(self.pour, ink))
            .into_any_element()
    }
}

/// White, except where nobody could see it.
pub(crate) fn mark(tokens: &Tokens) -> Hsla {
    if tokens.background.l < 0.5 { white() } else { tokens.ink }
}

/// The star in the middle of its space: half visible where it is empty, solid where the liquid stands.
pub fn logo(pour: Pour, ink: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |area, (), window, cx| {
            let side = (area.size.width.min(area.size.height).as_f32() * 0.3).clamp(120.0, 300.0);
            let origin = area.center() - point(px(side / 2.0), px(side / 2.0));
            let star = Bounds::new(origin, size(px(side), px(side)));
            paint(star, pour, ink, window, cx);
        },
    )
    .size_full()
    .into_any_element()
}

fn paint(star: Bounds<Pixels>, pour: Pour, ink: Hsla, window: &mut Window, cx: &App) {
    let draw = |ink: Hsla, window: &mut Window| {
        if let Err(error) = window.paint_svg(star, LOGO.into(), None, TransformationMatrix::unit(), ink, cx) {
            tracing::debug!(%error, "the logo could not be drawn");
        }
    };
    if pour.level >= 1.0 {
        return draw(ink, window);
    }
    draw(ink.opacity(0.5), window);

    let side = star.size.width.as_f32();
    let (left, top) = (star.origin.x.as_f32(), star.origin.y.as_f32());
    let surface = BOTTOM + (TOP - BOTTOM) * pour.level;
    // Calm at the bottom and at the brim, so nothing jumps when it begins and ends.
    let swell = 0.02 * (pour.level / 0.08).min((1.0 - pour.level) / 0.1).clamp(0.0, 1.0);
    let height = |x: f32| {
        let long = (x * TAU * 1.3 + pour.time * 5.2).sin();
        let short = (x * TAU * 2.9 - pour.time * 7.5).sin();
        surface + swell * (0.65 * long + 0.35 * short)
    };

    // The stream runs until the star is nearly full, then its end falls in.
    let from = -0.55 + ((pour.level - 0.9) / 0.1).clamp(0.0, 1.0) * (0.55 + TOP);
    let head = -0.55 + (pour.time / FALL).powi(2) * (0.55 + surface);
    let to = head.min(surface);
    let half = 0.011 * (1.0 + 0.2 * (pour.time * 23.0).sin());
    if to > from && from < TOP {
        let x = px(left + (TIP - half) * side);
        let above = Bounds::from_corners(
            point(x, px(top + from * side)),
            point(px(left + (TIP + half) * side), px(top + to.min(TOP + 0.02) * side)),
        );
        let stream = linear_gradient(
            180.0,
            linear_color_stop(ink.opacity(0.0), 0.0),
            linear_color_stop(ink, 0.7),
        );
        window.paint_quad(fill(above, stream).corner_radii(px(half * side)));
    }

    // GPUI cuts only along straight lines. Columns of one pixel make the waves.
    let step = 1.0 / window.scale_factor().max(1.0);
    let columns = (side / step).ceil() as usize;
    for column in 0..columns {
        let at = column as f32 * step;
        let x = at / side;
        let begins = if (x - TIP).abs() <= half && to > TOP { from.max(0.0) } else { height(x) };
        let ends = if begins < height(x) && to < surface { to } else { 1.0 };
        let mask = Bounds::from_corners(
            point(px(left + at), px(top + begins * side)),
            point(px(left + at + step), px(top + ends * side)),
        );
        if mask.size.height > px(0.0) {
            window.with_content_mask(Some(ContentMask { bounds: mask }), |window| draw(ink, window));
        }
    }
}
