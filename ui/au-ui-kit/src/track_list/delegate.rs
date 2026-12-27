//! The table delegate of a track list: pages, selection actions, columns and saving.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use au_contracts::engine::{Intent, PlayTarget, QueryResult, SettingsIntent, Start};
use au_contracts::ids::{PlaylistId, TrackId};
use au_contracts::model::Track;
use gpui_kit::component::table::{Column as TableColumn, ColumnSort, TableDelegate, TableEvent, TableState};
use gpui_kit::{App, Context, IntoElement, SharedString, Subscription, Task, Window};

use super::cells;
use super::columns::{Column, ColumnLayout};
use super::drag::{DragTracks, Target};
use super::menu::{Menu, TrackInfo};
use super::pages::{PAGE_SIZE, Pager, Plan, SETTLE};
use super::selection::SelectionSnapshot;
use super::source::PageSource;
use crate::controls::PopupMenu;
use crate::registry::UiCx;

const CHECK_WIDTH: f32 = 42.;
const SAVE_DELAY: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuAction {
    Play,
    PlayNext,
    Append,
    Like,
    AddToPlaylist(PlaylistId),
    Download,
}

pub(super) struct TrackDelegate {
    pub ui: UiCx,
    pub source: Rc<dyn PageSource>,
    pub layout: ColumnLayout,
    pub pager: Pager<Track>,
    pub compact: bool,
    pub checkboxes: bool,
    pub playing: Option<TrackId>,
    pub selection: SelectionSnapshot,
    pub before_click: Option<(usize, SelectionSnapshot)>,
    pub cursor: Option<usize>,
    rest: Option<Task<()>>,
    save: Option<Task<()>>,
    dirty: bool,
    name: String,
    _events: Option<Subscription>,
    _selection: Option<Subscription>,
}

impl TrackDelegate {
    pub fn new(
        ui: UiCx,
        source: Rc<dyn PageSource>,
        layout: ColumnLayout,
        pager: Pager<Track>,
        compact: bool,
        name: String,
    ) -> Self {
        Self {
            ui,
            source,
            layout,
            pager,
            compact,
            checkboxes: false,
            playing: None,
            selection: SelectionSnapshot::default(),
            before_click: None,
            cursor: None,
            rest: None,
            save: None,
            dirty: false,
            name,
            _events: None,
            _selection: None,
        }
    }

    pub fn listen(&mut self, events: Subscription, selection: Subscription) {
        self._events = Some(events);
        self._selection = Some(selection);
    }

    pub fn begin(&mut self, cx: &mut Context<TableState<Self>>) {
        let pages = self.pager.begin();
        for page in pages {
            self.request_page(page, cx);
        }
    }

    /// Whether the columns are other ones now.
    pub(super) fn set_room(&mut self, width: f32) -> bool {
        let width = if self.checkboxes {
            (width - CHECK_WIDTH).max(0.)
        } else {
            width
        };
        let changed = (self.layout.room - width).abs() > 0.5;
        self.layout.room = width;
        changed && !self.layout.by_hand
    }

    pub(super) fn data_column(&self, index: usize) -> Option<usize> {
        index.checked_sub(usize::from(self.checkboxes))
    }

    pub(super) fn set_playing(&mut self, id: Option<TrackId>, cx: &mut Context<TableState<Self>>) {
        if self.playing != id {
            self.playing = id;
            cx.notify();
        }
    }

    pub(super) fn change_page(state: &mut TableState<Self>, index: usize, cx: &mut Context<TableState<Self>>) {
        state.clear_selection(cx);
        state.delegate_mut().restart(index, cx);
        state.scroll_to_row(0, cx);
    }

    fn restart(&mut self, index: usize, cx: &mut Context<TableState<Self>>) {
        self.rest = None;
        self.selection = SelectionSnapshot::default();
        self.before_click = None;
        self.cursor = None;
        let page = self.pager.restart(index);
        self.request_page(page, cx);
    }

