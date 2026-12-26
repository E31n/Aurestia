//! The table delegate of a track list: pages, selection actions, columns and saving.

use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use au_contracts::engine::{Intent, PlayTarget, QueryResult, QueueIntent, SettingsIntent, Start};
use au_contracts::ids::{PlaylistId, TrackId};
use au_contracts::model::Track;
use gpui_kit::component::table::{Column as TableColumn, ColumnSort, TableDelegate, TableEvent, TableState};
use gpui_kit::{App, Context, IntoElement, SharedString, Subscription, Task, Window};

use super::cells;
use super::columns::{Column, ColumnLayout};
use super::menu::{Menu, TrackInfo, dispatch_action, open_create_playlist_dialog};
use super::pages::{PAGE_SIZE, Pager, Plan, SETTLE};
use super::source::PageSource;
use crate::controls::PopupMenu;
use crate::registry::UiCx;

const SAVE_DELAY: Duration = Duration::from_millis(500);

#[derive(Clone, Default)]
pub(super) struct SelectionSnapshot {
    pub rows: Vec<usize>,
    pub all: bool,
}

#[derive(Clone)]
pub(super) struct Chosen {
    pub rows: Vec<usize>,
    pub all: bool,
    pub start_row: Option<usize>,
}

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
    pub playing: Option<TrackId>,
    pub selection: SelectionSnapshot,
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
            playing: None,
            selection: SelectionSnapshot::default(),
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
        let changed = (self.layout.room - width).abs() > 0.5;
        self.layout.room = width;
        changed && !self.layout.by_hand
    }

    pub(super) fn set_playing(&mut self, id: Option<TrackId>, cx: &mut Context<TableState<Self>>) {
        if self.playing != id {
            self.playing = id;
            cx.notify();
        }
    }

    pub(super) fn on_revision(&mut self, revision: u64, cx: &mut Context<TableState<Self>>) {
        if let Some(plan) = self.pager.set_revision(revision) {
            self.rest = None;
            for page in plan.pages {
                self.request_page(page, cx);
            }
        }
    }

    pub(super) fn on_table_event(&mut self, event: &TableEvent, cx: &mut Context<TableState<Self>>) {
        match event {
            TableEvent::DoubleClickedRow(row_ix) => {
                self.play_row(*row_ix);
            }
            TableEvent::ColumnWidthsChanged(widths) => {
                self.layout.set_widths(widths);
                self.schedule_save(cx);
            }
            _ => {}
        }
    }

    pub(super) fn toggle_column(&mut self, column: Column, cx: &mut Context<TableState<Self>>) {
        let visible = !self.layout.is_visible(column);
        if self.layout.set_visible(column, visible) {
            self.schedule_save(cx);
        }
    }

    pub(super) fn play_row(&mut self, row_ix: usize) -> bool {
        let Some(id) = self.pager.item(row_ix).map(|track| track.id) else {
            return false;
        };
        let what = match self.source.target(self.layout.track_sort()) {
            Some(target) => target,
            None => {
                let ids: Vec<TrackId> = self
                    .pager
                    .loaded_rows()
                    .into_iter()
                    .map(|(_, track)| track.id)
                    .collect();
                if ids.is_empty() {
                    return false;
                }
                PlayTarget::Tracks(ids)
            }
        };
        self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what,
            start: Start::Song { id },
            shuffle: None,
        }));
        true
    }

    pub(super) fn play_all(&mut self) {
        let what = match self.source.target(self.layout.track_sort()) {
            Some(target) => target,
            None => {
                let ids: Vec<TrackId> = self
                    .pager
                    .loaded_rows()
                    .into_iter()
                    .map(|(_, track)| track.id)
                    .collect();
                if ids.is_empty() {
                    return;
                }
                PlayTarget::Tracks(ids)
            }
        };
        let start = self
            .pager
            .item(0)
            .map(|track| track.id)
            .or_else(|| self.pager.loaded_rows().first().map(|(_, track)| track.id))
            .map(|id| Start::Song { id })
            .unwrap_or(Start::First);
        self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what,
            start,
            shuffle: None,
        }));
    }

    pub(super) fn drag_ids(&self, row_ix: usize, track_id: TrackId) -> Vec<TrackId> {
        if self.selection.all {
            let ids: Vec<TrackId> = self
                .pager
                .loaded_rows()
                .into_iter()
                .map(|(_, track)| track.id)
                .collect();
            return if ids.is_empty() { vec![track_id] } else { ids };
        }
        if self.selection.rows.contains(&row_ix) {
            let ids: Vec<TrackId> = self
                .selection
                .rows
                .iter()
                .filter_map(|row| self.pager.item(*row).map(|track| track.id))
                .collect();
            if !ids.is_empty() {
                return ids;
            }
        }
        vec![track_id]
    }

    pub(super) fn perform_menu_action(
        &mut self,
        chosen: Chosen,
        action: MenuAction,
        cx: &mut Context<TableState<Self>>,
    ) {
        let sort = self.layout.track_sort();
        if chosen.all
            && let Some(what) = self.source.target(sort)
        {
            let start = chosen
                .start_row
                .and_then(|row| self.pager.item(row).map(|track| track.id))
                .or_else(|| self.pager.item(0).map(|track| track.id))
                .map(|id| Start::Song { id })
                .unwrap_or(Start::First);
            dispatch_action(&self.ui, action, what, start);
            return;
        }
        if chosen.rows.is_empty() && !chosen.all {
            return;
        }
        let target_rows: Vec<usize> = if chosen.all {
            (0..self.pager.rows_count()).collect()
        } else {
            chosen.rows.clone()
        };
        let mut known: BTreeMap<usize, TrackId> = BTreeMap::new();
        let mut missing_pages: Vec<u32> = Vec::new();
        for &row in &target_rows {
            if let Some(track) = self.pager.item(row) {
                known.insert(row, track.id);
            } else {
                let page = (row / PAGE_SIZE as usize) as u32;
                if !missing_pages.contains(&page) {
                    missing_pages.push(page);
                }
            }
        }
        if let Some(row) = chosen.start_row
            && !known.contains_key(&row)
        {
            let page = (row / PAGE_SIZE as usize) as u32;
            if !missing_pages.contains(&page) {
                missing_pages.push(page);
            }
        }
        let start_known = chosen.start_row.and_then(|row| known.get(&row).copied());
        if missing_pages.is_empty() {
            let ids: Vec<TrackId> = target_rows.iter().filter_map(|row| known.get(row).copied()).collect();
            if ids.is_empty() {
                return;
            }
            let start = start_known
                .or_else(|| ids.first().copied())
                .map(|id| Start::Song { id })
                .unwrap_or(Start::First);
            dispatch_action(&self.ui, action, PlayTarget::Tracks(ids), start);
            return;
        }
        let ui = self.ui.clone();
        let source = self.source.clone();
        let start_row = chosen.start_row;
        let task = cx.spawn(async move |_table, _cx| {
            let mut extra: BTreeMap<usize, TrackId> = BTreeMap::new();
            for page in missing_pages {
                let query = source.query(sort, page * PAGE_SIZE, PAGE_SIZE);
                let Ok(answer) = ui.engine.query(query).await else {
                    continue;
                };
                if let QueryResult::Tracks(page_data) = answer {
                    let base = page as usize * PAGE_SIZE as usize;
                    for (offset, track) in page_data.items.iter().enumerate() {
                        extra.insert(base + offset, track.id);
                    }
                }
            }
            let ids: Vec<TrackId> = target_rows
                .iter()
                .filter_map(|row| known.get(row).copied().or_else(|| extra.get(row).copied()))
                .collect();
            if ids.is_empty() {
                return;
            }
            let start_id = start_known
                .or_else(|| start_row.and_then(|row| extra.get(&row).copied()))
                .or_else(|| ids.first().copied());
            let start = start_id.map(|id| Start::Song { id }).unwrap_or(Start::First);
            dispatch_action(&ui, action, PlayTarget::Tracks(ids), start);
        });
        task.detach();
    }

    pub(super) fn create_playlist_from(
        &mut self,
        chosen: Chosen,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let sort = self.layout.track_sort();
        if chosen.all
            && let Some(what) = self.source.target(sort)
        {
            open_create_playlist_dialog(what, self.ui.clone(), window, cx);
            return;
        }
        if chosen.rows.is_empty() && !chosen.all {
            return;
        }
        let target_rows: Vec<usize> = if chosen.all {
            (0..self.pager.rows_count()).collect()
        } else {
            chosen.rows.clone()
        };
        let mut known: BTreeMap<usize, TrackId> = BTreeMap::new();
        let mut missing_pages: Vec<u32> = Vec::new();
        for &row in &target_rows {
            if let Some(track) = self.pager.item(row) {
                known.insert(row, track.id);
            } else {
                let page = (row / PAGE_SIZE as usize) as u32;
                if !missing_pages.contains(&page) {
                    missing_pages.push(page);
                }
            }
        }
        if missing_pages.is_empty() {
            let ids: Vec<TrackId> = target_rows.iter().filter_map(|row| known.get(row).copied()).collect();
            if !ids.is_empty() {
                open_create_playlist_dialog(PlayTarget::Tracks(ids), self.ui.clone(), window, cx);
            }
            return;
        }
        let ui = self.ui.clone();
        let source = self.source.clone();
        cx.spawn_in(window, async move |_, cx| {
            let mut extra: BTreeMap<usize, TrackId> = BTreeMap::new();
            for page in missing_pages {
                let query = source.query(sort, page * PAGE_SIZE, PAGE_SIZE);
                let Ok(answer) = ui.engine.query(query).await else {
                    continue;
                };
                if let QueryResult::Tracks(page_data) = answer {
                    let base = page as usize * PAGE_SIZE as usize;
                    for (offset, track) in page_data.items.iter().enumerate() {
                        extra.insert(base + offset, track.id);
                    }
                }
            }
            let ids: Vec<TrackId> = target_rows
                .iter()
                .filter_map(|row| known.get(row).copied().or_else(|| extra.get(row).copied()))
                .collect();
            if ids.is_empty() {
                return;
            }
            let _ = cx.update(|window, cx| {
                open_create_playlist_dialog(PlayTarget::Tracks(ids), ui, window, cx);
            });
        })
        .detach();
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

    fn apply_plan(&mut self, plan: Plan, cx: &mut Context<TableState<Self>>) {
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
        self.layout.visible_count()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.pager.rows_count()
    }

    fn column(&self, col_ix: usize, _: &App) -> TableColumn {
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
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let before = self.layout.track_sort();
        let layout_changed = self.layout.set_sort(col_ix, sort);
        let after = self.layout.track_sort();
        if before != after {
            self.rest = None;
            self.selection = SelectionSnapshot::default();
            let pages = self.pager.restart();
            for page in pages {
                self.request_page(page, cx);
            }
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
        let (rows, all) = if self.selection.all {
            (Vec::new(), true)
        } else if self.selection.rows.contains(&row_ix) {
            (self.selection.rows.clone(), false)
        } else {
            (vec![row_ix], false)
        };
        let chosen = Chosen {
            rows,
            all,
            start_row: Some(row_ix),
        };
        let table = cx.entity();
        Menu::rows(self.ui.clone(), table, chosen, info).apply_in(menu, window, cx)
    }

    fn visible_rows_changed(
        &mut self,
        visible_range: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let plan = self.pager.visible_changed(visible_range);
        self.apply_plan(plan, cx);
    }

    fn move_column(&mut self, col_ix: usize, to_ix: usize, _window: &mut Window, cx: &mut Context<TableState<Self>>) {
        self.layout.move_column(col_ix, to_ix);
        self.schedule_save(cx);
    }
}
