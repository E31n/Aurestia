//! Lists of songs, with menu and drag and drop.

mod cells;
mod columns;
mod delegate;
mod drag;
mod menu;
pub(crate) mod pages;
mod source;

use std::rc::Rc;

use gpui_kit::component::table::{DataTable, TableDelegate as _, TableEvent, TableState};
use gpui_kit::component::{SelectionChange, Sizable};
use gpui_kit::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled, Window, canvas, div, px,
};

use self::columns::ColumnLayout;
use self::delegate::{SelectionSnapshot, TrackDelegate};
use self::pages::Pager;
use crate::follow::{follow, follow_when};
use crate::registry::{Registry, UiCx};
use crate::t;
use crate::theme::Tokens;

pub use self::columns::Column;
pub use self::drag::DragTracks;
pub use self::menu::{Menu, open_create_playlist_dialog, playlist_menu_label, playlist_source_label, track_menu};
pub use self::source::{PageSource, PlaylistSource, TrackSource};

pub fn register(_: &mut Registry) {}

/// A virtual list of songs. Create it while drawing a screen; its state belongs to the list.
#[derive(IntoElement)]
pub struct TrackList {
    ui: UiCx,
    source: Rc<dyn PageSource>,
    name: String,
    /// Whose columns and sorting it has.
    layout: String,
    columns: Vec<Column>,
    compact: bool,
}

impl TrackList {
    pub fn new(source: impl PageSource, columns: Vec<Column>, cx: &UiCx) -> Self {
        let name = source.name().to_owned();
        Self {
            ui: cx.clone(),
            source: Rc::new(source),
            layout: name.clone(),
            name,
            columns,
            compact: false,
        }
    }

    /// Shares its columns and sorting with every other list of this name.
    pub fn layout(mut self, name: impl Into<String>) -> Self {
        self.layout = name.into();
        self
    }

    /// 34 px rows instead of 44 px.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }
}

impl RenderOnce for TrackList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = self.ui;
        let source = self.source;
        let name = self.name;
        let layout_name = self.layout;
        let columns = self.columns;
        let compact = self.compact;
        let key: ElementId = format!("track-list:{name}").into();
        let state = window.use_keyed_state::<TableState<TrackDelegate>>(key, cx, move |window, cx| {
            let layout = ColumnLayout::load(&ui, &layout_name, &columns);
            let pager = Pager::new(ui.engine.slices().library.borrow().revision);
            let playing = ui
                .engine
                .slices()
                .playback
                .borrow()
                .track
                .as_ref()
                .map(|track| track.id);
            let mut delegate = TrackDelegate::new(ui.clone(), source, layout, pager, compact, layout_name);
            delegate.playing = playing;
            let mut state = TableState::new(delegate, window, cx)
                .multiple(true)
                .col_selectable(false)
                .col_movable(true)
                .col_resizable(true)
                .sortable(true)
                .loop_selection(false);
            let entity = cx.entity();
            let events = cx.subscribe(
                &entity,
                |state: &mut TableState<TrackDelegate>, _, event: &TableEvent, cx| {
                    state.delegate_mut().on_table_event(event, cx);
                },
            );
            let selection_events = state.selection_events().clone();
            let selection = cx.subscribe(
                &selection_events,
                |state: &mut TableState<TrackDelegate>, _, _: &SelectionChange, cx| {
                    let total = state.delegate().rows_count(cx);
                    let count = state.selected_row_count(cx);
                    let all = total > 0 && count == total;
                    let rows = if all { Vec::new() } else { state.selected_rows(cx) };
                    let mut rows = rows;
                    rows.sort_unstable();
                    state.delegate_mut().selection = SelectionSnapshot { rows: rows.into(), all };
                },
            );
            state.delegate_mut().listen(events, selection);
            follow_when(
                &ui.engine.slices().playback,
                cx,
                |old, new| old.track.as_ref().map(|t| t.id) != new.track.as_ref().map(|t| t.id),
                |state: &mut TableState<TrackDelegate>, slice, cx| {
                    let id = slice.track.as_ref().map(|track| track.id);
                    state.delegate_mut().set_playing(id, cx);
                },
            );
            follow(
                &ui.engine.slices().library,
                cx,
                |state: &mut TableState<TrackDelegate>, slice, cx| {
                    state.delegate_mut().on_revision(slice.revision, cx);
                },
            );
            state.delegate_mut().begin(cx);
            state
        });
        let tokens = *Tokens::get(cx);
        let row_height = if compact { 34.0 } else { 44.0 };
        let striped = state.read(cx).delegate().rows_count(cx) > 24;
        let measured = state.downgrade();
        let measure = canvas(
            move |bounds, window, cx| {
                let width = bounds.size.width.as_f32();
                // Afterwards, because it changes what is being drawn just now.
                window.defer(cx, move |_, cx| {
                    let _ = measured.update(cx, |state, cx| {
                        if state.delegate_mut().set_room(width) {
                            state.refresh(cx);
                            cx.notify();
                        }
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .relative()
            .size_full()
            .text_color(tokens.ink)
            .on_key_down({
                let state = state.clone();
                move |event, _window, cx| {
                    if event.keystroke.key == "enter" && !event.is_held && !event.keystroke.modifiers.modified() {
                        state.update(cx, |state, cx| {
                            if let Some(row) = state.selected_row() {
                                let loaded = state.delegate().pager.item(row).is_some();
                                if loaded {
                                    state.delegate_mut().play_row(row);
                                } else {
                                    let all = state.delegate().selection.all;
                                    if all {
                                        state.delegate_mut().play_all();
                                    }
                                }
                            } else {
                                let total = state.delegate().rows_count(cx);
                                if total > 0 && state.selected_row_count(cx) == total {
                                    state.delegate_mut().play_all();
                                }
                            }
                        });
                        cx.stop_propagation();
                    }
                }
            })
            .child(measure)
            .child(
                DataTable::new(&state)
                    .with_size(px(row_height))
                    .bordered(false)
                    // A short list ends where its songs end, without shaded rows below them.
                    .stripe(striped)
                    .accessibility_label(t!("kit.track-list")),
            )
    }
}