    pub(super) fn on_table_event(&mut self, event: &TableEvent, cx: &mut Context<TableState<Self>>) {
        if let TableEvent::ColumnWidthsChanged(widths) = event {
            self.layout
                .set_widths(widths.get(usize::from(self.checkboxes)..).unwrap_or_default());
            self.schedule_save(cx);
        }
    }

    pub(super) fn toggle_column(&mut self, column: Column, cx: &mut Context<TableState<Self>>) {
        let visible = !self.layout.is_visible(column);
        if self.layout.set_visible(column, visible) {
            self.schedule_save(cx);
        }
    }

    pub(super) fn play(&self, row: usize, window: &mut Window, cx: &mut App) {
        let chosen = self.chosen(row);
        // A single song starts playback at its position in the source list.
        let source = if chosen.count == 1 && !self.selection.all {
            self.source.target(self.layout.track_sort()).or_else(|| {
                self.pager.item(row)?;
                let ids = self
                    .pager
                    .loaded_rows()
                    .into_iter()
                    .map(|(_, track)| track.id)
                    .collect();
                Some(PlayTarget::Tracks(ids))
            })
        } else {
            None
        };
        chosen.with_target(&self.ui, window, cx, move |what, ui, _, _| {
            if let Some(source) = source
                && let PlayTarget::Tracks(ids) = &what
                && let Some(&id) = ids.first()
            {
                super::menu::dispatch_action(&ui, MenuAction::Play, source, Start::Song { id });
            } else {
                super::menu::dispatch_action(&ui, MenuAction::Play, what, Start::First);
            }
        });
    }

    pub(super) fn chosen(&self, row: usize) -> DragTracks {
        let sort = self.layout.track_sort();
        let count = self.pager.rows_count();
        let rows = if self.selection.all {
            if count == self.pager.total().unwrap_or_default() as usize
                && let Some(what) = self.source.target(sort)
            {
                return DragTracks {
                    count,
                    target: Target::Ready(what),
                };
            }
            (0..count).collect::<Rc<[_]>>()
        } else if self.selection.contains(row) {
            self.selection.rows.clone()
        } else {
            Rc::from([row])
        };
        if let [index] = rows.as_ref()
            && let Some(track) = self.pager.item(*index)
        {
            return DragTracks {
                count: 1,
                target: Target::Ready(PlayTarget::Tracks(vec![track.id])),
            };
        }
        DragTracks {
            count: rows.len(),
            target: Target::Rows {
                source: self.source.clone(),
                sort,
                revision: self.pager.revision(),
                total: self.pager.total().unwrap_or_default(),
                base: self.pager.absolute(0),
                rows,
            },
        }
    }

    fn rest_elapsed(&mut self, cx: &mut Context<TableState<Self>>) {
        let pages = self.pager.plan_rest();
        for page in pages {
            self.request_page(page, cx);
        }
    }

    fn request_page(&mut self, page: u32, cx: &mut Context<TableState<Self>>) {
        let sort = self.layout.track_sort();
        let query = self.source.query(sort, page * PAGE_SIZE, PAGE_SIZE);
        let revision = self.pager.revision();
        let generation = self.pager.next_generation(page, revision);
        let ui = self.ui.clone();
        let task = cx.spawn(async move |table, cx| {
            let answer = ui.engine.query(query).await;
            let _ = table.update(cx, |state, cx| {
                let delegate = state.delegate_mut();
                match answer {
                    Ok(QueryResult::Tracks(page_data)) => {
                        if delegate
                            .pager
                            .on_page_answer(page, generation, revision, page_data.items, page_data.total)
                        {
                            if delegate.pager.needs_clamp() {
                                let index = delegate.pager.pagination().index();
                                Self::change_page(state, index, cx);
                            }
                            cx.notify();
                        }
                    }
                    _ => {
                        delegate.pager.failed(page, generation);
                        tracing::debug!("a track page could not be loaded");
                    }
                }
            });
        });
        self.pager.attach_task(page, task);
    }

