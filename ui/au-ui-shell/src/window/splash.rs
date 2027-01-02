//! What covers the window until the first page is there. When that takes longer than a moment, it is the logo, which
//! slowly fills with the accent colour.

use std::f32::consts::TAU;
use std::time::Duration;

use super::water::Water;
use au_contracts::home::{ArtState, HomeDoc, Tile};
use au_contracts::nav::RouteKind;
use au_contracts::widget::WidgetState;
use au_ui_kit::{Tokens, UiCx, cover_windows, follow, t};
use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Context, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Point, Render, Rgba, Role,
    StatefulInteractiveElement as _, Styled as _, Task, TransformationMatrix, Window, canvas, div, point, px, size,
    white,
};

const LOGO: &str = "icons/aurestia-star.svg";
/// The top and the lowest point of the star, as parts of its square.
const TOP: f32 = 33.0 / 1254.0;
const BOTTOM: f32 = 1205.0 / 1254.0;

/// Most of the time the first page is there before this, and nobody has to see a logo at all.
const GRACE: f32 = 0.5;
/// Seconds in which the logo appears after that.
const APPEAR: f32 = 0.2;
/// How much of the logo fills in a second.
const SPEED: f32 = 0.5;
/// The same once nothing is missing any more.
const RUSH: f32 = 2.5;
/// The level waits here while something still loads.
const WAITS_AT: f32 = 0.84;
/// Whatever is missing after this time comes later, on the open lobby.
const PATIENCE: f32 = 3.0;
const FADE: f32 = 0.3;
/// Seconds for which the full logo stands still before that.
const HOLD: f32 = 0.12;
/// Seconds in which white becomes the colour of the song.
const TINT: f32 = 0.35;

/// How full the logo is. Time comes in as steps, so it can be tested without a clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pour {
    /// Seconds since the first picture.
    pub time: f32,
    /// 0 to 1.
    pub level: f32,
    /// Seconds since it was full.
    pub full: f32,
    /// Seconds since the logo began to appear. 0: nobody has had to wait for so long yet.
    pub logo: f32,
}

impl Pour {
    pub fn step(&mut self, seconds: f32, ready: bool, still: bool) {
        // Patience is elapsed time, even after a pause or on a slow display.
        self.time += seconds.max(0.0);
        if self.time >= PATIENCE + 2.0 || (still && (ready || self.time >= PATIENCE)) {
            self.level = 1.0;
            self.full = 1.0;
            return;
        }
        let waits = self.time >= GRACE;
        if still {
            self.logo = if waits { APPEAR } else { 0.0 };
            return;
        }
        let seconds = seconds.clamp(0.0, 0.05);
        if self.level >= 1.0 {
            self.full += seconds;
        } else if !waits {
            if ready {
                self.level = 1.0;
                self.full = HOLD;
            }
        } else {
            self.logo += seconds;
            let ready = ready || self.time > PATIENCE;
            let speed = if ready {
                RUSH
            } else {
                SPEED * (1.0 - self.level / WAITS_AT).max(0.0)
            };
            self.level = (self.level + speed * seconds).min(1.0);
        }
    }

    /// How high the liquid stands, from the top of the logo's square.
    fn surface(&self) -> f32 {
        BOTTOM + (TOP - BOTTOM) * self.level
    }

    /// How much of the splash is left to see.
    pub fn cover(&self) -> f32 {
        1.0 - ((self.full - HOLD) / FADE).clamp(0.0, 1.0)
    }

    /// How much of the logo is there to see.
    pub fn shown(&self) -> f32 {
        (self.logo / APPEAR).clamp(0.0, 1.0)
    }

    pub fn done(&self) -> bool {
        self.cover() <= 0.0
    }
}

pub struct Splash {
    ui: UiCx,
    pour: Pour,
    water: Water,
    pointer: Option<Point<Pixels>>,
    last_ms: Option<u64>,
    check_ready: Option<Task<()>>,
    /// 0 white, 1 the colour of the song.
    tint: f32,
}

impl Splash {
    pub fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        follow(&ui.engine.slices().home, cx, |_: &mut Self, _, _| {});
        cover_windows(true, cx);
        Self {
            ui,
            pour: Pour::default(),
            water: Water::default(),
            pointer: None,
            last_ms: None,
            check_ready: None,
            tint: 0.0,
        }
    }

    pub fn done(&self) -> bool {
        self.pour.done()
    }

    pub fn water(&self) -> Water {
        self.water
    }

    /// The pointer drags the surface along, like a finger in a bowl.
    fn stir(&mut self, at: Point<Pixels>, window: &Window) {
        let star = star(Bounds::new(Point::default(), window.viewport_size()));
        let side = star.size.width;
        let Some(from) = self.pointer.replace(at) else { return };
        let (x, y) = ((at.x - star.origin.x) / side, (at.y - star.origin.y) / side);
        let moved = at - from;
        let away = (y - self.pour.surface()).abs();
        if !(-0.1..=1.1).contains(&x) || away > 0.35 {
            return;
        }
        // Up and down goes straight into the liquid. Sideways makes a bow wave.
        let speed = 9.0 * (moved.y / side) + 5.0 * (moved.x / side).abs();
        self.water.push(x, speed.clamp(-1.6, 1.6) * (1.0 - away / 0.35));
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
    let layout = if wide {
        &doc.layouts.landscape
    } else {
        &doc.layouts.portrait
    };
    layout.tiles.iter().filter(|tile| !tile.hidden)
}

