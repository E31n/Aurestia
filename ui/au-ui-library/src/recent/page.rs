//! The recent page with three parts: added, played and on this day.

use au_contracts::engine::{Intent, PlayTarget, Query, QueryResult, QueueIntent, RecentItem, RecentKind, Start};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{IconName, empty_state, skeleton};
use au_ui_kit::cover::cover;
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, ElementId, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, TestSupportExt as _, Window, div, px, text,
};

use crate::mixes::{DiscoverTab, discover_tabs};
use crate::stats::time::format_date_ms;
use crate::tracks::ui::{FocusPool, artists_line, format_duration_ms, page_header};

const RECENT_LIMIT: u32 = 24;

pub(super) fn open(_route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| RecentView::new(ui, cx)).into()
}

struct RecentData {
    added: Vec<RecentItem>,
    played: Vec<RecentItem>,
    on_this_day: Vec<RecentItem>,
}

impl RecentData {
    fn is_empty(&self) -> bool {
        self.added.is_empty() && self.played.is_empty() && self.on_this_day.is_empty()
    }

    fn total(&self) -> usize {
        self.added.len() + self.played.len() + self.on_this_day.len()
    }
}

struct RecentView {
    ui: UiCx,
    data: Option<RecentData>,
    revision: u64,
    generation: u64,
    focus: FocusPool,
    _task: Option<Task<()>>,
}

struct SectionSpec {
    key: &'static str,
    title: SharedString,
    empty_note: SharedString,
}

struct RowContext<'a> {
    tokens: &'a Tokens,
    window: &'a Window,
    cx: &'a App,
}

impl RecentView {
    fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let mut view = Self {
            ui,
            data: None,
            revision,
            generation: 0,
            focus: FocusPool::default(),
            _task: None,
        };
        let slice = view.ui.engine.slices().library.clone();
        follow(&slice, cx, |view: &mut Self, slice, cx| {
            if slice.revision != view.revision {
                view.revision = slice.revision;
                view.load(cx);
            }
        });
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let added = engine
                .query(Query::Recent {
                    what: RecentKind::Added,
                    limit: RECENT_LIMIT,
                })
                .await;
            let played = engine
                .query(Query::Recent {
                    what: RecentKind::Played,
                    limit: RECENT_LIMIT,
                })
                .await;
            let on_this_day = engine
                .query(Query::Recent {
                    what: RecentKind::OnThisDay,
                    limit: RECENT_LIMIT,
                })
                .await;
            let _ = view.update(cx, move |view, cx| {
                if view.generation != generation {
                    return;
                }
                let ok_any = added.is_ok() || played.is_ok() || on_this_day.is_ok();
                if !ok_any && view.data.is_some() {
                    return;
                }
                let previous = view.data.as_ref();
                let next = RecentData {
                    added: match added {
                        Ok(QueryResult::Recent(items)) => items,
                        _ => previous.map(|d| d.added.clone()).unwrap_or_default(),
                    },
                    played: match played {
                        Ok(QueryResult::Recent(items)) => items,
                        _ => previous.map(|d| d.played.clone()).unwrap_or_default(),
                    },
                    on_this_day: match on_this_day {
                        Ok(QueryResult::Recent(items)) => items,
                        _ => previous.map(|d| d.on_this_day.clone()).unwrap_or_default(),
                    },
                };
                view.data = Some(next);
                cx.notify();
            });
        });
        self._task = Some(task);
    }
}

impl Render for RecentView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        if let Some(data) = &self.data {
            self.focus.ensure(data.total(), cx);
        }
        let body: AnyElement = match &self.data {
            None => loading_sections(),
            Some(data) if data.is_empty() => empty_state(
                IconName::History,
                t!("discover.recent-empty-title"),
                t!("discover.recent-empty-help"),
            )
            .into_any_element(),
            Some(data) => {
                let mut offset = 0usize;
                let added_section = self.render_section(
                    SectionSpec {
                        key: "added",
                        title: t!("discover.recent-added"),
                        empty_note: t!("discover.recent-added-empty"),
                    },
                    &data.added,
                    &mut offset,
                    &tokens,
                    window,
                    cx,
                );
                let played_section = self.render_section(
                    SectionSpec {
                        key: "played",
                        title: t!("discover.recent-played"),
                        empty_note: t!("discover.recent-played-empty"),
                    },
                    &data.played,
                    &mut offset,
                    &tokens,
                    window,
                    cx,
                );
                let on_this_day_section = self.render_section(
                    SectionSpec {
                        key: "on-this-day",
                        title: t!("discover.recent-on-this-day"),
                        empty_note: t!("discover.recent-on-this-day-empty"),
                    },
                    &data.on_this_day,
                    &mut offset,
                    &tokens,
                    window,
                    cx,
                );
                div()
                    .id("recent-scroll")
                    .relative()
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .gap_6()
                            .p(px(2.0))
                            .child(added_section)
                            .child(played_section)
                            .child(on_this_day_section),
                    )
                    .into_any_element()
            }
        };

        v_flex()
            .size_full()
            .gap_5()
            .p_6()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(discover_tabs(DiscoverTab::Recent, &self.ui, &tokens))
            .child(page_header(
                t!("discover.recent-title"),
                t!("discover.recent-subtitle"),
            ))
            .child(div().flex_1().min_h_0().w_full().child(body))
    }
}