    pub(super) fn apply_plan(&mut self, plan: Plan, cx: &mut Context<TableState<Self>>) {
        self.rest = None;
        if plan.wait {
            self.rest = Some(cx.spawn(async move |table, cx| {
                cx.background_executor().timer(SETTLE).await;
                let _ = table.update(cx, |state, cx| {
                    state.delegate_mut().rest_elapsed(cx);
                });
            }));
        } else {
            for page in plan.pages {
                self.request_page(page, cx);
            }
        }
    }

    fn schedule_save(&mut self, cx: &mut Context<TableState<Self>>) {
        self.dirty = true;
        let ui = self.ui.clone();
        let name = self.name.clone();
        self.save = Some(cx.spawn(async move |table, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = table.update(cx, |state, _| {
                state.delegate_mut().flush_save(&ui, &name);
            });
        }));
    }

    fn flush_save(&mut self, ui: &UiCx, name: &str) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        if let Some(value) = self.layout.save_value() {
            ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
                key: ColumnLayout::setting_key(name),
                value,
            }));
        }
    }
}

impl Drop for TrackDelegate {
    fn drop(&mut self) {
        if self.dirty {
            let ui = self.ui.clone();
            let name = self.name.clone();
            self.flush_save(&ui, &name);
        }
    }
}

impl TableDelegate for TrackDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.layout.visible_count() + usize::from(self.checkboxes)
    }

    fn rows_count(&self, _: &App) -> usize {
        self.pager.rows_count()
    }

    fn column(&self, col_ix: usize, _: &App) -> TableColumn {
        let Some(col_ix) = self.data_column(col_ix) else {
            return TableColumn::new("selection", crate::t!("kit.select-all"))
                .width(gpui_kit::px(CHECK_WIDTH))
                .fixed_left()
                .resizable(false)
                .movable(false)
                .selectable(false)
                .p_0();
        };
        self.layout
            .table_columns(self.source.can_sort())
            .into_iter()
            .nth(col_ix)
            .unwrap_or_else(|| TableColumn::new("", ""))
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let Some(col_ix) = self.data_column(col_ix) else { return };
        let before = self.layout.track_sort();
        let layout_changed = self.layout.set_sort(col_ix, sort);
        let after = self.layout.track_sort();
        if before != after {
            self.restart(0, cx);
            cx.defer_in(window, |state, _, cx| {
                state.clear_selection(cx);
                state.scroll_to_row(0, cx);
            });
        }
        if layout_changed {
            self.schedule_save(cx);
        }
        cx.notify();
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        cells::render_th(self, col_ix, window, cx)
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        cells::render_tr(self, row_ix, window, cx)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        cells::render_td(self, row_ix, col_ix, window, cx)
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &App) -> Option<SharedString> {
        cells::cell_label(self, row_ix, col_ix)
    }

    fn render_empty(&mut self, _window: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        cells::render_empty(self, cx)
    }

    fn context_menu(
        &mut self,
        row_ix: usize,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        let info = self.pager.item(row_ix).map(TrackInfo::from_track);
        let chosen = self.chosen(row_ix);
        let start = self
            .pager
            .item(row_ix)
            .filter(|_| chosen.count == 1)
            .map(|track| track.id);
        Menu::rows(self.ui.clone(), chosen, start, info).apply_in(menu, window, cx)
    }

    fn visible_rows_changed(
        &mut self,
        visible_range: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let rows = self.pager.pagination().range();
        let plan = self.pager.visible_changed(
            rows.start + visible_range.start.min(rows.len())..rows.start + visible_range.end.min(rows.len()),
        );
        self.apply_plan(plan, cx);
    }

    fn move_column(&mut self, col_ix: usize, to_ix: usize, _window: &mut Window, cx: &mut Context<TableState<Self>>) {
        let (Some(from), Some(to)) = (self.data_column(col_ix), self.data_column(to_ix)) else {
            return;
        };
        self.layout.move_column(from, to);
        self.schedule_save(cx);
    }
}
