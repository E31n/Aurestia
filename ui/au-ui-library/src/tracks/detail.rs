//! Shared song browsing for album discs and the artist overview.
use super::ui::{SONG_ROW_HEIGHT, artists_line, format_duration_ms};
use au_contracts::engine::{Intent, PlayTarget, QueueIntent, Start};
use au_contracts::ids::TrackId;
use au_contracts::model::Track;
use au_ui_kit::controls::{
    ButtonVariants as _, ContextMenuExt as _, DropdownMenu as _, IconName, button, field, field_state, icon_button,
};
use au_ui_kit::grid::CoverSelection;
use au_ui_kit::pagination::Pagination;
use au_ui_kit::track_list::{Menu, track_menu};
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::{
    ThemeStyled as _,
    checkbox::Checkbox,
    h_flex,
    input::{InputEvent, InputState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, Entity, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, TestSupportExt as _, UniformListScrollHandle, Window, div,
    px, text, uniform_list,
};
use std::{collections::BTreeMap, ops::Range, rc::Rc};
/// A disc's first row is its heading on multi-disc albums.
struct DiscHeading {
    start: usize,
    number: usize,
    duration_ms: u64,
    ids: Rc<[TrackId]>,
}

/// Visible row indices include headings. Song identity uses album order,
/// while untagged song numbers restart at the beginning of each disc.
#[derive(Debug, PartialEq, Eq)]
enum Row {
    Heading(usize),
    Song { disc: usize, within: usize, index: usize },
}

fn row_at(headings: &[DiscHeading], row: usize) -> Row {
    if headings.is_empty() {
        return Row::Song {
            disc: 0,
            within: row,
            index: row,
        };
    }
    let disc = headings.partition_point(|heading| heading.start <= row) - 1;
    let start = headings[disc].start;
    if row == start {
        Row::Heading(disc)
    } else {
        Row::Song {
            disc,
            within: row - start - 1,
            index: row - disc - 1,
        }
    }
}

impl DiscHeading {
    fn render(&self, index: usize, ui: &UiCx, tokens: &Tokens) -> AnyElement {
        let songs = t!("kit.songs", count = self.ids.len());
        let duration = format_duration_ms(self.duration_ms);
        let engine = ui.engine.clone();
        let ids = self.ids.clone();
        let play = icon_button(
            ("album-disc-play", index),
            IconName::Play,
            t!("library.play-disc", number = self.number),
        )
        .on_click(move |_, _, _| {
            engine.dispatch(Intent::Queue(QueueIntent::Play {
                what: PlayTarget::Tracks(ids.to_vec()),
                start: Start::First,
                shuffle: None,
            }));
        });
        let more = crate::detail::more(
            ("album-disc-more", index).into(),
            ui,
            PlayTarget::Tracks(self.ids.to_vec()),
        );
        h_flex()
            .id(("album-disc", index))
            .w_full()
            .h(px(SONG_ROW_HEIGHT))
            .items_center()
            .gap_2()
            .px(px(12.))
            .border_b_1()
            .border_color(tokens.border)
            .child(
                div()
                    .flex_shrink_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(14.))
                    .child(text!(t!("library.disc", number = self.number))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(tokens.ink_muted)
                    .child(text!(format!("{songs} · {duration}"))),
            )
            .child(play)
            .child(more)
            .into_any_element()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Order,
    Title,
    Credit,
    Duration,
}

pub(crate) struct SongTable {
    ui: UiCx,
    target: PlayTarget,
    tracks: Vec<Vec<Track>>,
    visible: Vec<(usize, Vec<usize>)>,
    page: usize,
    ids: Vec<TrackId>,
    headings: Vec<DiscHeading>,
    sort: Sort,
    reverse: bool,
    width: f32,
    query: String,
    input: Entity<InputState>,
    _change: Subscription,
    focus: BTreeMap<usize, FocusHandle>,
    selection: CoverSelection,
    scroll: UniformListScrollHandle,
}

impl SongTable {
    pub(crate) fn new(ui: UiCx, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let input = field_state(t!("library.filter-songs"), window, cx);
        cx.new(|cx| {
            let change = cx.subscribe(&input, |view: &mut Self, input, event, cx| {
                if matches!(event, InputEvent::Change) {
                    view.query = input.read(cx).value().trim().to_lowercase();
                    view.change_page(0, cx);
                    view.refresh(cx);
                }
            });
            Self {
                ui,
                target: PlayTarget::Tracks(Vec::new()),
                tracks: vec![],
                visible: vec![],
                page: 0,
                ids: vec![],
                headings: vec![],
                sort: Sort::Order,
                reverse: false,
                width: 0.,
                query: String::new(),
                input,
                _change: change,
                focus: Default::default(),
                selection: Default::default(),
                scroll: Default::default(),
            }
        })
    }
    pub(crate) fn set(&mut self, target: PlayTarget, tracks: Vec<Vec<Track>>, cx: &mut Context<Self>) {
        self.target = target;
        self.tracks = tracks;
        self.refresh(cx);
    }

    fn credit(&self, song: &Track) -> String {
        if matches!(self.target, PlayTarget::Album(_)) {
            artists_line(&song.artists)
        } else {
            song.album.as_ref().map(|a| a.title.clone()).unwrap_or_default()
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.headings.clear();
        self.visible.clear();
        let previous = std::mem::take(&mut self.ids);
        let multiple = self.tracks.iter().filter(|disc| !disc.is_empty()).count() > 1;
        for (d, disc) in self.tracks.iter().enumerate() {
            let mut order: Vec<_> = (0..disc.len())
                .filter(|&i| {
                    let song = &disc[i];
                    self.query.is_empty()
                        || song.title.to_lowercase().contains(&self.query)
                        || song.artists.iter().any(|a| a.name.to_lowercase().contains(&self.query))
                        || song
                            .album
                            .as_ref()
                            .is_some_and(|a| a.title.to_lowercase().contains(&self.query))
                })
                .collect();
            if order.is_empty() {
                continue;
            }
            match self.sort {
                Sort::Order => {}
                Sort::Title => order.sort_by_cached_key(|&i| disc[i].title.to_lowercase()),
                Sort::Credit => order.sort_by_cached_key(|&i| self.credit(&disc[i]).to_lowercase()),
                Sort::Duration => order.sort_by_key(|&i| disc[i].duration_ms),
            }
            if self.reverse {
                order.reverse();
            }
            if multiple {
                self.headings.push(DiscHeading {
                    start: self.ids.len() + self.headings.len(),
                    number: disc.iter().find_map(|t| t.disc_no).map_or(d + 1, usize::from),
                    duration_ms: order.iter().map(|&i| u64::from(disc[i].duration_ms)).sum(),
                    ids: order.iter().map(|&i| disc[i].id).collect(),
                });
            }
            self.ids.extend(order.iter().map(|&i| disc[i].id));
            self.visible.push((d, order));
        }
        // Play-count and metadata updates need not disturb the selection or scroll position.
        if previous != self.ids {
            self.change_page(0, cx);
        }
        cx.notify();
    }

    fn change_page(&mut self, index: usize, cx: &mut Context<Self>) {
        self.page = Pagination::new(index, self.ids.len()).index();
        self.selection = Default::default();
        self.focus.clear();
        self.scroll.scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        cx.notify();
    }

    fn play(&self, index: usize) {
        let Some(&id) = self.ids.get(index) else {
            return;
        };
        let (what, start) = if self.selection.multiple() && self.selection.contains(index) {
            (PlayTarget::Tracks(self.selected_ids()), Start::First)
        } else {
            let target = if self.query.is_empty() && self.sort == Sort::Order && !self.reverse {
                self.target.clone()
            } else {
                PlayTarget::Tracks(self.ids.clone())
            };
            (target, Start::Song { id })
        };
        self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what,
            start,
            shuffle: None,
        }));
    }
    fn selected_ids(&self) -> Vec<TrackId> {
        self.selection
            .indices()
            .iter()
            .filter_map(|&i| self.ids.get(i).copied())
            .collect()
    }

    fn header(&self, cx: &Context<Self>) -> AnyElement {
        let tokens = *Tokens::get(cx);
        let cell = |sort: Sort, id: &'static str, label: SharedString| {
            let label = if self.sort == sort {
                format!("{} {}", label, if self.reverse { "↓" } else { "↑" }).into()
            } else {
                label
            };
            button(id, label)
                .ghost()
                .h(px(30.))
                .px(px(2.))
                .text_color(tokens.ink_muted)
                .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                    view.reverse = view.sort == sort && !view.reverse;
                    view.sort = sort;
                    view.change_page(0, cx);
                    view.refresh(cx);
                }))
        };
        let page = Pagination::new(self.page, self.ids.len()).range();
        let all = !page.is_empty() && self.selection.indices().len() == page.len();
        h_flex()
            .w_full()
            .flex_shrink_0()
            .px(px(8.))
            .gap(px(8.))
            .child(
                Checkbox::new("detail-all")
                    .accessibility_label(t!("kit.select-all"))
                    .checked(all)
                    .indeterminate(!all && !self.selection.indices().is_empty())
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.selection = Default::default();
                        if !all && !page.is_empty() {
                            view.selection.select(page.start, Default::default(), false, cx);
                            view.selection.select(
                                page.end - 1,
                                gpui_kit::Modifiers {
                                    shift: true,
                                    ..Default::default()
                                },
                                false,
                                cx,
                            );
                        }
                        cx.notify();
                    })),
            )
            .child(cell(Sort::Order, "detail-sort-order", t!("kit.column-number")).w(px(36.)))
            .child(
                h_flex()
                    .min_w_0()
                    .flex_1()
                    .child(cell(Sort::Title, "detail-sort-title", t!("kit.column-title"))),
            )
            .when(self.width >= 560., |row| {
                let label = if matches!(self.target, PlayTarget::Album(_)) {
                    t!("kit.column-artist")
                } else {
                    t!("kit.column-album")
                };
                row.child(
                    h_flex()
                        .w(px(self.width * 0.30))
                        .child(cell(Sort::Credit, "detail-sort-credit", label)),
                )
            })
            .child(cell(Sort::Duration, "detail-sort-duration", t!("kit.column-duration")).w(px(70.)))
            .child(div().w(px(32.)))
            .into_any_element()
    }

    fn rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if range.len() > 1 {
            self.focus.retain(|i, _| range.contains(i));
        }
        let mut result = Vec::with_capacity(range.len());
        let tokens = *Tokens::get(cx);
        for row in range {
            let (disc, within, index) = match row_at(&self.headings, row) {
                Row::Heading(disc) => {
                    result.push(self.headings[disc].render(disc, &self.ui, &tokens));
                    continue;
                }
                Row::Song { disc, within, index } => (disc, within, index),
            };
            let (source, order) = &self.visible[disc];
            let song = &self.tracks[*source][order[within]];
            let album = matches!(self.target, PlayTarget::Album(_));
            let prefix = if album { "album" } else { "artist" };
            let id = ElementId::NamedInteger(format!("{prefix}-track-{}", song.id.0).into(), index as u64);
            let focus = self.focus.entry(row).or_insert_with(|| cx.focus_handle()).clone();
            let click = focus.clone();
            let context = focus.clone();
            let check = focus.clone();
            let selected = self.selection.contains(index);
            let highlight = self.selection.highlight(index, window, cx) * (0.28 / 0.36);
            let (hover, watch_hover) = au_ui_kit::controls::hover_response(("detail-hover", index).into(), window, cx);
            let owner = cx.entity();
            let song_id = song.id;
            let (source, position) = (*source, order[within]);
            let menu = move |cx: &App| {
                let view = owner.read(cx);
                let ids = if view.selection.contains(index) && view.selection.multiple() {
                    view.selected_ids()
                } else {
                    vec![song_id]
                };
                match view.tracks.get(source).and_then(|disc| disc.get(position)) {
                    Some(song) if song.id == song_id => Menu::for_selection(ids, song, &view.ui),
                    _ => track_menu(ids, &view.ui),
                }
            };
            let popup = menu.clone();
            let duration = format_duration_ms(u64::from(song.duration_ms));
            let secondary = self.credit(song);
            let title = song.title.clone();
            let mut lines = v_flex()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_size(px(14.)).child(text!(title.clone())));
            if self.width < 560. && !secondary.is_empty() {
                lines = lines.child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(tokens.ink_muted)
                        .child(text!(secondary.clone())),
                );
            }
            let mut row = h_flex()
                .id(id.clone())
                .test_support()
                .relative()
                .role(Role::Button)
                .key_context("AuButton")
                .aria_label(format!("{title} — {secondary}, {duration}"))
                .aria_selected(selected)
                .track_focus(&focus)
                .tab_index(0)
                .gap(px(8.))
                .w_full()
                .h(px(SONG_ROW_HEIGHT))
                .flex_shrink_0()
                .px(px(8.))
                .rounded(px(7.))
                .cursor_pointer()
                .on_hover(watch_hover)
                .bg(if selected || highlight > 0. {
                    tokens.accent.opacity(highlight)
                } else {
                    tokens.hover.opacity(hover)
                })
                .child(
                    Checkbox::new(("detail-check", index))
                        .checked(selected)
                        .tab_stop(false)
                        .accessibility_label(t!("kit.select-song", number = index + 1))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            window.focus(&check, cx);
                            view.selection.click_check(index, window.modifiers(), cx);
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .w(px(36.))
                        .text_size(px(12.))
                        .text_color(tokens.ink_muted)
                        .child(text!(id = ("detail-number", index), (order[within] + 1).to_string())),
                )
                .child(lines)
                .when(self.width >= 560., |row| {
                    row.child(
                        div()
                            .w(px(self.width * 0.30))
                            .truncate()
                            .text_size(px(13.))
                            .text_color(tokens.ink_muted)
                            .child(text!(secondary)),
                    )
                })
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .w(px(70.))
                        .text_size(px(12.))
                        .text_color(tokens.ink_muted)
                        .child(text!(duration)),
                )
                .child(
                    div()
                        .id(("detail-more", index))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            icon_button((id, "more"), IconName::MenuDots, t!("kit.more"))
                                .dropdown_menu(move |m, w, c| popup(c).apply(m, w, c)),
                        ),
                )
                .on_mouse_down(
                    gpui_kit::MouseButton::Right,
                    cx.listener(move |view, event: &gpui_kit::MouseDownEvent, window, cx| {
                        window.focus(&context, cx);
                        if !view.selection.contains(index) {
                            view.selection.select(index, event.modifiers, false, cx);
                            cx.notify();
                        }
                    }),
                )
                .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                    window.focus(&click, cx);
                    let mods = event.modifiers();
                    if mods.shift || mods.secondary(cx) {
                        view.selection.select(index, mods, false, cx);
                    } else {
                        if !view.selection.contains(index) {
                            view.selection.select(index, mods, false, cx);
                        }
                        if event.click_count() == 2 {
                            view.play(index);
                        }
                    }
                    cx.notify();
                }))
                .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                    if event.is_held {
                        return;
                    }
                    if event.keystroke.key == "space" {
                        view.selection.toggle(index);
                    } else if event.keystroke.key == "enter" {
                        view.play(index);
                    } else if !view
                        .selection
                        .shortcut_in(event, Pagination::new(view.page, view.ids.len()).range(), cx)
                    {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }))
                .context_menu(move |m, w, c| menu(c).apply(m, w, c));
            if focus.is_focused(window) && window.last_input_was_keyboard() {
                row = row.focus_ring_style(window, cx);
            }
            result.push(row.into_any_element());
        }
        result
    }
}

