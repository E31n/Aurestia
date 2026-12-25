//! Rendering of the classic, line, compact, floating and phone player strips.

use au_contracts::engine::PlayStatus;
use au_ui_kit::Tokens;
use au_ui_kit::controls::ContextMenuExt as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement, Render, Styled, TestSupportExt as _,
    Window, div, px,
};

use super::layout::{BarButton, BarLayout, BarStyle};
use super::parts::{
    BarView, MenuSnapshot, build_bar_menu, classic_seek, cover_art, edge_seek, elapsed_time, floating_shadow,
    like_button, lyrics_button, mini_button, mix, more_button, next_button, output_button, play_button,
    previous_button, queue_button, repeat_button, right_time, shuffle_button, sleep_button, speed_button, track_meta,
    volume_control,
};
use super::state::PlayerBar;

impl Render for PlayerBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.observe_visibility(window, cx);
        let tokens = *Tokens::get(cx);
        let slice = self.ui.engine.slices().playback.borrow().clone();
        let queue = self.ui.engine.slices().queue.borrow().clone();
        let now = self.ui.engine.mono_ms();
        let position = self.playhead.at(slice.as_ref(), now);
        self.sync_sliders(slice.as_ref(), position, window, cx);
        self.schedule_tick(slice.as_ref(), position, now, window, cx);
        self.sync_cover(slice.track.as_ref().and_then(|track| track.cover), cx);

        let width = f32::from(window.viewport_size().width);
        let phone = width < 720.0;
        let roomy = width >= 1100.0;
        let reduce_motion = cx.reduce_motion() || self.ui.engine.slices().theme.borrow().reduce_motion;
        let loading = matches!(slice.status, PlayStatus::Loading | PlayStatus::Buffering);
        let failed = slice.status == PlayStatus::Failed;
        let playing = matches!(slice.status, PlayStatus::Playing | PlayStatus::Buffering);
        let has_track = slice.track.is_some();

        let view = BarView {
            ui: &self.ui,
            weak: cx.weak_entity(),
            slice: slice.as_ref(),
            tokens: &tokens,
            layout: &self.layout,
            shuffle: queue.shuffle,
            repeat: queue.repeat,
            position,
            loading,
            failed,
            playing,
            has_track,
            reduce_motion,
            seek: &self.seek,
            volume: &self.volume,
            seek_hovered: self.seek_hovered,
            cover_path: self.cover_path.as_ref(),
        };

        let bg = if self.layout.tint {
            mix(tokens.surface, tokens.accent, 0.12)
        } else {
            tokens.surface
        };

        if phone {
            return render_phone(&view, bg, window, cx);
        }

        let style = self.layout.style;
        let floating = self.layout.floating;
        let inner_w = width - 32.0 - if floating { 24.0 } else { 0.0 };
        let centre_w = if roomy {
            (inner_w - 520.0).clamp(280.0, 560.0)
        } else {
            (inner_w - 388.0).clamp(280.0, 560.0)
        };
        let side_w = ((inner_w - centre_w) * 0.5).max(0.0);
        let (shown_extras, overflow_extras) = partition_extras(&self.layout, roomy, side_w);
        let menu_snapshot = MenuSnapshot::from_view(&view, overflow_extras);

        let cover_size = style.cover_size();
        let cover_radius = style.cover_radius();
        let mut left = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(if style == BarStyle::Compact { 8.0 } else { 12.0 }))
            .child(cover_art(&view, cover_size, cover_radius))
            .child(track_meta(&view, style == BarStyle::Compact, false, roomy));
        if self.layout.shows(BarButton::Like) {
            left = left.child(like_button(&view));
        }

        let right = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_end()
            .gap(px(2.0))
            .overflow_hidden()
            .children(shown_extras.into_iter().map(|button| extra_element(&view, button)))
            .child(more_button(menu_snapshot.clone()));

        let mut bar = div()
            .id("shell-player-bar")
            .test_support()
            .relative()
            .flex()
            .items_center()
            .w_full()
            .h(px(style.height()))
            .flex_shrink_0()
            .bg(bg)
            .px_4();

        bar = match style {
            BarStyle::Classic => {
                let transport = transport_row(&view, None, None, window, cx);
                let seek_row = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(elapsed_time(&view, Some(48.0)))
                    .child(classic_seek(&view))
                    .child(right_time(&view, Some(48.0)));
                let centre = div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .w(px(centre_w))
                    .items_center()
                    .justify_center()
                    .gap(px(2.0))
                    .child(transport)
                    .child(seek_row);
                bar.child(left).child(centre).child(right)
            }
            BarStyle::Line => {
                let centre = div()
                    .flex()
                    .flex_shrink_0()
                    .w(px(centre_w))
                    .items_center()
                    .justify_center()
                    .child(transport_row(
                        &view,
                        Some(elapsed_time(&view, Some(48.0))),
                        Some(right_time(&view, Some(48.0))),
                        window,
                        cx,
                    ));
                bar.pt(px(3.0))
                    .child(edge_seek(&view, 3.0))
                    .child(left)
                    .child(centre)
                    .child(right)
            }
            BarStyle::Compact => {
                let centre = div()
                    .flex()
                    .flex_shrink_0()
                    .w(px(centre_w))
                    .items_center()
                    .justify_center()
                    .child(transport_row(
                        &view,
                        Some(elapsed_time(&view, Some(44.0))),
                        Some(right_time(&view, Some(44.0))),
                        window,
                        cx,
                    ));
                bar.pt(px(2.0))
                    .child(edge_seek(&view, 2.0))
                    .child(left)
                    .child(centre)
                    .child(right)
            }
        };

        let bar = if floating {
            bar.rounded(px(16.0))
                .border_1()
                .border_color(tokens.border)
                .shadow(floating_shadow(&tokens))
                .overflow_hidden()
        } else {
            bar.border_t_1().border_color(tokens.border)
        };

        let bar = bar.context_menu(move |menu, window, cx| build_bar_menu(menu, &menu_snapshot, window, cx));
        if floating {
            div()
                .w_full()
                .flex_shrink_0()
                .p(px(12.0))
                .child(bar)
                .into_any_element()
        } else {
            bar.into_any_element()
        }
    }
}

