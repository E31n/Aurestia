//! The stage uses its own measured area. Opening the sidebar can change it without resizing the window.

use std::sync::{Arc, Weak};

use au_contracts::ids::CoverId;
use au_ui_kit::Tokens;
use au_ui_kit::backdrop::{self, veil};
use au_ui_kit::cover::cover;
use au_ui_kit::motion::{Category, Preset, Reveal};
use au_ui_kit::visualizer::{Kind, spectrum};
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Render, RenderImage, Size,
    Styled as _, TestSupportExt as _, Window, anchored, canvas, deferred, div, point, px, size,
};

use super::{Visualizer, overlay, transport};

#[derive(Default)]
pub(super) struct Scene {
    measured: Option<Size<Pixels>>,
    pub song: Reveal,
    style: Reveal,
    previous: Option<Kind>,
    backdrop: Weak<RenderImage>,
    album: Reveal,
    panel: Reveal,
    open_panel: Option<bool>,
}

impl Scene {
    pub fn switch(&mut self, style: Kind) {
        self.previous = Some(style);
        self.style.advance();
    }

    fn backdrop(&mut self, window: &mut Window, cx: &mut App) -> f32 {
        backdrop::sync(window, cx);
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

pub(super) struct Layout {
    pub scale: f32,
    top: f32,
    bottom: f32,
    controls: f32,
    pub lyric_height: f32,
    pub width: f32,
    pill_width: f32,
    pill_height: f32,
    tools_bottom: f32,
    margin: f32,
    split: f32,
}

impl Layout {
    fn new(area: Size<Pixels>, full: bool, prefs: &super::Prefs) -> Self {
        let width = area.width.as_f32();
        let height = area.height.as_f32();
        let scale = ((width - 480.0) / 920.0).min((height - 360.0) / 450.0).clamp(0.0, 1.0);
        let short = height < 360.0;
        let margin = if height < 440.0 { 6.0 } else { 16.0 };
        let pill_height = if short { 42.0 } else { 50.0 };
        let spacing = pill_height + if short { 4.0 } else { 8.0 };
        let paired = full && width >= 620.0;
        let pill_width = if paired { (width - 40.0) * 0.5 } else { width * 0.96 }.min(420.0);
        let split = if paired { pill_width + 12.0 } else { 0.0 };
        let tools_bottom = margin + if full && !paired { spacing } else { 0.0 };
        let controls = tools_bottom + spacing;
        let top = if prefs.info { 88.0 + 48.0 * scale } else { 16.0 };
        // Only preferences and the available area set the coordinate system.
        // A missing document, an interlude and idle controls all use it unchanged.
        let limit = (height * 0.5 - 20.0).max(0.0);
        let lyric_height = if prefs.lyrics {
            (height * 0.16).clamp(76.0, 144.0).min((limit - controls).max(0.0))
        } else {
            0.0
        };
        let (top, bottom) = if prefs.lyrics {
            let inset = top.max(controls + lyric_height).min(limit);
            (inset, inset)
        } else if full && prefs.keep_playback {
            (top, margin + spacing)
        } else if full {
            (top, 16.0)
        } else {
            (top, controls)
        };
        Self {
            scale,
            top,
            bottom,
            controls,
            lyric_height,
            width,
            pill_width,
            pill_height,
            tools_bottom,
            margin,
            split,
        }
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

    fn painting(&self, style: Kind, motion: bool) -> impl IntoElement + use<> {
        let setup = self.prefs.setup(style);
        let hole = f32::from(setup.look.hole) / 100.0;
        let mut picture = div().relative().size_full().child(spectrum(
            style
                .with(setup.look)
                .center_baseline(self.prefs.lyrics)
                .gradient(self.gradient)
                .rotate(setup.rotate && motion),
            setup.bars,
            f32::from(setup.gain) / 100.0,
            None,
        ));
        if style.around_art() {
            let playback = self.ui.engine.slices().playback.borrow();
            picture = picture.child(center_art(
                playback.track.as_ref().and_then(|t| t.cover),
                hole,
                setup.art_gap,
            ));
        }
        picture
    }
}

impl Render for Visualizer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let full = window.is_fullscreen();
        if !full && !self.prefs.watermark {
            self.timeout = None;
            self.hidden = false;
            self.dimming = false;
        } else if !self.hidden && self.timeout.is_none() && self.options.is_none() && !self.choosing {
            self.reveal(window, cx);
        }
        let tokens = *Tokens::get(cx);
        let mut stage = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .occlude()
            .on_mouse_move(cx.listener(|view, _, window, cx| view.reveal(window, cx)))
            .on_any_mouse_down(cx.listener(|view, _, window, cx| view.reveal(window, cx)));
        if self.prefs.blurred_background {
            let album = self.scene.backdrop(window, cx);
            stage = stage.child(
                div()
                    .id("visualizer-backdrop")
                    .test_support()
                    .absolute()
                    .inset_0()
                    .opacity(1.0 - 0.62 * album)
                    .child(veil().detailed()),
            );
        }

        let motion = Category::Visualizer.enabled(cx);
        let area = if full {
            window.viewport_size()
        } else {
            stage = stage.child(self.measure(cx));
            self.scene.measured.unwrap_or_else(|| window.viewport_size())
        };
        let layout = Layout::new(area, full, &self.prefs);
        let lyric = if layout.lyric_height >= 20.0 {
            overlay::lyric(&self.ui, &layout, &tokens, &mut self.lyric_width, window, cx)
        } else {
            None
        };
        let song = self
            .scene
            .song
            .remaining("visualizer-song", Preset::Smooth, motion, window, cx);
        let info = self
            .details
            .as_ref()
            .filter(|_| self.prefs.info)
            .map(|details| details.draw(&tokens, &layout, song));
        let previous = self
            .scene
            .style
            .remaining("visualizer-style", Preset::Snappy, motion, window, cx);
        let mut picture = div().relative().size_full();
        if previous > 0.005
            && let Some(style) = self.scene.previous
        {
            picture = picture.child(
                div()
                    .id("visualizer-outgoing")
                    .absolute()
                    .inset_0()
                    .opacity(previous)
                    .child(self.painting(style, motion)),
            );
        } else {
            self.scene.previous = None;
        }
        picture = picture.child(
            div()
                .absolute()
                .inset_0()
                .opacity(1.0 - previous)
                .child(self.painting(self.style, motion)),
        );
        if info.is_some() {
            stage = stage.child(overlay::top_scrim(&tokens));
        }
        if self.prefs.lyrics || self.prefs.watermark {
            stage = stage.child(overlay::bottom_scrim(&tokens));
        }
        stage = stage.child(
            div()
                .id("visualizer-picture")
                .test_support()
                .absolute()
                .left_0()
                .right_0()
                .top(px(layout.top))
                .bottom(px(layout.bottom))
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
            let above = full && self.prefs.keep_playback && layout.split == 0.0;
            let bottom = layout.margin + if above { layout.pill_height + 12.0 } else { 10.0 };
            stage = stage.child(transport::watermark(&tokens, layout.scale, bottom, 1.0 - visible));
        }
        if full && (!self.hidden || self.prefs.keep_playback) {
            let opacity = if self.prefs.keep_playback { 1.0 } else { visible };
            stage = stage.child(
                div()
                    .absolute()
                    .left(px(layout.split))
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
                    .left_0()
                    .right(px(layout.split))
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
                            view.toggle_chooser(window, cx);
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
fn center_art(id: Option<CoverId>, hole: f32, art_gap: u16) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let bass = if !Category::Visualizer.enabled(cx) {
                0.0
            } else {
                au_ui_kit::visualizer::bass(cx)
            };
            let bar_r = bounds.size.width.min(bounds.size.height) * (0.24 + bass * 0.03) * hole;
            let share = 0.96 - 0.40 * (f32::from(art_gap.min(100)) / 100.0);
            let side = bar_r * 2.0 * share;
            let center = bounds.center();
            let origin = point(center.x - side * 0.5, center.y - side * 0.5);
            let mut art = cover(id, side).round(side * 0.5).into_any_element();
            let _ = art.prepaint_as_root(origin, size(side, side).into(), window, cx);
            art
        },
        |_, mut art, window, cx| art.paint(window, cx),
    )
    .absolute()
    .inset_0()
}