/// Headings belong to the page of their first song and never consume a song slot.
fn display_rows(headings: &[DiscHeading], songs: Range<usize>) -> Range<usize> {
    let boundary = |song: usize| {
        song + headings
            .iter()
            .enumerate()
            .take_while(|(disc, heading)| heading.start - *disc < song)
            .count()
    };
    boundary(songs.start)..boundary(songs.end)
}

impl Render for SongTable {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let album = matches!(self.target, PlayTarget::Album(_));
        let pagination = Pagination::new(self.page, self.ids.len());
        let rows = display_rows(&self.headings, pagination.range());
        let count = rows.len();
        let body = v_flex()
            .relative()
            .child(crate::page::measure_width(self.width, cx, |view, width| {
                view.width = width
            }))
            .w_full()
            .gap_1()
            .child(field(&self.input, t!("library.filter-songs")).id("detail-filter"))
            .child(self.header(cx));
        if count == 0 {
            return body.child(div().p_3().child(text!(t!("library.no-matching-songs"))));
        }
        let body = if album {
            let list = uniform_list(
                "album-tracks",
                count,
                cx.processor(move |view, range: Range<usize>, window, cx| {
                    view.rows(rows.start + range.start..rows.start + range.end, window, cx)
                }),
            )
            .track_scroll(&self.scroll)
            .size_full();
            body.size_full().child(div().flex_1().min_h_0().w_full().child(list))
        } else {
            body.children(self.rows(rows, window, cx))
        };
        body.children(pagination.controls(&cx.entity(), Self::change_page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disc_positions_restart_without_resetting_album_order() {
        let heading = |start, number| DiscHeading {
            start,
            number,
            duration_ms: 0,
            ids: Rc::default(),
        };
        let headings = [heading(0, 1), heading(3, 3)];
        assert_eq!(display_rows(&headings, 0..2), 0..3);
        assert_eq!(display_rows(&headings, 2..5), 3..7);
        assert_eq!(display_rows(&headings, 4..6), 6..8);
        assert_eq!(row_at(&headings, 3), Row::Heading(1));
        assert_eq!(
            row_at(&headings, 4),
            Row::Song {
                disc: 1,
                within: 0,
                index: 2
            }
        );
        assert_eq!(
            row_at(&[], 4),
            Row::Song {
                disc: 0,
                within: 4,
                index: 4
            }
        );
    }
}