fn render_phone(
    view: &BarView<'_>,
    bg: gpui_kit::Hsla,
    window: &mut Window,
    cx: &mut Context<PlayerBar>,
) -> AnyElement {
    let menu_snapshot = MenuSnapshot::from_view(view, Vec::new());
    let mut top = div()
        .flex()
        .items_center()
        .gap_2()
        .child(cover_art(view, 40.0, 6.0))
        .child(track_meta(view, false, true, false));
    if view.layout.shows(BarButton::Like) {
        top = top.child(like_button(view));
    }
    top = top.child(
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(previous_button(view, 32.0))
            .child(play_button(view, 40.0, window, cx))
            .child(next_button(view, 32.0)),
    );
    let seek_group = div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(elapsed_time(view, Some(48.0)))
        .child(classic_seek(view))
        .child(right_time(view, Some(48.0)));

    div()
        .id("shell-player-bar")
        .test_support()
        .flex()
        .flex_col()
        .items_stretch()
        .w_full()
        .h(px(72.0))
        .flex_shrink_0()
        .gap_1()
        .px_3()
        .py_1()
        .bg(bg)
        .border_t_1()
        .border_color(view.tokens.border)
        .child(top)
        .child(seek_group)
        .context_menu(move |menu, window, cx| build_bar_menu(menu, &menu_snapshot, window, cx))
        .into_any_element()
}

/// Symmetrical transport row so the play button stays at the exact centre of its container.
fn transport_row(
    view: &BarView<'_>,
    left_time: Option<AnyElement>,
    right_time_el: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<PlayerBar>,
) -> AnyElement {
    let play_size = if view.layout.style == BarStyle::Compact {
        34.0
    } else {
        40.0
    };
    let btn_size = if view.layout.style == BarStyle::Compact {
        28.0
    } else {
        32.0
    };
    let mut left_side = div().flex().flex_1().min_w_0().items_center().justify_end().gap_1();
    if let Some(time) = left_time {
        left_side = left_side.child(time);
    }
    if view.layout.shows(BarButton::Shuffle) {
        left_side = left_side.child(shuffle_button(view, btn_size));
    }
    left_side = left_side.child(previous_button(view, btn_size));

    let mut right_side = div().flex().flex_1().min_w_0().items_center().justify_start().gap_1();
    right_side = right_side.child(next_button(view, btn_size));
    if view.layout.shows(BarButton::Repeat) {
        right_side = right_side.child(repeat_button(view, btn_size));
    }
    if let Some(time) = right_time_el {
        right_side = right_side.child(time);
    }

    div()
        .w_full()
        .flex()
        .items_center()
        .gap_1()
        .child(left_side)
        .child(play_button(view, play_size, window, cx))
        .child(right_side)
        .into_any_element()
}

fn partition_extras(layout: &BarLayout, roomy: bool, side_w: f32) -> (Vec<BarButton>, Vec<BarButton>) {
    let more_w = 32.0;
    let budget = (side_w - more_w).max(0.0);
    let mut used = 0.0;
    let mut shown = Vec::new();
    let mut overflow = Vec::new();
    for button in BarButton::EXTRAS {
        if !layout.shows(button) {
            continue;
        }
        let allowed_narrow = roomy || matches!(button, BarButton::Volume | BarButton::Queue);
        let needed = button.extra_width();
        if allowed_narrow && used + needed <= budget + 0.5 {
            used += needed;
            shown.push(button);
        } else {
            overflow.push(button);
        }
    }
    (shown, overflow)
}

fn extra_element(view: &BarView<'_>, button: BarButton) -> AnyElement {
    match button {
        BarButton::Volume => volume_control(view),
        BarButton::Output => output_button(view),
        BarButton::Queue => queue_button(view),
        BarButton::Lyrics => lyrics_button(view),
        BarButton::Speed => speed_button(view),
        BarButton::Sleep => sleep_button(view),
        BarButton::Mini => mini_button(view),
        _ => div().into_any_element(),
    }
}
