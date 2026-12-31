//! Rendering of the desktop and phone player strips.

use au_contracts::engine::PlayStatus;
use au_contracts::nav::RouteKind;
use au_ui_kit::controls::{ContextMenuExt as _, PopupMenu, hover_response};
use au_ui_kit::motion::Category;
use au_ui_kit::track_list::Menu;
use au_ui_kit::{ROOT_FONT_SIZE, Tokens};
use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement, Render,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div, px,
};

use super::layout::{BarButton, BarLayout, BarStyle};
use super::parts::{
    BarView, MenuSnapshot, PageAction, build_bar_menu, classic_seek, cover_art, edge_seek, elapsed_time, like_button,
    mini_button, more_button, next_button, output_button, play_button, previous_button, repeat_button, right_time,
    shuffle_button, sleep_button, speed_button, track_meta, volume_control,
};
use super::state::PlayerBar;

fn text_scale(window: &Window) -> f32 {
    f32::from(window.rem_size()) / f32::from(ROOT_FONT_SIZE)
}

impl PlayerBar {
    pub(crate) fn inset(&self, phone: bool) -> f32 {
        match (self.floating(), phone) {
            (false, _) => 0.,
            (true, true) => 8.,
            (true, false) => 16.,
        }
    }

    pub(crate) fn height(&self, phone: bool, window: &Window) -> f32 {
        // Preserve the control hit areas at small sizes. On phones the metadata
        // and the seek labels stack, while on desktop they share the same row.
        let extra = (text_scale(window) - 1.).max(0.);
        if phone {
            72. + 60. * extra
        } else {
            let lines = if self.layout.style == BarStyle::Compact { 1. } else { 2. };
            self.layout.style.height() + lines * 20. * extra
        }
    }
}

impl Render for PlayerBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.observe_visibility(window, cx);
        let tokens = *Tokens::get(cx);
        let slice = self.ui.engine.slices().playback.borrow().clone();
        let queue = self.ui.engine.slices().queue.borrow().clone();
        let now = self.ui.engine.mono_ms();
        let position = self.position(&slice, now);
        self.sync_sliders(slice.as_ref(), position, window, cx);
        self.schedule_tick(slice.as_ref(), position, now, window, cx);

        let viewport = f32::from(window.viewport_size().width);
        let phone = viewport < 720.0;
        let width = if self.floating() {
            self.frame_width - 2. * self.inset(phone) - 2. // Both 1 px borders.
        } else {
            viewport
        };
        let roomy = width >= 1100.0;
        let still = !window.is_visible() || self.ui.engine.slices().theme.borrow().reduce_motion;
        let reduce_motion = still || !Category::Player.enabled(cx);
        let loading = matches!(slice.status, PlayStatus::Loading | PlayStatus::Buffering);
        let failed = slice.status == PlayStatus::Failed;
        let playing = matches!(slice.status, PlayStatus::Playing | PlayStatus::Buffering);
        let has_track = slice.track.is_some();
        let song_left = self.song_motion(&slice, !reduce_motion, window, cx);

        let height = self.height(phone, window);
        let tight = phone && width < 380.;
        let time_width = if slice.duration_ms >= 3_600_000 { 64. } else { 48. } * text_scale(window);
        let view = BarView {
            time_width,
            show_like: self.layout.shows(BarButton::Like) && !tight,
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
            static_loading: still || !Category::Loading.enabled(cx),
            song_left,
            seek: &self.seek,
            volume: &self.volume,
            seek_hovered: self.seek_hovered,
            edge_focus: &self.edge_focus,
            page: self.ui.nav.current(cx).kind,
        };

        if phone {
            return render_phone(&view, height, tight, window, cx);
        }

        let style = self.layout.style;
        let inner_w = width - 32.0;
        // Keep the transport centred and send extras to More once the centre reaches its minimum.
        let mut side_target = if roomy { 284. } else { 212. };
        if self.layout.shows(BarButton::Visualizer) {
            side_target += BarButton::Visualizer.extra_width();
        }
        // Floating keeps its time labels below the transport, leaving more room for narrow side controls.
        let min_centre = match style {
            BarStyle::Floating => 264.,
            BarStyle::Classic => 304.,
            BarStyle::Line | BarStyle::Compact => 304. + 2. * (time_width - 48.).max(0.),
        };
        let centre_w = (inner_w - 2. * side_target).clamp(min_centre, 560.0);
        let side_w = ((inner_w - centre_w) * 0.5).max(0.0);
        let (shown_extras, overflow_extras) = partition_extras(&self.layout, roomy, side_w);
        let menu_snapshot = MenuSnapshot::from_view(&view, overflow_extras);

        let left = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .child(song_group(&view, false, roomy, window, cx));

        let right = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_end()
            .gap(px(super::layout::EXTRA_GAP))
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
            .h(px(height))
            .flex_shrink_0()
            .bg(tokens.surface)
            .px(px(16.));

        bar = if self.floating() {
            bar.rounded(px(20.)).border_1().shadow_md()
        } else {
            bar.border_t_1()
        };

        bar = match style {
            BarStyle::Classic | BarStyle::Floating => {
                let transport = transport_row(&view, None, None, window, cx);
                let seek_row = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(elapsed_time(&view))
                    .child(classic_seek(&view))
                    .child(right_time(&view));
                let centre = div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .w(px(centre_w))
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .child(transport)
                    .child(seek_row);
                bar.child(left).child(centre).child(right)
            }
            BarStyle::Line | BarStyle::Compact => {
                let edge = if style == BarStyle::Line { 3. } else { 2. };
                let centre = div()
                    .flex()
                    .flex_shrink_0()
                    .w(px(centre_w))
                    .items_center()
                    .justify_center()
                    .child(transport_row(
                        &view,
                        Some(elapsed_time(&view)),
                        Some(right_time(&view)),
                        window,
                        cx,
                    ));
                bar.pt(px(edge))
                    .child(edge_seek(&view, edge, window, cx))
                    .child(left)
                    .child(centre)
                    .child(right)
            }
        };

        bar.border_color(tokens.border)
            .context_menu(move |menu, window, cx| build_bar_menu(menu, &menu_snapshot, window, cx))
            .into_any_element()
    }
}

