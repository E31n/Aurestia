//! Lists of songs, with menu and drag and drop.

mod cells;
mod columns;
mod delegate;
mod drag;
mod menu;
pub(crate) mod pages;
mod selection;
mod source;

use std::rc::Rc;

use gpui_kit::component::input::SelectAll;
use gpui_kit::component::table::{DataTable, TableDelegate as _, TableEvent, TableState};
use gpui_kit::component::{SelectionChange, Sizable, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled, Window, canvas,
    div, px,
};

use self::columns::ColumnLayout;
use self::delegate::TrackDelegate;
use self::pages::Pager;
use crate::follow::{follow, follow_when};
use crate::registry::{Registry, UiCx};
use crate::t;
use crate::theme::Tokens;

pub use self::columns::Column;
pub use self::drag::DragTracks;
pub use self::menu::{
    Menu, open_create_playlist_dialog, open_playlist_creator, playlist_menu_label, playlist_source_label, track_menu,
};
pub use self::source::{PageSource, PlaylistSource, TrackSource};

pub fn register(_: &mut Registry) {}

/// Shared by the Liked column and the playback toggle. Solar's heart is filled.
pub fn like_icon(liked: bool) -> gpui_kit::component::Icon {
    use gpui_kit::component::Icon;

    if liked {
        Icon::new(crate::IconName::Heart)
    } else {
        Icon::empty().data(
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round">
                <path d="M12 20.5C10 20.5 2 14.5 2 9C2 4 7.5 1 12 5.5C16.5 1 22 4 22 9C22 14.5 14 20.5 12 20.5Z"/>
            </svg>"#,
        )
    }
}

type ListHeader = Box<dyn FnOnce(Option<AnyElement>) -> AnyElement>;

/// A virtual list of songs. Create it while drawing a screen; its state belongs to the list.
#[derive(IntoElement)]
pub struct TrackList {
    ui: UiCx,
    source: Rc<dyn PageSource>,
    name: String,
    /// Whose columns and sorting it has.
    layout: String,
    columns: Vec<Column>,
    hidden: Vec<Column>,
    compact: bool,
    checkboxes: bool,
    header: Option<ListHeader>,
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
            hidden: Vec::new(),
            compact: false,
            checkboxes: false,
            header: None,
        }
    }

    /// Shares its columns and sorting with every other list of this name.
    pub fn layout(mut self, name: impl Into<String>) -> Self {
        self.layout = name.into();
        self
    }

    /// A fixed leading selection column, independent of the saved metadata columns.
    pub fn selection_column(mut self) -> Self {
        self.checkboxes = true;
        self
    }

    /// Place the page controls in a fixed header instead of the default footer.
    /// The header receives no controls when the results fit on a single page.
    pub fn with_header(mut self, header: impl FnOnce(Option<AnyElement>) -> AnyElement + 'static) -> Self {
        self.header = Some(Box::new(header));
        self
    }

    /// 34 px rows instead of 44 px.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// Keep these columns in the header menu, using saved visibility when available.
    pub fn hidden_by_default(mut self, columns: impl Into<Vec<Column>>) -> Self {
        self.hidden = columns.into();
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
        let hidden = self.hidden;
        let compact = self.compact;
        let key: ElementId = format!("track-list:{name}").into();
        let initial_source = source.clone();
        let state = window.use_keyed_state::<TableState<TrackDelegate>>(key, cx, move |window, cx| {
            let layout = ColumnLayout::load(&ui, &layout_name, &columns, &hidden);
            let pager = Pager::new(ui.engine.slices().library.borrow().revision);
            let playing = ui
                .engine
                .slices()
                .playback
                .borrow()
                .track
                .as_ref()
                .map(|track| track.id);
            let mut delegate = TrackDelegate::new(ui.clone(), initial_source, layout, pager, compact, layout_name);
            delegate.playing = playing;
            delegate.checkboxes = self.checkboxes;
            let mut state = TableState::new(delegate, window, cx)
                .multiple(true)
                .col_selectable(false)
                .col_movable(true)
                .col_resizable(true)
                .sortable(true)
                .loop_selection(false);
            let entity = cx.entity();
            let events = cx.subscribe_in(
                &entity,
                window,
                |state: &mut TableState<TrackDelegate>, _, event: &TableEvent, window, cx| match event {
                    TableEvent::DoubleClickedRow(row) if !state.delegate().source.play_on_click() => {
                        selection::double_click(state, *row, window, cx)
                    }
                    TableEvent::SelectRow(row) => {
                        let delegate = state.delegate_mut();
                        delegate.cursor = None;
                        if !window.modifiers().shift || delegate.selection.anchor.is_none() {
                            delegate.selection.anchor = Some(*row);
                        }
                    }
                    TableEvent::ClearSelection => {
                        state.delegate_mut().cursor = None;
                        state.delegate_mut().selection.anchor = None;
                    }
                    _ => state.delegate_mut().on_table_event(event, cx),
                },
            );
            let selection_events = state.selection_events().clone();
            let selection = cx.subscribe(
                &selection_events,
                |state: &mut TableState<TrackDelegate>, _, _: &SelectionChange, cx| {
                    selection::changed(state, cx);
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
                    if let Some(plan) = state.delegate_mut().pager.set_revision(slice.revision) {
                        state.clear_selection(cx);
                        let delegate = state.delegate_mut();
                        delegate.cursor = None;
                        delegate.before_click = None;
                        delegate.selection = Default::default();
                        delegate.apply_plan(plan, cx);
                    }
                },
            );
            state.delegate_mut().begin(cx);
            state
        });
        let sort = state.read(cx).delegate().layout.track_sort();
        if state.read(cx).delegate().source.query(sort, 0, 1) != source.query(sort, 0, 1) {
            state.update(cx, |state, cx| {
                state.delegate_mut().source = source;
                TrackDelegate::change_page(state, 0, cx);
            });
        }
        let pagination = state.read(cx).delegate().pager.pagination();
        let tokens = *Tokens::get(cx);
        let row_height = if compact { 34.0 } else { 44.0 };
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
        let body = div()
            .relative()
            .size_full()
            .text_color(tokens.ink)
            .capture_action(window.listener_for(&state, |state, _: &SelectAll, _, cx| {
                if state.delegate().rows_count(cx) > 0 {
                    state.delegate_mut().selection.select_all();
                    state.delegate_mut().cursor = None;
                    cx.notify();
                }
            }))
            .on_key_down(window.listener_for(&state, selection::key_down))
            .child(measure)
            .child(
                DataTable::new(&state)
                    .with_size(px(row_height))
                    .bordered(false)
                    .stripe(false)
                    .fixed_cols_border(false)
                    .header_row_height(px(row_height))
                    .accessibility_label(t!("kit.track-list")),
            )
            // GPUI draws a global 1px rule under every header, including the pinned section.
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(row_height - 1.))
                    .h(px(1.))
                    .bg(tokens.background),
            );
        if let Some(header) = self.header {
            let controls = pagination
                .inline_controls(&state, TrackDelegate::change_page)
                .map(|row| row.max_w_full().into_any_element());
            v_flex()
                .size_full()
                .child(header(controls))
                .child(body.flex_1().min_h_0())
                .into_any_element()
        } else {
            pagination.wrap(body, &state, TrackDelegate::change_page)
        }
    }
}