impl RecentView {
    fn render_section(
        &self,
        spec: SectionSpec,
        items: &[RecentItem],
        focus_offset: &mut usize,
        tokens: &Tokens,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let key = spec.key;
        let row_context = RowContext { tokens, window, cx };
        let content: AnyElement = if items.is_empty() {
            div()
                .w_full()
                .p_4()
                .rounded(px(10.0))
                .bg(tokens.surface)
                .border_1()
                .border_color(tokens.border)
                .text_size(px(13.0))
                .text_color(tokens.ink_muted)
                .child(text!(
                    id = ElementId::Name(format!("recent-empty-{key}").into()),
                    spec.empty_note
                ))
                .into_any_element()
        } else {
            let mut list = v_flex().w_full().gap_1();
            for (index, item) in items.iter().enumerate() {
                let focus = self.focus.get(*focus_offset).clone();
                *focus_offset += 1;
                list = list.child(self.recent_row(key, index, item, focus, &row_context));
            }
            list.into_any_element()
        };

        v_flex()
            .id(ElementId::Name(format!("recent-section-{key}").into()))
            .test_support()
            .w_full()
            .gap_2()
            .child(
                div()
                    .text_size(px(18.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(
                        id = ElementId::Name(format!("recent-heading-{key}").into()),
                        spec.title
                    )),
            )
            .child(content)
            .into_any_element()
    }

    fn recent_row(
        &self,
        section: &'static str,
        index: usize,
        item: &RecentItem,
        focus: FocusHandle,
        context: &RowContext,
    ) -> AnyElement {
        let tokens = context.tokens;
        let window = context.window;
        let cx = context.cx;
        let date = format_date_ms(item.at);
        let (title, subtitle, cover_id, duration, action) = if let Some(track) = &item.track {
            let artists = artists_line(&track.artists);
            let sub = if artists.is_empty() {
                date.clone()
            } else {
                format!("{artists} · {date}")
            };
            (
                SharedString::from(track.title.clone()),
                SharedString::from(sub),
                track.cover,
                Some(format_duration_ms(u64::from(track.duration_ms))),
                RecentAction::PlayTrack(track.id),
            )
        } else if let Some(album) = &item.album {
            let artist = album
                .artist
                .as_ref()
                .map(|a| a.name.clone())
                .unwrap_or_else(|| t!("library.various-artists").to_string());
            let sub = format!("{artist} · {date}");
            (
                SharedString::from(album.title.clone()),
                SharedString::from(sub),
                album.cover,
                None,
                RecentAction::OpenAlbum(album.id),
            )
        } else {
            (
                t!("discover.recent-unknown-item"),
                SharedString::from(date),
                None,
                None,
                RecentAction::None,
            )
        };

        let label = format!("{title} — {subtitle}");
        let engine = self.ui.engine.clone();
        let nav = self.ui.nav.clone();
        let key_engine = engine.clone();
        let key_nav = nav.clone();
        let click_focus = focus.clone();
        let check_focus = focus.clone();
        let click_action = action;
        let key_action = action;

        let mut row = h_flex()
            .id(ElementId::NamedInteger(format!("recent-item-{section}").into(), index as u64))
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(SharedString::from(label))
            .track_focus(&focus)
            .tab_index(0)
            .w_full()
            .h(px(52.0))
            .px(px(8.0))
            .gap_3()
            .items_center()
            .rounded(px(8.0))
            .hover(|style| style.bg(tokens.surface))
            .on_click(move |_: &ClickEvent, window, cx| {
                window.focus(&click_focus, cx);
                run_action(click_action, &engine, &nav, cx);
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.is_held {
                    return;
                }
                let key = event.keystroke.key.as_str();
                let space = key == "space" || key == " " || event.keystroke.key_char.as_deref() == Some(" ");
                if key == "enter" || space {
                    run_action(key_action, &key_engine, &key_nav, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            })
            .child(cover(cover_id, px(36.0)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(14.0))
                            .child(text!(
                                id = ElementId::NamedInteger(format!("recent-title-{section}").into(), index as u64),
                                title
                            )),
                    )
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_muted)
                            .child(text!(
                                id = ElementId::NamedInteger(format!("recent-sub-{section}").into(), index as u64),
                                subtitle
                            )),
                    ),
            );
        if let Some(duration) = duration {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(
                        id = ElementId::NamedInteger(format!("recent-dur-{section}").into(), index as u64),
                        duration
                    )),
            );
        }
        if check_focus.is_focused(window) && window.last_input_was_keyboard() {
            row = row.focus_ring_style(window, cx);
        }
        row.into_any_element()
    }
}

#[derive(Clone, Copy)]
enum RecentAction {
    PlayTrack(au_contracts::ids::TrackId),
    OpenAlbum(au_contracts::ids::AlbumId),
    None,
}

fn run_action(
    action: RecentAction,
    engine: &std::sync::Arc<dyn au_contracts::engine::EngineApi>,
    nav: &au_ui_kit::Nav,
    cx: &mut App,
) {
    match action {
        RecentAction::PlayTrack(id) => engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![id]),
            start: Start::First,
            shuffle: None,
        })),
        RecentAction::OpenAlbum(id) => nav.go(
            Route {
                kind: RouteKind::Album,
                id: Some(id.0),
                text: None,
            },
            cx,
        ),
        RecentAction::None => {}
    }
}

fn loading_sections() -> AnyElement {
    v_flex()
        .w_full()
        .gap_6()
        .children((0..2).map(|_| {
            v_flex()
                .w_full()
                .gap_2()
                .child(skeleton(px(140.0), px(18.0)))
                .children((0..3).map(|_| {
                    h_flex()
                        .w_full()
                        .h(px(52.0))
                        .items_center()
                        .gap_3()
                        .px(px(8.0))
                        .child(skeleton(px(36.0), px(36.0)))
                        .child(
                            v_flex()
                                .gap_1()
                                .child(skeleton(px(200.0), px(12.0)))
                                .child(skeleton(px(140.0), px(10.0))),
                        )
                }))
        }))
        .into_any_element()
}
