//! The handles edit individual bands. The line is the combined filter without the preamp, which has a slider of its own.

use au_contracts::audio::{EqBand, EqCurve};
use au_ui_kit::visualizer::{Kind, spectrum};
use au_ui_kit::{Tokens, t};
use gpui_kit::{
    AnyElement, Bounds, Context, HitboxBehavior, InteractiveElement as _, IntoElement as _, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, PathBuilder, Pixels, Point, Role, ScrollEvent,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, TouchDragEvent, TouchPhase,
    Window, canvas, div, linear_color_stop, linear_gradient, point, px, relative,
};

use super::Sound;

const GRID: [(f32, &str); 5] = [
    (60.0, "60"),
    (250.0, "250"),
    (1000.0, "1k"),
    (4000.0, "4k"),
    (12_000.0, "12k"),
];

fn hz(x: f32) -> f32 {
    20.0 * 1000.0_f32.powf(x.clamp(0.0, 1.0))
}

fn x(hz: f32) -> f32 {
    ((hz / 20.0).log10() / 3.0).clamp(0.0, 1.0)
}

fn y(db: f32) -> f32 {
    (0.5 - db / 30.0).clamp(0.0, 1.0)
}

/// Logarithmically spaced (Hz, dB) pairs for the trace, clipping estimate and comparison.
pub fn response_plot(curve: &EqCurve, rate: u32) -> Vec<(f32, f32)> {
    let freqs: Vec<_> = (0..=1024).map(|i| hz(i as f32 / 1024.0)).collect();
    let db = au_dsp::eq::response(curve, &freqs, rate);
    freqs.into_iter().zip(db).collect()
}

fn paint(points: &[(f32, f32)], bounds: Bounds<Pixels>, t: Tokens, window: &mut Window) {
    let at = |u: f32, v: f32| {
        point(
            bounds.origin.x + bounds.size.width * u,
            bounds.origin.y + bounds.size.height * v,
        )
    };
    let mut fill = PathBuilder::fill();
    let mut line = PathBuilder::stroke(px(2.0));
    fill.move_to(at(0.0, 1.0));
    for (i, &(freq, db)) in points.iter().enumerate() {
        let pos = at(x(freq), y(db));
        fill.line_to(pos);
        if i == 0 {
            line.move_to(pos);
        } else {
            line.line_to(pos);
        }
    }
    fill.line_to(at(1.0, 1.0));
    fill.close();
    if let Ok(path) = fill.build() {
        let top = linear_color_stop(t.accent.opacity(0.17), 0.0);
        let bottom = linear_color_stop(t.accent.opacity(0.01), 1.0);
        window.paint_path(path, linear_gradient(180.0, top, bottom));
    }
    if let Ok(path) = line.build() {
        window.paint_path(path, t.accent);
    }
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
    index: usize,
    start: Point<Pixels>,
    band: EqBand,
}

fn readout(band: EqBand) -> SharedString {
    t!(
        "sound.band-value",
        hz = format!("{:.1}", band.freq_hz).trim_end_matches(".0").to_owned(),
        db = format!("{:+.1}", band.gain_db),
        q = format!("{:.2}", band.q),
    )
}

impl Sound {
    fn move_band(&mut self, bounds: Bounds<Pixels>, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(Drag { index, start, band }) = self.drag else {
            return;
        };
        let delta = pos - start;
        let dx = f32::from(delta.x) / f32::from(bounds.size.width).max(1.0);
        let dy = f32::from(delta.y) / f32::from(bounds.size.height).max(1.0);
        if dx == 0.0 && dy == 0.0 && self.curve.bands[index] == band {
            return;
        }
        let mut updated = band;
        updated.on = true;
        updated.freq_hz = hz(x(band.freq_hz) + dx);
        updated.gain_db = (band.gain_db - dy * 30.0).clamp(-15.0, 15.0);
        if self.curve.bands[index] != updated {
            self.curve.bands[index] = updated;
            self.edit(true, cx);
        }
    }

