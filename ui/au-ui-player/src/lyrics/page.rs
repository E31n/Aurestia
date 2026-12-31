//! Rendering for every lyrics state: loading, not found, instrumental, unsynced and synced lines.

use std::sync::Arc;

use au_contracts::engine::{LyricsIntent, LyricsSlice, PlayStatus, PlaybackSlice};
use au_contracts::lyrics::{Cursor, LyricLayers, LyricLine, LyricsDoc, LyricsOrigin, LyricsState, SyncLevel, Voice};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::backdrop::veil;
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, IconSized as _, Sizable as _, button, empty_state, icon_button, skeleton,
};
use au_ui_kit::motion::Category;
use au_ui_kit::sung_line::{JapaneseDictionaryPrompt, SungLook, styled_line};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Render, Role, ScrollEvent, ScrollHandle, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    div, point, px, text,
};

use super::LyricsView;
use super::dialogs;
use super::menu;
use super::metrics::{self, browse_line, frame_wait_ms, horizontal_pad, line_opacity};
use super::typography::Typography;

pub(super) fn layout_width(scroll: &ScrollHandle, window: &Window) -> f32 {
    let width = f32::from(scroll.bounds().size.width);
    if width > 1.0 {
        width
    } else {
        f32::from(window.viewport_size().width)
    }
}

impl Render for LyricsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.observe_visibility(window, cx);
        let tokens = *Tokens::get(cx);
        let slice = self.ui.engine.slices().lyrics.borrow().clone();
        let playback = self.ui.engine.slices().playback.borrow().clone();
        self.sync_slice(&slice, cx);

        let standalone = self.is_standalone(cx);
        let layout_width = layout_width(&self.scroll, window);
        let reduce_motion = !Category::Lyrics.enabled(cx) || !window.is_visible();
        let now = self.ui.engine.mono_ms();
        let position = self.playhead.at(playback.as_ref(), now);

        let visible = window.visibility().is_visible();
        let doc = slice.doc.clone();
        let cursor = match (&self.timing, slice.state, doc.as_deref()) {
            (Some(timing), LyricsState::Ready, Some(doc)) if doc.sync != SyncLevel::None => timing.at(position),
            _ => Cursor::default(),
        };

        let playing = playback.status == PlayStatus::Playing;
        let speed = f64::from(playback.dsp.speed);
        let wait_ms = if visible && playing && playback.duration_ms > 0 && slice.state == LyricsState::Ready {
            match (doc.as_deref(), self.timing.as_ref()) {
                (Some(doc), Some(timing)) => {
                    // Instant word highlights only need the next timing boundary.
                    let tick = if reduce_motion { Cursor::default() } else { cursor };
                    frame_wait_ms(doc, timing, position, slice.offset_ms, tick, speed)
                }
                _ => None,
            }
        } else {
            None
        };
        match wait_ms {
            Some(wait) => self.schedule_tick(wait, now, cx),
            None => self.cancel_tick(),
        }

        // A manual LRCLIB search can return choices without an automatic
        // match. Offer them before falling back to the empty state.
        let results = slice.track.is_some()
            && slice.track == playback.track.as_ref().map(|track| track.id)
            && slice.state != LyricsState::Loading
            && (self.manual_search || slice.doc.is_none())
            && slice.choices.iter().any(|choice| choice.found_as.is_some());
        let content = match slice.state {
            _ if results => self.render_results(&slice, &tokens),
            LyricsState::None if playback.track.is_none() => empty_state(
                IconName::MusicNote,
                t!("now_playing.empty-title"),
                t!("now_playing.empty-help"),
            )
            .into_any_element(),
            LyricsState::None if slice.track.is_some() && self.manual_search => {
                self.render_not_found("lyrics.not-found-help", &tokens)
            }
            LyricsState::None if slice.track.is_some() => self.render_not_found("lyrics.not-asked-help", &tokens),
            LyricsState::None | LyricsState::Loading => self.render_loading(&tokens, standalone, layout_width),
            LyricsState::NotFound => self.render_not_found("lyrics.not-found-help", &tokens),
            LyricsState::Instrumental => self.render_instrumental(&tokens),
            LyricsState::Ready => match doc {
                Some(doc) if !doc.lines.is_empty() => self.render_ready(
                    &doc,
                    cursor,
                    slice.layers,
                    &tokens,
                    standalone,
                    layout_width,
                    reduce_motion,
                    window,
                    cx,
                ),
                _ => self.render_not_found("lyrics.not-found-help", &tokens),
            },
            _ => self.render_loading(&tokens, standalone, layout_width),
        };

        let mut root = div()
            .id("lyrics-view")
            .test_support()
            .relative()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .text_color(tokens.ink);

        if standalone {
            root = root
                .bg(tokens.background)
                .child(veil())
                .pb(self.ui.nav.player_inset(cx));
        }

        let prompt = if slice.state == LyricsState::Ready && slice.layers.romanized && self.missing_japanese {
            cx.try_global::<JapaneseDictionaryPrompt>()
                .and_then(|prompt| (prompt.0)(cx))
        } else {
            None
        };
        let timing = slice
            .doc
            .as_deref()
            .filter(|d| d.sync != SyncLevel::None)
            .map(|_| self.timing_button(layout_width, &tokens, window, cx));
        root.child(self.render_header(timing, playback.as_ref(), &tokens, standalone, layout_width))
            .children((!results).then(|| self.source_controls(&slice, &tokens)).flatten())
            .children(prompt)
            .child(div().relative().flex_1().min_h_0().min_w_0().child(content))
            .children(self.practice.clone().map(|practice| {
                div()
                    .w_full()
                    .max_w(px(if standalone { 760.0 } else { 620.0 }))
                    .mx_auto()
                    .flex_shrink_0()
                    .p(px(12.0))
                    .child(practice)
            }))
            .into_any_element()
    }
}