impl Render for Splash {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.pour.done() {
            return div().into_any_element();
        }
        let theme = self.ui.engine.slices().theme.borrow().clone();
        // The splash can paint before the shell has subscribed to saved preferences.
        let still = theme.reduce_motion
            || cx.reduce_motion()
            || !au_ui_kit::motion::Category::Splash.preferred(&self.ui.engine.slices().settings.borrow());
        let now = self.ui.engine.mono_ms();
        let passed = now.saturating_sub(self.last_ms.replace(now).unwrap_or(now)) as f32 / 1000.0;
        let ready = self.pour.level >= 1.0 || self.pour.time >= PATIENCE || ready(&self.ui, window, cx);
        self.pour.step(passed, ready, still);
        if self.pour.cover() < 1.0 {
            cover_windows(false, cx);
        }
        if self.pour.done() {
            // The desktop host drops this view when it receives the completion notification.
            cx.notify();
            return div().into_any_element();
        }
        let tokens = *Tokens::get(cx);
        if still {
            // Widget frames can arrive without a home update. Check until the same
            // deadline, without running a display-rate loop for a static logo.
            if self.check_ready.is_none() {
                self.check_ready = Some(cx.spawn(async move |splash, cx| {
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                    let _ = splash.update(cx, |splash, cx| {
                        splash.check_ready = None;
                        cx.notify();
                    });
                }));
            }
        } else {
            self.water.step(passed);
            window.request_animation_frame();
        }
        // Without a song there is no colour of its own yet, and the logo is white. The colours on the screen still
        // come from the gold of the app then, so this takes the ones they are going to be.
        if theme.backdrop.is_some() {
            let step = if still { 1.0 } else { passed.min(0.05) / TINT };
            self.tint = (self.tint + step).min(1.0);
        }
        let ink = tinted(mark(&tokens), Tokens::from(&*theme.tokens).accent, self.tint).opacity(self.pour.shown());
        let surface = div()
            .id("splash")
            .role(Role::ProgressIndicator)
            .aria_label(t!("shell.opening"))
            .absolute()
            .inset_0()
            .occlude()
            .bg(tokens.background)
            .opacity(self.pour.cover());
        if still {
            return surface
                .child(logo(Pour::default(), Water::default(), ink))
                .into_any_element();
        }
        surface
            .on_mouse_move(cx.listener(|splash, event: &MouseMoveEvent, window, _| splash.stir(event.position, window)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|splash, event: &MouseDownEvent, window, _| {
                    let star = star(Bounds::new(Point::default(), window.viewport_size()));
                    splash
                        .water
                        .push((event.position.x - star.origin.x) / star.size.width, 2.2);
                }),
            )
            .child(logo(self.pour, self.water, ink))
            .into_any_element()
    }
}

/// Straight from one colour to the other, without the hues between them.
fn tinted(from: Hsla, to: Hsla, share: f32) -> Hsla {
    let (from, to) = (Rgba::from(from), Rgba::from(to));
    let between = |from: f32, to: f32| from + (to - from) * share;
    Rgba {
        r: between(from.r, to.r),
        g: between(from.g, to.g),
        b: between(from.b, to.b),
        a: between(from.a, to.a),
    }
    .into()
}

/// White, except where nobody could see it.
pub(crate) fn mark(tokens: &Tokens) -> Hsla {
    if tokens.background.l < 0.5 { white() } else { tokens.ink }
}

/// Where the star stands: in the middle.
fn star(area: Bounds<Pixels>) -> Bounds<Pixels> {
    let side = px((area.size.width.min(area.size.height).as_f32() * 0.3).clamp(120.0, 300.0));
    Bounds::new(area.center() - point(side / 2.0, side / 2.0), size(side, side))
}

/// Half visible where it is empty, solid where the liquid stands.
pub fn logo(pour: Pour, water: Water, ink: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |area, (), window, cx| paint(star(area), pour, &water, ink, window, cx),
    )
    .size_full()
    .into_any_element()
}

fn paint(star: Bounds<Pixels>, pour: Pour, water: &Water, ink: Hsla, window: &mut Window, cx: &App) {
    let draw = |ink: Hsla, window: &mut Window| {
        if let Err(error) = window.paint_svg(star, LOGO.into(), None, TransformationMatrix::unit(), ink, cx) {
            tracing::debug!(%error, "the logo could not be drawn");
        }
    };
    if pour.level >= 1.0 {
        return draw(ink, window);
    }
    draw(ink.opacity(0.5), window);
    if pour.level <= 0.0 {
        return;
    }

    let side = star.size.width.as_f32();
    let (left, top) = (star.origin.x.as_f32(), star.origin.y.as_f32());
    let surface = pour.surface();
    // Calm at the bottom and at the brim, so nothing jumps when it begins and ends.
    let calm = (pour.level / 0.08).min((1.0 - pour.level) / 0.1).clamp(0.0, 1.0);
    let height = |x: f32| {
        let long = (x * TAU * 1.1 + pour.time * 2.6).sin();
        let short = (x * TAU * 2.3 - pour.time * 3.9).sin();
        surface + calm * (0.02 * long + 0.01 * short + water.at(x))
    };

    // GPUI cuts only along straight lines. Columns of one pixel make the waves.
    let step = 1.0 / window.scale_factor().max(1.0);
    let columns = (side / step).ceil() as usize;
    for column in 0..columns {
        let at = column as f32 * step;
        let mask = Bounds::from_corners(
            point(px(left + at), px(top + height(at / side) * side)),
            point(px(left + at + step), px(top + side)),
        );
        if mask.size.height > px(0.0) {
            window.with_content_mask(Some(ContentMask { bounds: mask }), |window| draw(ink, window));
        }
    }
}