    fn key(&mut self, index: usize, key: &str, shift: bool, cx: &mut Context<Self>) -> bool {
        let mut band = self.curve.bands[index];
        band.on = true;
        let step = match key {
            "right" | "up" => 1.0,
            "left" | "down" => -1.0,
            "delete" | "backspace" => {
                self.curve.bands[index] = EqCurve::flat().bands[index];
                self.edit(false, cx);
                return true;
            }
            _ => return false,
        };
        if shift {
            band.q = (band.q + step * 0.1).clamp(0.1, 20.0);
        } else if matches!(key, "right" | "left") {
            band.freq_hz = (band.freq_hz * 2.0_f32.powf(step / 12.0)).clamp(20.0, 20_000.0);
        } else {
            band.gain_db = (band.gain_db + step * 0.5).clamp(-15.0, 15.0);
        }
        self.curve.bands[index] = band;
        self.edit(false, cx);
        true
    }

    fn touch(&mut self, event: &TouchDragEvent, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let start = event.start_position;
        if event.phase == TouchPhase::Started {
            // On narrow screens the 44 px targets overlap. Choose the nearest centre.
            let local = start - bounds.origin;
            let nearest = self
                .curve
                .bands
                .iter()
                .enumerate()
                .take(10)
                .filter_map(|(i, b)| {
                    let dx = f32::from(local.x - bounds.size.width * x(b.freq_hz));
                    let dy = f32::from(local.y - bounds.size.height * y(b.gain_db));
                    (dx.abs() <= 22.0 && dy.abs() <= 22.0).then_some((i, dx * dx + dy * dy))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((index, _)) = nearest else { return };
            window.prevent_default();
            self.handles[index].focus(window, cx);
            self.drag = Some(Drag {
                index,
                start,
                band: self.curve.bands[index],
            });
        }
        let Some(drag) = self.drag.filter(|drag| drag.start == start) else {
            return;
        };
        cx.stop_propagation();
        if event.phase == TouchPhase::Cancelled {
            self.curve.bands[drag.index] = drag.band;
            self.edit(true, cx);
        } else {
            self.move_band(bounds, event.position, cx);
        }
        if matches!(event.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.drag = None;
        }
        cx.notify();
    }

    fn canvas(&self, plot: Vec<(f32, f32)>, cx: &Context<Self>) -> AnyElement {
        let t = *Tokens::get(cx);
        let view = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds.dilate(px(22.0)), HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                paint(&plot, bounds, t, window);
                // Capture outside the plot as well, including the release beyond its edge.
                let moving = view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() && event.pressed_button == Some(MouseButton::Left) {
                        let _ = moving.update(cx, |view, cx| view.move_band(bounds, event.position, cx));
                    }
                });
                let release = view.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        let _ = release.update(cx, |view, cx| {
                            if view.drag.is_some() {
                                view.move_band(bounds, event.position, cx);
                                view.drag = None;
                                cx.notify();
                            }
                        });
                    }
                });
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if phase.bubble()
                        && (event.phase != TouchPhase::Started
                            || (!window.default_prevented() && hitbox.is_hovered_at(event.start_position, window)))
                    {
                        let _ = view.update(cx, |view, cx| view.touch(event, bounds, window, cx));
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    fn handle(&self, i: usize, band: EqBand, window: &Window, cx: &Context<Self>) -> AnyElement {
        let t = *Tokens::get(cx);
        let focused = self.handles[i].is_focused(window);
        let active = self.drag.map_or(focused, |drag| drag.index == i);
        let u = x(band.freq_hz);
        let v = y(band.gain_db);
        let value = readout(band);
        let target = div()
            .id(("sound-band", i))
            .key_context("Input mode=range EqBand")
            .test_support()
            .absolute()
            .left(px(-22.0))
            .top(px(-22.0))
            .size(px(44.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .track_focus(&self.handles[i])
            .tab_index(0)
            .rounded_full()
            .border_2()
            .border_color(t.focus.opacity(0.0))
            .focus_visible(move |style| style.border_color(t.focus))
            .role(Role::Slider)
            .aria_label(t!("sound.band", number = (i + 1).to_string()))
            .aria_value(value.clone())
            .aria_description(t!("sound.keys"))
            .aria_numeric_value(f64::from(band.gain_db))
            .aria_min_numeric_value(-15.0)
            .aria_max_numeric_value(15.0)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                    view.handles[i].focus(window, cx);
                    if event.click_count >= 2 {
                        view.drag = None;
                        view.key(i, "delete", false, cx);
                    } else {
                        view.drag = Some(Drag {
                            index: i,
                            start: event.position,
                            band: view.curve.bands[i],
                        });
                        cx.notify();
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .on_scroll(cx.listener(move |view, event: &ScrollEvent, window, cx| {
                let dy = f32::from(event.delta.pixel_delta(px(20.0)).y);
                if dy != 0.0 {
                    view.handles[i].focus(window, cx);
                    view.key(i, if dy > 0.0 { "up" } else { "down" }, true, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                let stroke = &event.keystroke;
                let modifiers = stroke.modifiers;
                if !modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                    && view.key(i, &stroke.key, modifiers.shift, cx)
                {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .rounded_full()
                    .size(px(if active { 20.0 } else { 14.0 }))
                    .border_2()
                    .border_color(if active { t.focus } else { t.accent })
                    .bg(if active || band.on {
                        t.accent_fill()
                    } else {
                        t.surface.into()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(6.0)).rounded_full().bg(t.surface)),
            );
        let mut anchor = div()
            .absolute()
            .left(relative(u))
            .top(relative(v))
            .size(px(0.0))
            .child(target);
        if active {
            // Align the same fraction of the readout and plot, even on the middle bands.
            const WIDTH: f32 = 200.;
            anchor = anchor.child(
                div()
                    .id("sound-band-value")
                    .test_support()
                    .absolute()
                    .left(px(-u * WIDTH))
                    .top(px(if v < 0.25 { 18.0 } else { -44.0 }))
                    .w(px(WIDTH))
                    .h(px(28.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.0))
                    .bg(t.accent_soft_fill())
                    .text_color(t.accent_soft_ink)
                    .text_size(px(12.0))
                    .child(value),
            );
        }
        anchor.into_any_element()
    }

    pub(super) fn graph(&self, plot: Vec<(f32, f32)>, window: &Window, cx: &Context<Self>) -> AnyElement {
        let t = *Tokens::get(cx);
        let mut area = div()
            .absolute()
            .inset(px(22.0))
            .text_size(px(11.0))
            .text_color(t.ink_muted)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(0.13)
                    .child(spectrum(Kind::Bars, 80, 1.0, Some([t.accent; 3]))),
            )
            .child(
                div()
                    .absolute()
                    .top(relative(0.5))
                    .w_full()
                    .h(px(1.0))
                    .bg(t.border_strong),
            )
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top(relative(0.5))
                    .mt(px(-28.0))
                    .child(t!("sound.zero")),
            )
            .child(
                div()
                    .absolute()
                    .left(px(-16.0))
                    .top(relative(1.0))
                    .child(t!("sound.hz")),
            );
        for (freq, label) in GRID {
            area = area.child(
                div()
                    .absolute()
                    .left(relative(x(freq)))
                    .h_full()
                    .w(px(1.0))
                    .bg(t.border)
                    .child(
                        div()
                            .absolute()
                            .top(relative(1.0))
                            .left(px(-20.0))
                            .w(px(40.0))
                            .text_center()
                            .child(label),
                    ),
            );
        }
        area = area.child(self.canvas(plot, cx));
        for (i, band) in self.curve.bands.iter().copied().enumerate().take(10) {
            area = area.child(self.handle(i, band, window, cx));
        }
        div()
            .id("sound-graph")
            .test_support()
            .relative()
            .w_full()
            .h(px(280.0))
            .flex_shrink_0()
            .child(area)
            .into_any_element()
    }
}
