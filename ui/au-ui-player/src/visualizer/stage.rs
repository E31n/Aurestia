//! The stage uses its own measured area. Opening the sidebar can change it without resizing the window.

use std::sync::{Arc, Weak};

use au_contracts::ids::CoverId;
use au_ui_kit::Tokens;
use au_ui_kit::backdrop::{self, ColorStyle, veil};
use au_ui_kit::cover::cover;
use au_ui_kit::motion::{Category, Preset, Reveal};
use au_ui_kit::visualizer::{Kind, stage_spectrum};
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Render, RenderImage, Size,
    Styled as _, TestSupportExt as _, Window, anchored, canvas, deferred, div, point, px, size,
};

use super::{Mode, Visualizer, layout::Layout, overlay, transport};
use crate::now_playing::PANEL_RADIUS;

#[derive(Default)]
pub(super) struct Scene {
    measured: Option<Size<Pixels>>,
    pub song: Reveal,
    style: Reveal,
    previous: Option<(Kind, super::prefs::Setup)>,
    backdrop: Weak<RenderImage>,
    album: Reveal,
    panel: Reveal,
    open_panel: Option<bool>,
}

impl Scene {
    pub fn switch(&mut self, style: Kind, setup: super::prefs::Setup) {
        self.previous = Some((style, setup));
        self.style.advance();
    }

    fn backdrop(&mut self, window: &mut Window, cx: &mut App) -> f32 {
        if let Some(image) = backdrop::current(cx) {
            let current = Arc::downgrade(&image);
            if !self.backdrop.ptr_eq(&current) {
                self.backdrop = current;
                self.album.advance();
            }
        }
        let travel = Category::Visualizer.enabled(cx) && Category::Covers.enabled(cx);
        self.album
            .remaining("visualizer-album", Preset::Soft, travel, window, cx)
    }
}