impl LyricsView {
    fn source_controls(&self, slice: &LyricsSlice, tokens: &Tokens) -> Option<AnyElement> {
        if slice.state != LyricsState::Ready {
            return None;
        }
        let doc = slice.doc.as_deref()?;
        let is_online = |origin: &LyricsOrigin| matches!(origin, LyricsOrigin::Server { .. } | LyricsOrigin::Lrclib);
        let local = slice.choices.iter().find(|choice| !is_online(&choice.origin))?;
        let online = slice.choices.iter().find(|choice| is_online(&choice.origin));
        let mut row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .pb(px(6.0));
        if let Some(online) = online {
            for (id, label, choice) in [
                ("lyrics-source-local", t!("lyrics.source-local"), local),
                ("lyrics-source-online", t!("lyrics.source-online"), online),
            ] {
                let selected = is_online(&choice.origin) == is_online(&doc.origin);
                let key = choice.key.clone();
                let weak = self.weak.clone();
                let track = slice.track;
                let option = button(id, label).small();
                let option = if selected { option.primary() } else { option.ghost() };
                row = row.child(option.on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |view, cx| {
                        if !selected && view.track == track {
                            view.dispatch_lyrics(LyricsIntent::Select { key: key.clone() }, cx);
                        }
                    });
                }));
            }
        } else if self.manual_search {
            row = row.child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(t!("lyrics.search-no-match"))),
            );
        }
        let weak = self.weak.clone();
        let search = button("lyrics-search-online", t!("lyrics.search-online"))
            .small()
            .ghost()
            .icon(IconName::Search)
            .on_click(move |_, window, cx| dialogs::open_search(weak.clone(), window, cx));
        Some(row.child(search).into_any_element())
    }

    fn render_header(
        &self,
        timing: Option<AnyElement>,
        playback: &PlaybackSlice,
        tokens: &Tokens,
        standalone: bool,
        width: f32,
    ) -> AnyElement {
        let pad_x = horizontal_pad(standalone, width);
        let weak = self.weak.clone();
        let practising = self.practice.is_some();
        let practise = icon_button(
            "lyrics-practice",
            IconName::RepeatOneMinimalistic,
            if practising {
                t!("practice.close")
            } else {
                t!("practice.open")
            },
        )
        .sized(px(32.0), px(18.0))
        .rounded(px(999.0))
        .tooltip(if self.timing.is_some() {
            t!("practice.help")
        } else {
            t!("practice.help-plain")
        })
        .text_color(if practising { tokens.accent } else { tokens.ink_muted })
        .disabled(playback.track.is_none())
        .on_click(move |_, window, cx| {
            let _ = weak.update(cx, |view, cx| view.toggle_practice(window, cx));
        });
        let menu_btn = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.0))
            .children(timing)
            .child(practise)
            .child(menu::menu_button(self.weak.clone(), tokens));

        if !standalone {
            return div()
                .w_full()
                .flex_shrink_0()
                .id("lyrics-panel-header")
                .test_support()
                .pl(px(16.0))
                .pr(px(48.0))
                .min_h(px(56.0))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w_full()
                        .truncate()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text!(t!("lyrics.title"))),
                )
                .child(menu_btn)
                .into_any_element();
        }

        let mut heading = div()
            .id("lyrics-heading-block")
            .test_support()
            .flex_grow(1.0)
            .flex_shrink_0()
            .max_w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.0));
        if let Some(track) = playback.track.as_ref() {
            let artists = track
                .artists
                .iter()
                .map(|artist| artist.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            heading = heading.child(
                div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink)
                    .child(text!(id = "lyrics-track-title", track.title.clone())),
            );
            if !artists.is_empty() {
                heading = heading.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(id = "lyrics-track-artist", artists)),
                );
            }
        } else {
            heading = heading.child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink)
                    .child(text!(id = "lyrics-heading", t!("lyrics.title"))),
            );
        }

        div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .px(px(pad_x))
            .pt(px(16.0))
            .pb(px(10.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .flex_wrap()
            .child(heading)
            .child(menu_btn)
            .into_any_element()
    }

    fn render_loading(&self, tokens: &Tokens, standalone: bool, width: f32) -> AnyElement {
        let pad_x = horizontal_pad(standalone, width);
        let widths = [280.0_f32, 220.0, 310.0, 190.0, 260.0];
        let label = if self.manual_search {
            t!("lyrics.searching")
        } else {
            t!("lyrics.loading")
        };
        let mut col = div()
            .id("lyrics-loading")
            .test_support()
            .size_full()
            .px(px(pad_x))
            .py(px(32.0))
            .flex()
            .flex_col()
            .items_start()
            .justify_center()
            .gap(px(18.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(14.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(id = "lyrics-loading-label", label)),
            );
        for (idx, w) in widths.into_iter().enumerate() {
            let capped = w.min((width - pad_x * 2.0).max(120.0));
            col = col.child(div().id(("lyrics-skeleton", idx)).child(skeleton(px(capped), px(22.0))));
        }
        col.into_any_element()
    }

    fn render_results(&self, slice: &LyricsSlice, tokens: &Tokens) -> AnyElement {
        let mut list = div()
            .id("lyrics-search-results")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(16.0))
            .child(text!(t!("lyrics.search-results")));
        for (index, choice) in slice
            .choices
            .iter()
            .filter(|choice| choice.found_as.is_some())
            .enumerate()
        {
            let track = slice.track;
            let weak = self.weak.clone();
            let key = choice.key.clone();
            let sync = t!(metrics::sync_label_key(choice.sync));
            let label = choice.found_as.clone().unwrap_or_default();
            list = list.child(
                div()
                    .id(("lyrics-search-hit", index))
                    .test_support()
                    .tab_stop(true)
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .cursor_pointer()
                    .flex_shrink_0()
                    .rounded(px(10.0))
                    .bg(tokens.pressable(0.06))
                    .p(px(12.0))
                    .child(text!(label))
                    .child(div().text_size(px(12.)).text_color(tokens.ink_muted).child(text!(sync)))
                    .on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |view, cx| {
                            if view.track == track {
                                view.dispatch_lyrics(LyricsIntent::Select { key: key.clone() }, cx);
                            }
                        });
                    }),
            );
        }
        let search = self.weak.clone();
        let mut actions = div().flex().flex_shrink_0().gap(px(8.)).child(
            button("lyrics-search", t!("lyrics.search-action"))
                .icon(IconName::Search)
                .on_click(move |_, window, cx| dialogs::open_search(search.clone(), window, cx)),
        );
        if slice.doc.is_some() {
            let weak = self.weak.clone();
            actions = actions.child(
                button("lyrics-search-close", t!("lyrics.cancel")).on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |view, cx| {
                        view.manual_search = false;
                        cx.notify();
                    });
                }),
            );
        }
        list.child(actions).into_any_element()
    }

    fn render_not_found(&self, help: &'static str, tokens: &Tokens) -> AnyElement {
        let title = if self.manual_search {
            t!("lyrics.search-not-found")
        } else {
            t!("lyrics.not-found-title")
        };
        let weak_search = self.weak.clone();
        let search = button("lyrics-search", t!("lyrics.search-action"))
            .primary()
            .icon(IconName::Search)
            .on_click(move |_, window, cx| {
                dialogs::open_search(weak_search.clone(), window, cx);
            });

        let weak_paste = self.weak.clone();
        let paste = button("lyrics-paste", t!("lyrics.paste-action"))
            .icon(IconName::Pen)
            .on_click(move |_, window, cx| {
                dialogs::open_paste(weak_paste.clone(), window, cx);
            });

        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .pt(px(4.0))
            .text_color(tokens.ink)
            .child(search)
            .child(paste);

        div()
            .id("lyrics-not-found")
            .test_support()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .child(empty_state(IconName::ChatSquareQuote, title, t!(help)).action(actions))
            .into_any_element()
    }

    fn render_instrumental(&self, tokens: &Tokens) -> AnyElement {
        let nav = self.ui.nav.clone();
        div()
            .id("lyrics-instrumental")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .min_h(gpui_kit::relative(1.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(12.0))
                    .p(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(t!("lyrics.instrumental-title")))
                    .child(
                        button("lyrics-visualiser", t!("now_playing.open-visualiser"))
                            .icon(IconName::Soundwave)
                            .on_click(move |_, _, cx| {
                                nav.go(
                                    Route {
                                        kind: RouteKind::Visualizer,
                                        id: None,
                                        text: None,
                                    },
                                    cx,
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "keeps all frame inputs flat without a transient wrapper"
    )]
    fn render_ready(
        &mut self,
        doc: &Arc<LyricsDoc>,
        cursor: Cursor,
        layers: LyricLayers,
        tokens: &Tokens,
        standalone: bool,
        layout_width: f32,
        reduce_motion: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let synced = doc.sync != SyncLevel::None;
        let active_index = if synced {
            cursor.line.map(|line| line as usize)
        } else {
            None
        };
        let style = Typography::read(&self.ui.engine.slices().settings.borrow());
        let gap = style.gap(layout_width, standalone);
        let pad_x = horizontal_pad(standalone, layout_width);

        let measured = self.scroll.bounds().size;
        let container_height = f32::from(measured.height);
        let top_spacer = if synced && container_height > 1.0 {
            (container_height * 0.40).round()
        } else if synced {
            160.0
        } else {
            20.0
        };
        let bottom_spacer = if synced && container_height > 1.0 {
            (container_height * 0.55).round()
        } else {
            48.0
        };

        self.sync_scroll(active_index, synced, reduce_motion, window, cx);

        // Keep the actual row focused so assistive technology gets its label.
        // Only one row participates in Tab traversal, even for unsynced text.
        self.line_focus.resize_with(doc.lines.len(), || cx.focus_handle());
        let visible = self.scroll.top_item().saturating_sub(1).min(doc.lines.len() - 1);
        let entry = self
            .line_focus
            .iter()
            .position(|focus| focus.is_focused(window))
            .or(active_index.filter(|_| self.following))
            .unwrap_or(visible);
        for (index, focus) in self.line_focus.iter_mut().enumerate() {
            if focus.tab_stop != (index == entry) {
                *focus = focus.clone().tab_stop(index == entry);
            }
        }

        let weak_scroll = self.weak.clone();
        let mut scroller = div()
            .id("lyrics-scroll")
            .test_support()
            .key_context("Lyrics")
            .track_focus(&self.scroll_focus)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(px(gap))
            .px(px(pad_x))
            .on_scroll(move |_event: &ScrollEvent, _window, cx| {
                let _ = weak_scroll.update(cx, |view, cx| view.on_manual_scroll(cx));
            })
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let Some(current) = view.line_focus.iter().position(|focus| focus.is_focused(window)) else {
                    return;
                };
                let page = view.scroll.bottom_item().saturating_sub(view.scroll.top_item());
                if let Some(next) = browse_line(&event.keystroke.key, current, view.line_focus.len(), page) {
                    view.following = false;
                    view.pause_timer = None;
                    view.resume_from_y = None;
                    view.line_focus[next].focus(window, cx);
                    view.reveal_line(next);
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }
            }));

        // Direct children match indices in `ScrollHandle::bounds_for_item`:
        // 0 = top spacer, 1..=lines.len() = lyric lines, after = credits & bottom spacer.
        scroller = scroller.child(div().w_full().h(px(top_spacer)).flex_shrink_0());

        let has_active = active_index.is_some();
        for (index, line) in doc.lines.iter().enumerate() {
            let is_active = active_index == Some(index);
            let distance = match active_index {
                Some(active) => index as i64 - active as i64,
                None => 0,
            };
            let element = self.render_line(
                index,
                line,
                is_active,
                distance,
                synced,
                has_active,
                cursor,
                layers,
                layout_width,
                standalone,
                style,
                tokens,
            );
            scroller = scroller.child(element);
        }

        if !doc.credits.is_empty() {
            let mut credits = div()
                .id("lyrics-credits")
                .w_full()
                .pt(px(20.0))
                .flex()
                .flex_col()
                .gap(px(4.0));
            for (idx, credit) in doc.credits.iter().enumerate() {
                credits = credits.child(
                    div()
                        .id(("lyrics-credit", idx))
                        .text_size(px(12.0))
                        .text_color(tokens.ink_subtle)
                        .child(text!(id = ("lyrics-credit-text", idx), credit.clone())),
                );
            }
            scroller = scroller.child(credits);
        }

        scroller = scroller.child(div().w_full().h(px(bottom_spacer)).flex_shrink_0());

        // A width-only resize can rewrap every row without another playback tick while paused.
        let weak = self.weak.clone();
        let mut wrap = div()
            .on_children_prepainted(move |children, window, cx| {
                if let Some(bounds) = children.first()
                    && bounds.size != measured
                    && bounds.size.width > px(1.)
                    && bounds.size.height > px(1.)
                {
                    let weak = weak.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = weak.update(cx, |view, cx| {
                            view.reflow = true;
                            cx.notify();
                        });
                    });
                }
            })
            .id(if synced { "lyrics-synced" } else { "lyrics-unsynced" })
            .test_support()
            .relative()
            .size_full()
            .min_h_0()
            .min_w_0();

        if standalone {
            wrap = wrap.max_w(px(760.0)).mx_auto();
        }

        wrap = wrap.child(scroller);

        if synced && !self.following {
            let weak_back = self.weak.clone();
            wrap = wrap.child(
                div()
                    .absolute()
                    .bottom(px(20.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    // Only the pill blocks hit testing. Lines beside it must
                    // still seek, while the line underneath must never seek.
                    .child(
                        div().occlude().rounded(px(999.0)).child(
                            button("lyrics-back-to-now", t!("lyrics.back-to-now"))
                                .primary()
                                .small()
                                .rounded(px(999.0))
                                .icon(IconName::ArrowDown)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    let _ = weak_back.update(cx, |view, cx| {
                                        view.resume_following(cx);
                                        // An explicit click returns immediately. The
                                        // idle timeout still glides back into place.
                                        view.resume_from_y = None;
                                        view.needs_snap = true;
                                    });
                                }),
                        ),
                    ),
            );
        }

        wrap.into_any_element()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "keeps per-line styling explicit and allocation-free"
    )]
    fn render_line(
        &self,
        index: usize,
        line: &LyricLine,
        is_active: bool,
        distance: i64,
        synced: bool,
        has_active: bool,
        cursor: Cursor,
        layers: LyricLayers,
        layout_width: f32,
        standalone: bool,
        style: Typography,
        tokens: &Tokens,
    ) -> AnyElement {
        let (original, annotations) = style.resolve(layout_width, standalone, is_active, line.voice);
        let line_cursor = if is_active { cursor } else { Cursor::default() };
        let look = SungLook {
            size: original.size,
            bold: original.bold,
            italic: original.italic,
            active: if !synced || is_active {
                tokens.lyric_active
            } else {
                tokens.lyric_idle
            },
            idle: tokens.lyric_idle,
            reading: layers.reading,
            romanized: layers.romanized,
            translation: layers.translation,
            max_lines: None,
        };

        let focus_border = tokens.focus;
        let mut row = div()
            .id(ElementId::from(("lyrics-line", index)))
            .test_support()
            .track_focus(&self.line_focus[index])
            .focus_visible(move |style| style.border_color(focus_border))
            .w_full()
            .min_w_0()
            .px(px(12.0))
            .py(px(6.0))
            .rounded(px(12.0))
            .flex()
            .flex_col()
            .opacity(line_opacity(distance, synced, has_active))
            .border_1()
            .border_color(tokens.focus.opacity(0.0));

        row = match line.voice {
            Voice::Second => row.items_end().text_right(),
            Voice::Background => row.items_start().pl(px(20.0)),
            _ => row.items_start().text_left(),
        };

        if self.practice.is_some()
            && let Some(span) = self.ui.engine.slices().playback.borrow().loop_range
        {
            // The part that repeats, as the lyrics are heard.
            let middle = i64::from(line.start_ms.midpoint(line.end_ms)) - i64::from(self.offset());
            if (i64::from(span.start_ms)..i64::from(span.end_ms)).contains(&middle) {
                row = row.bg(tokens.pressable(0.07));
            }
        }

        row = row.child(styled_line(line, line_cursor, &look, annotations));

        if synced {
            let start_ms = line.start_ms;
            let weak_click = self.weak.clone();
            let weak_key = self.weak.clone();
            let hover_bg = tokens.hover;
            row = row
                .role(Role::Button)
                .aria_label(line.text.clone())
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg))
                .active({
                    let press = tokens.press;
                    move |style| style.bg(press)
                })
                .on_click(move |event, _, cx| {
                    let extend = event.modifiers().shift;
                    let _ = weak_click.update(cx, |view, cx| view.press_line(index, start_ms, extend, cx));
                })
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let modifiers = event.keystroke.modifiers;
                    if matches!(event.keystroke.key.as_str(), "enter" | "space" | " ")
                        && !modifiers.control
                        && !modifiers.platform
                        && !modifiers.alt
                    {
                        if !event.is_held {
                            let _ =
                                weak_key.update(cx, |view, cx| view.press_line(index, start_ms, modifiers.shift, cx));
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                });
        } else {
            row = row.role(Role::Label).aria_label(line.text.clone());
        }

        row.into_any_element()
    }
}

pub(super) fn set_scroll_offset(view: &LyricsView, y: f32) {
    view.scroll.set_offset(point(px(0.0), px(y)));
}