/// The hover surface owns the click, including the gaps between the song and the heart.
fn song_group(
    view: &BarView<'_>,
    phone: bool,
    roomy: bool,
    window: &mut Window,
    cx: &mut Context<PlayerBar>,
) -> AnyElement {
    let compact = view.layout.style == BarStyle::Compact;
    let pad = if phone { 2. } else { 4. };
    let nav = view.ui.nav.clone();
    let mut group = div()
        .id("shell-now-playing")
        .flex()
        .min_w_0()
        .items_center()
        .p(px(pad))
        .gap(px(if phone {
            6.
        } else if compact {
            8.
        } else {
            12.
        }))
        .rounded(px(if phone || compact { 10. } else { 14. }))
        .cursor_pointer()
        .on_click(move |event, _, cx| {
            // A release after dragging can still land inside this wide hit target.
            if cx.has_active_drag()
                || matches!(event, ClickEvent::Mouse(mouse) if (mouse.up.position - mouse.down.position).magnitude() > 2.)
            {
                return;
            }
            nav.go(crate::nav::route(RouteKind::Player), cx);
        })
        .children(now_playing(view, phone, roomy));
    group = if phone {
        // The phone strip already has vertical padding around the artwork.
        group.flex_1().my(px(-pad))
    } else {
        group.w_full().max_w(px(if roomy { 320. } else { 248. }))
    };
    if view.show_like {
        group = group.child(
            div()
                .ml_auto()
                .flex_shrink_0()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(like_button(view)),
        );
    }
    if view.has_track {
        let (hover, update) = hover_response("shell-song-hover".into(), window, cx);
        let tint = view.tokens.accent_tint(view.tokens.ink, 0.22);
        group = group.on_hover(update).bg(tint.opacity(0.085 * hover));
    }
    group.test_support().into_any_element()
}

