//! Drawing the cells, rows and header of a track list.

use au_contracts::model::Track;
use gpui_kit::Focusable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::SelectAll;
use gpui_kit::component::table::TableState;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, InteractiveElement, IntoElement, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled, TestSupportExt, Window, div, px,
};

use super::columns::Column;
use super::delegate::TrackDelegate;
use super::drag::{DragPreview, DragTracks};
use crate::controls::{ContextMenuExt, IconName, empty_state, menu_item, skeleton};
use crate::theme::Tokens;
use crate::{cover, t};

fn selection_box(
    delegate: &TrackDelegate,
    row: Option<usize>,
    cx: &mut Context<TableState<TrackDelegate>>,
) -> AnyElement {
    let total = delegate.pager.rows_count();
    let selection = &delegate.selection;
    let all = total > 0 && (selection.all || selection.rows.len() == total);
    let checked = row.map_or(all, |i| selection.contains(i));
    let label = row.map_or_else(
        || t!("kit.select-all"),
        |i| t!("kit.select-song", number = delegate.pager.absolute(i) + 1),
    );
    let id = row.map_or_else(
        || gpui_kit::ElementId::from("tracks-check-all"),
        |i| ("tracks-check", delegate.pager.absolute(i)).into(),
    );
    div()
        .size_full()
        // The header reserves an 8 px trailing gutter for its column handle.
        .pl(px(if row.is_none() { 8. } else { 0. }))
        .flex()
        .items_center()
        .justify_center()
        .child(
            Checkbox::new(id)
                .accessibility_label(label)
                .checked(checked)
                .indeterminate(row.is_none() && !all && !selection.rows.is_empty())
                .tab_stop(false)
                .on_click(cx.listener(move |state, _, window, cx| {
                    cx.stop_propagation();
                    window.focus(&state.focus_handle(cx), cx);
                    if let Some(row) = row {
                        super::selection::toggle(state, row, window, cx);
                    } else if all {
                        state.clear_selection(cx);
                    } else {
                        window.dispatch_action(Box::new(SelectAll), cx);
                    }
                })),
        )
        .into_any_element()
}

pub(super) fn render_td(
    delegate: &TrackDelegate,
    row_ix: usize,
    col_ix: usize,
    _window: &mut Window,
    cx: &mut Context<TableState<TrackDelegate>>,
) -> AnyElement {
    let tokens = *Tokens::get(cx);
    if delegate.checkboxes && col_ix == 0 {
        return selection_box(delegate, Some(row_ix), cx);
    }
    let Some(column) = delegate
        .data_column(col_ix)
        .and_then(|index| delegate.layout.visible_column(index))
    else {
        return div().into_any_element();
    };
    let Some(track) = delegate.pager.item(row_ix) else {
        return skeleton_cell(delegate.compact, column).into_any_element();
    };
    let selected = delegate.selection.contains(row_ix);
    let secondary = if selected { tokens.ink } else { tokens.ink_muted };
    let subtle = if selected { tokens.ink } else { tokens.ink_subtle };
    let artist_hidden = !delegate.layout.is_visible(Column::Artist);
    let compact = delegate.compact;
    let text = if compact { px(12.0) } else { px(14.0) };
    let content = match column {
        Column::Number => div()
            .text_size(px(12.0))
            .text_color(subtle)
            .child(number_text(delegate, track, row_ix))
            .into_any_element(),
        Column::Title => {
            let cover_size = if compact { 24.0 } else { 32.0 };
            let artists = artists_line(track);
            let mut lines = v_flex()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_size(text).child(track.title.clone()));
            if artist_hidden && !artists.is_empty() {
                lines = lines.child(
                    div()
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(secondary)
                        .child(artists),
                );
            }
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(cover::cover(track.cover, px(cover_size)))
                .child(lines)
                .into_any_element()
        }
        Column::Artist => div()
            .truncate()
            .text_size(text)
            .text_color(secondary)
            .child(artists_line(track))
            .into_any_element(),
        Column::Album => div()
            .truncate()
            .text_size(text)
            .text_color(secondary)
            .child(
                track
                    .album
                    .as_ref()
                    .map(|album| album.title.clone())
                    .unwrap_or_default(),
            )
            .into_any_element(),
        Column::Duration => div()
            .text_size(px(12.0))
            .text_color(secondary)
            .child(fmt_duration(track.duration_ms))
            .into_any_element(),
        Column::Added => div()
            .text_size(px(12.0))
            .text_color(secondary)
            .child(fmt_date(track.state.added_at))
            .into_any_element(),
        Column::Plays => div()
            .text_size(px(12.0))
            .text_color(secondary)
            .child(track.state.play_count.to_string())
            .into_any_element(),
        Column::Rating => rating(track.state.rating, &tokens),
        Column::Like => super::like_icon(track.state.liked)
            .with_size(gpui_kit::component::Size::Size(px(16.0)))
            .text_color(if track.state.liked { tokens.accent } else { subtle })
            .into_any_element(),
    };
    let mut cell = div().size_full().min_w_0().flex().items_center().child(content);
    if column.centered() {
        cell = cell.justify_center();
    } else if column.right_aligned() {
        cell = cell.justify_end();
    }
    cell.into_any_element()
}