impl Visualizer {
    fn measure(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let previous = self.scene.measured;
        let weak = cx.weak_entity();
        canvas(
            move |bounds, window, cx| {
                let area = bounds.size;
                if Some(area) != previous && area.width > px(0.) && area.height > px(0.) {
                    window.defer(cx, move |_, cx| {
                        let _ = weak.update(cx, |view, cx| {
                            view.scene.measured = Some(area);
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    fn painting(&self, style: Kind, setup: super::prefs::Setup, motion: bool, cx: &App) -> impl IntoElement + use<> {
        let hole = f32::from(setup.look.hole.clamp(40, 160)) / 100.0;
        let gap = setup.gap(style);
        let mut picture = div().relative().size_full().child(stage_spectrum(
            style.with(setup.look).appearance(cx).rotate(setup.rotate && motion),
            setup.bars,
            f32::from(setup.gain) / 100.0,
            None,
        ));
        if style.around_art() {
            let playback = self.ui.engine.slices().playback.borrow();
            picture = picture.child(center_art(
                style,
                playback.track.as_ref().and_then(|t| t.cover),
                hole,
                gap,
            ));
        }
        picture
    }
}

impl Render for Visualizer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let full = self.fullscreen(window);
        if !full && !self.prefs.watermark {
            self.timeout = None;
            self.hidden = false;
            self.dimming = false;
        } else if !self.hidden && self.timeout.is_none() && self.options.is_none() && !self.choosing {
            self.reveal(window, cx);
        }
        let tokens = *Tokens::get(cx);
        // Overflow masks are rectangular. Every painted layer at the edge needs the panel's radius.
        let radius = if self.mode == Mode::Embedded && !full {
            PANEL_RADIUS
        } else {
            px(0.)
        };
        let mut stage = div()
            .relative()
            .size_full()
            .rounded(radius)
            .overflow_hidden()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .occlude()
            .on_mouse_move(cx.listener(|view, _, window, cx| view.reveal(window, cx)))
            .on_any_mouse_down(cx.listener(|view, _, window, cx| view.reveal(window, cx)));
        // The chooser and the traces use this album even with a plain background.
        backdrop::sync(window, cx);
        if self.prefs.blurred_background {
            let album = self.scene.backdrop(window, cx);
            stage = stage.child(
                div()
                    .id("visualizer-backdrop")
                    .test_support()
                    .absolute()
                    .inset_0()
                    .opacity(1.0 - 0.62 * album)
                    .child(
                        veil()
                            .detailed()
                            .monochrome(Tokens::color_style(cx) == ColorStyle::Mono)
                            .rounded(radius),
                    ),
            );
        }

        let mut backdrop = stage;
        let inset = if self.mode == Mode::Standalone && !full {
            self.ui.nav.player_inset(cx)
        } else {
            px(0.)
        };
        let mut stage = div().absolute().inset_0().bottom(inset).overflow_hidden();
        let motion = Category::Visualizer.enabled(cx);
        let area = if full {
            window.viewport_size()
        } else {
            stage = stage.child(self.measure(cx));
            self.scene.measured.unwrap_or_else(|| {
                let mut area = window.viewport_size();
                area.height = (area.height - inset).max(px(0.));
                area
            })
        };
        let layers = self.ui.engine.slices().lyrics.borrow().layers;
        let with_bar = !full && (self.shell_bar || inset > px(0.));
        let text_scale = f32::from(window.rem_size()) / f32::from(au_ui_kit::ROOT_FONT_SIZE);
        let layout = Layout::new(area, full, &self.prefs, layers, with_bar, text_scale);
        let lyric = if layout.lyric_height >= 20.0 {
            overlay::lyric(&self.ui, &layout, &tokens, &mut self.lyric_width, window, cx)
        } else {
            None
        };
        let song = self
            .scene
            .song
            .remaining("visualizer-song", Preset::Smooth, motion, window, cx);
        let info = self.details.as_ref().filter(|_| self.prefs.info).map(|details| {
            details.draw(
                &tokens,
                &layout,
                song,
                !self.style.around_art(),
                self.mode == Mode::Embedded && !full,
            )
        });
        let previous = self
            .scene
            .style
            .remaining("visualizer-style", Preset::Snappy, motion, window, cx);
        let mut picture = div().relative().size_full();
        if previous > 0.005
            && let Some((style, setup)) = self.scene.previous.clone()
        {
            picture = picture.child(
                div()
                    .id("visualizer-outgoing")
                    .absolute()
                    .inset_0()
                    .opacity(previous)
                    .child(self.painting(style, setup, motion, cx)),
            );
        } else {
            self.scene.previous = None;
        }
        picture = picture.child(div().absolute().inset_0().opacity(1.0 - previous).child(self.painting(
            self.style,
            self.prefs.setup(self.style),
            motion,
            cx,
        )));
        if info.is_some() {
            backdrop = backdrop.child(overlay::top_scrim(&tokens, radius, layout.top));
        }
        if self.prefs.lyrics || self.prefs.watermark {
            backdrop = backdrop.child(overlay::bottom_scrim(&tokens, radius, inset));
        }
        stage = stage.child(
            div()
                .id("visualizer-picture")
                .test_support()
                .absolute()
                .left_0()
                .right_0()
                .top(px(layout.top).max(radius))
                .bottom(px(layout.bottom).max(radius))
                .overflow_hidden()
                .child(picture),
        );
        if let Some(line) = lyric {
            stage = stage.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(layout.controls))
                    .h(px(layout.lyric_height))
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .child(line),
            );
        }
        if let Some(info) = info {
            stage = stage.child(info);
        }

        if self.ui.engine.slices().playback.borrow().track.is_none() {
            stage = stage.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(tokens.ink_muted)
                    .child(gpui_kit::text!(au_ui_kit::t!("now_playing.empty-title"))),
            );
        }
        let panel = if self.choosing {
            Some(true)
        } else {
            self.options.as_ref().map(|_| false)
        };
        if self.scene.open_panel != panel {
            self.scene.open_panel = panel;
            if panel.is_some() {
                self.scene.panel.advance();
            }
        }
        let panel_left = self
            .scene
            .panel
            .remaining("visualizer-panel", Preset::Snappy, motion, window, cx);
        let visible: f32 = Category::Visualizer.spring(
            "visualizer-tools",
            if (self.dimming && motion) || self.hidden {
                0.0_f32
            } else {
                1.0
            },
            Preset::Snappy,
            window,
            cx,
        );
        let visible = visible.clamp(0.0, 1.0);
        if self.prefs.watermark && (self.hidden || (self.dimming && motion)) {
            stage = stage.child(transport::watermark(
                &tokens,
                layout.scale,
                layout.watermark_bottom,
                1.0 - visible,
            ));
        }
        if full && (!self.hidden || self.prefs.keep_playback) {
            let opacity = if self.prefs.keep_playback { 1.0 } else { visible };
            stage = stage.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .mx_auto()
                    .bottom(px(layout.margin))
                    .w(px(layout.pill_width))
                    .opacity(opacity)
                    .child(self.transport(layout.pill_width, layout.pill_height, window, cx)),
            );
        } else {
            self.seek = None;
        }
        if !self.hidden {
            // Both panels shrink and scroll above their own toolbar.
            stage = stage.child(
                div()
                    .absolute()
                    .bottom(px(layout.tools_bottom - 5.0 * (1.0 - visible)))
                    .opacity(visible)
                    .left(px(layout.tools_offset))
                    .right_0()
                    .mx_auto()
                    .w(px(layout.pill_width))
                    .max_w(gpui_kit::relative(0.96))
                    .max_h((area.height - px(layout.tools_bottom + 8.0)).max(px(50.0)))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .items_center()
                    .on_mouse_down_out(cx.listener(|view, _, window, cx| {
                        if view.choosing {
                            // An outside click should leave focus with the clicked control.
                            view.choosing = false;
                            view.reveal(window, cx);
                            cx.notify();
                        }
                    }))
                    .children(
                        self.chooser(cx)
                            .or_else(|| self.options_panel(window, cx))
                            .map(|panel| {
                                div()
                                    .relative()
                                    .top(px(8.0 * panel_left))
                                    .opacity(1.0 - 0.65 * panel_left)
                                    .flex()
                                    .flex_col()
                                    .min_h_0()
                                    .w_full()
                                    .child(panel)
                            }),
                    )
                    .child(self.controls(full, layout.pill_width < 396.0, layout.pill_height, cx)),
            );
        }
        let stage = backdrop.child(stage);
        if full {
            let viewport = window.viewport_size();
            // Draw over the rail and player bar without changing the layout of the shell beneath.
            deferred(
                anchored()
                    .position(Point::default())
                    .child(stage.w(viewport.width).h(viewport.height)),
            )
            .into_any_element()
        } else {
            stage.into_any_element()
        }
    }
}

/// The page can be much narrower than the window. Fit the round disc inside the ring and keep the chosen gap
/// between the disc edge and the inner start of the bars at every bass level.
fn center_art(style: Kind, id: Option<CoverId>, hole: f32, art_gap: u16) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let bass = au_ui_kit::visualizer::art_bass(window, cx);
            let bar_r = bounds.size.width.min(bounds.size.height) * style.art_radius(hole, bass);
            let snug = if style == Kind::Halo { 1.0 } else { 0.96 };
            let share = snug - 0.40 * (f32::from(art_gap.min(100)) / 100.0);
            let side = bar_r * 2.0 * share;
            let center = bounds.center();
            let origin = point(center.x - side * 0.5, center.y - side * 0.5);
            let sample = bounds.size.width.min(bounds.size.height) * style.art_radius(hole, 0.0) * 2.0 * share;
            let mut art = cover(id, side).sample_at(sample).round(side * 0.5).into_any_element();
            let _ = art.prepaint_as_root(origin, size(side, side).into(), window, cx);
            art
        },
        |_, mut art, window, cx| art.paint(window, cx),
    )
    .absolute()
    .inset_0()
}