/// Separate triggers leave the gap and the neighbouring controls to the bar's menu.
fn now_playing(view: &BarView<'_>, phone: bool, roomy: bool) -> [AnyElement; 2] {
    let style = view.layout.style;
    let (size, radius) = if phone {
        (40.0, 6.0)
    } else {
        (style.cover_size(), style.cover_radius())
    };
    let cover = cover_art(view, size, radius);
    let meta = track_meta(view, !phone && style == BarStyle::Compact, phone, roomy);
    let Some(track) = &view.slice.track else {
        return [cover, meta];
    };
    let song = Menu::for_track(track, view.ui);
    let open = move |menu, window: &mut Window, cx: &mut Context<PopupMenu>| song.clone().apply(menu, window, cx);
    let cover = div().id("bar-cover-menu").flex_shrink_0().child(cover);
    let meta = div().id("bar-meta-menu").flex().min_w_0().child(meta);
    let meta = if phone { meta.flex_1() } else { meta };
    [
        cover.context_menu(open.clone()).into_any_element(),
        meta.context_menu(open).into_any_element(),
    ]
}

fn render_phone(
    view: &BarView<'_>,
    height: f32,
    tight: bool,
    window: &mut Window,
    cx: &mut Context<PlayerBar>,
) -> AnyElement {
    // Every enabled utility that has no direct button stays in the same
    // keyboard-accessible menu as on desktop, including queue modes.
    let overflow = BarButton::ALL
        .into_iter()
        .filter(|&button| {
            view.layout.shows(button)
                && button != BarButton::Visualizer
                && !(button == BarButton::Like && view.show_like)
        })
        .collect();
    let menu_snapshot = MenuSnapshot::from_view(view, overflow);
    let skip_size = if tight { 32. } else { 40. };
    let mut transport = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(if tight { 4. } else { 6. }))
        .child(previous_button(view, skip_size))
        .child(play_button(view, 40.0, window, cx))
        .child(next_button(view, skip_size));
    if view.layout.shows(BarButton::Visualizer) {
        transport = transport.child(PageAction::VISUALIZER.button(view));
    }
    let top = div()
        .flex()
        .items_center()
        .gap_2()
        .child(song_group(view, true, false, window, cx))
        .child(transport.child(more_button(menu_snapshot.clone())));
    let seek_group = div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(elapsed_time(view))
        .child(classic_seek(view))
        .child(right_time(view));

    let bar = div()
        .id("shell-player-bar")
        .test_support()
        .flex()
        .flex_col()
        .items_stretch()
        .w_full()
        .h(px(height))
        .flex_shrink_0()
        .gap(px(4.))
        .py(px(4.))
        .bg(view.tokens.surface)
        .border_color(view.tokens.border)
        .child(top)
        .child(seek_group);
    let bar = if view.layout.style == BarStyle::Floating {
        bar.px(px(6.)).rounded(px(14.)).border_1().shadow_md()
    } else {
        bar.px(px(12.)).border_t_1()
    };
    bar.context_menu(move |menu, window, cx| build_bar_menu(menu, &menu_snapshot, window, cx))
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
    // Keep the time labels clear of the transport at the minimum centre width.
    let gap = px(if left_time.is_some() { 6. } else { 8. });
    let mut left_side = div().flex().flex_1().min_w_0().items_center().justify_end().gap(gap);
    if let Some(time) = left_time {
        left_side = left_side.child(time);
    }
    if view.layout.shows(BarButton::Shuffle) {
        left_side = left_side.child(shuffle_button(view, btn_size));
    }
    left_side = left_side.child(previous_button(view, btn_size));

    let mut right_side = div().flex().flex_1().min_w_0().items_center().justify_start().gap(gap);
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
        .gap(gap)
        .child(left_side)
        .child(play_button(view, play_size, window, cx))
        .child(right_side)
        .into_any_element()
}

fn partition_extras(layout: &BarLayout, roomy: bool, side_w: f32) -> (Vec<BarButton>, Vec<BarButton>) {
    let more_w = super::layout::EXTRA_BUTTON;
    let budget = (side_w - more_w).max(0.0);
    let mut used = 0.0;
    let mut shown = Vec::new();
    let mut overflow = Vec::new();
    for button in BarButton::EXTRAS {
        if !layout.shows(button) {
            continue;
        }
        let allowed_narrow = roomy || matches!(button, BarButton::Volume | BarButton::Queue | BarButton::Visualizer);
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
        BarButton::Queue => PageAction::QUEUE.button(view),
        BarButton::Lyrics => PageAction::LYRICS.button(view),
        BarButton::Visualizer => PageAction::VISUALIZER.button(view),
        BarButton::Speed => speed_button(view),
        BarButton::Sleep => sleep_button(view),
        BarButton::Mini => mini_button(view),
        _ => div().into_any_element(),
    }
}