pub(super) fn render_th(
    delegate: &TrackDelegate,
    col_ix: usize,
    _window: &mut Window,
    cx: &mut Context<TableState<TrackDelegate>>,
) -> AnyElement {
    if delegate.checkboxes && col_ix == 0 {
        return selection_box(delegate, None, cx);
    }
    let Some(column) = delegate
        .data_column(col_ix)
        .and_then(|index| delegate.layout.visible_column(index))
    else {
        return div().into_any_element();
    };
    let entries: Vec<(Column, SharedString, bool)> = delegate
        .layout
        .all_columns()
        .into_iter()
        .map(|column| (column, column.label(), delegate.layout.is_visible(column)))
        .collect();
    let visible_count = delegate.layout.visible_count();
    let table_entity = cx.entity();
    div()
        .id(("column-header", col_ix))
        .w_full()
        .child(column.label())
        .context_menu(move |menu, window, _cx| {
            let mut menu = crate::controls::popup_menu(menu, window);
            for (column, label, visible) in &entries {
                let column = *column;
                let visible = *visible;
                let table = table_entity.clone();
                let item = menu_item(
                    SharedString::clone(label),
                    if visible { IconName::Eye } else { IconName::EyeOff },
                    move |_, cx| {
                        table.update(cx, |state, cx| {
                            state.delegate_mut().toggle_column(column, cx);
                            state.refresh(cx);
                            cx.notify();
                        });
                    },
                )
                .checked(visible)
                .disabled(visible && visible_count <= 1);
                menu = menu.item(item);
            }
            menu
        })
        .into_any_element()
}

pub(super) fn render_tr(
    delegate: &TrackDelegate,
    row_ix: usize,
    _window: &mut Window,
    cx: &mut Context<TableState<TrackDelegate>>,
) -> Stateful<Div> {
    let tokens = *Tokens::get(cx);
    let track_id = delegate.pager.item(row_ix).map(|track| track.id);
    let playing = track_id.is_some_and(|id| delegate.playing == Some(id));
    let mut row = div()
        .id(("track-row", delegate.pager.absolute(row_ix)))
        .relative()
        .w_full()
        .on_mouse_down(
            gpui_kit::MouseButton::Right,
            cx.listener(move |table, event: &gpui_kit::MouseDownEvent, window, cx| {
                super::selection::context_click(table, row_ix, event.modifiers, window, cx);
            }),
        )
        .on_click(cx.listener(move |table, event: &gpui_kit::ClickEvent, window, cx| {
            if event.click_count() == 1 {
                let mods = event.modifiers();
                if table.delegate().source.play_on_click() && !mods.shift && !mods.secondary(cx) {
                    table.delegate().play(row_ix, window, cx);
                }
                // DataTable's own click listener runs next and can collapse the selection.
                let delegate = table.delegate_mut();
                let selection = &delegate.selection;
                delegate.before_click = (selection.contains(row_ix) && (selection.all || selection.rows.len() > 1))
                    .then(|| (row_ix, selection.clone()));
            }
        }));
    if delegate.cursor == Some(row_ix) {
        row = row.child(div().absolute().inset_0().border_1().border_color(tokens.accent));
    }
    if playing {
        row = row.child(
            div()
                .id(("playing-row", delegate.pager.absolute(row_ix)))
                .test_support()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(px(3.0))
                .bg(tokens.accent_fill()),
        );
    }
    if track_id.is_some() {
        row = row.on_drag(delegate.chosen(row_ix), |drag: &DragTracks, _, _, cx| {
            cx.new(|_| DragPreview { count: drag.count })
        });
    }
    row
}

pub(super) fn render_empty(delegate: &TrackDelegate, _cx: &mut Context<TableState<TrackDelegate>>) -> AnyElement {
    if delegate.pager.total().is_none() {
        return skeleton_rows(delegate.compact).into_any_element();
    }
    empty_state(IconName::MusicNote, t!("kit.no-tracks-title"), t!("kit.no-tracks-help")).into_any_element()
}

pub(super) fn cell_label(delegate: &TrackDelegate, row_ix: usize, col_ix: usize) -> Option<SharedString> {
    let column = delegate.layout.visible_column(delegate.data_column(col_ix)?)?;
    let track = delegate.pager.item(row_ix)?;
    let text = match column {
        Column::Number => number_text(delegate, track, row_ix),
        Column::Title => {
            let artists = artists_line(track);
            if !delegate.layout.is_visible(Column::Artist) && !artists.is_empty() {
                let title = &track.title;
                format!("{title} — {artists}")
            } else {
                track.title.clone()
            }
        }
        Column::Artist => artists_line(track),
        Column::Album => track
            .album
            .as_ref()
            .map(|album| album.title.clone())
            .unwrap_or_default(),
        Column::Duration => fmt_duration(track.duration_ms),
        Column::Added => fmt_date(track.state.added_at),
        Column::Plays => track.state.play_count.to_string(),
        Column::Rating => match track.state.rating {
            Some(rating) => t!("kit.rating-of", value = rating).to_string(),
            None => String::new(),
        },
        Column::Like => {
            if track.state.liked {
                t!("kit.liked").to_string()
            } else {
                t!("kit.not-liked").to_string()
            }
        }
    };
    (!text.is_empty()).then(|| text.into())
}

fn skeleton_cell(compact: bool, column: Column) -> Div {
    match column {
        Column::Title => {
            let size = if compact { 24.0 } else { 32.0 };
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(skeleton(px(size), px(size)))
                .child(
                    v_flex()
                        .gap_1()
                        .child(skeleton(px(160.0), px(10.0)))
                        .child(skeleton(px(96.0), px(8.0))),
                )
        }
        Column::Number | Column::Like => div().child(skeleton(px(20.0), px(10.0))),
        _ => div().child(skeleton(px(84.0), px(10.0))),
    }
}

fn skeleton_rows(compact: bool) -> Div {
    let row_height = if compact { 34.0 } else { 44.0 };
    let cover_size = if compact { 24.0 } else { 32.0 };
    v_flex().size_full().overflow_hidden().children((0..8).map(|_| {
        h_flex()
            .w_full()
            .h(px(row_height))
            .px(px(12.0))
            .gap_3()
            .items_center()
            .child(skeleton(px(cover_size), px(cover_size)))
            .child(
                v_flex()
                    .gap_1()
                    .child(skeleton(px(180.0), px(10.0)))
                    .child(skeleton(px(100.0), px(8.0))),
            )
            .child(div().flex_1())
            .child(skeleton(px(56.0), px(10.0)))
    }))
}

fn artists_line(track: &Track) -> String {
    if track.artists.is_empty() {
        return String::new();
    }
    track
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The place in the list. On an album, the number that the album gives the song.
fn number_text(delegate: &TrackDelegate, track: &Track, row_ix: usize) -> String {
    match track.track_no {
        Some(number) if delegate.source.is_album() => number.to_string(),
        _ => (delegate.pager.absolute(row_ix) + 1).to_string(),
    }
}

/// Five filled stars. Those that were not given are only faint.
fn rating(stars: Option<u8>, tokens: &Tokens) -> AnyElement {
    let Some(stars) = stars else {
        return div()
            .text_size(px(12.0))
            .text_color(tokens.ink_muted)
            .child("—")
            .into_any_element();
    };
    let star = |place: u8| {
        Icon::new(IconName::Star)
            .with_size(gpui_kit::component::Size::Size(px(12.0)))
            .text_color(if place < stars {
                tokens.ink_muted
            } else {
                tokens.ink_subtle.opacity(0.35)
            })
    };
    h_flex().gap(px(1.0)).children((0..5).map(star)).into_any_element()
}

pub(super) fn fmt_duration(ms: u32) -> String {
    if ms == 0 {
        // Some sources only know it when the song plays.
        return "–".into();
    }
    let total = u64::from(ms) / 1000;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// `YYYY-MM-DD`, UTC.
pub(super) fn fmt_date(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}
