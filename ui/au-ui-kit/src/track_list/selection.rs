//! The table owns membership and range anchors. Queue actions also need the order of the picks.

use std::rc::Rc;

use gpui_kit::component::input::SelectAll;
use gpui_kit::component::table::{TableDelegate as _, TableState};
use gpui_kit::{Context, Focusable as _, KeyDownEvent, Modifiers, Window};

use super::delegate::TrackDelegate;

type Table = TableState<TrackDelegate>;

#[derive(Clone, Default)]
pub(super) struct SelectionSnapshot {
    pub rows: Rc<[usize]>,
    // Mirror DataTable's private anchor for Shift-right-click.
    pub anchor: Option<usize>,
    // Kept separately so rendering a drag target doesn't scan every selected row.
    sorted: Rc<[usize]>,
    pub all: bool,
}

impl SelectionSnapshot {
    pub fn contains(&self, row: usize) -> bool {
        self.all || self.sorted.binary_search(&row).is_ok()
    }

    pub fn select_all(&mut self) {
        *self = Self {
            all: true,
            ..Self::default()
        };
    }

    fn update(&mut self, sorted: Vec<usize>, lead: Option<usize>) {
        let mut rows = Vec::with_capacity(sorted.len());
        if self.all {
            rows.extend_from_slice(&sorted);
        } else {
            rows.extend(
                self.rows
                    .iter()
                    .copied()
                    .filter(|row| sorted.binary_search(row).is_ok()),
            );
            let added = sorted.iter().copied().filter(|row| !self.contains(*row));
            // Shift can add many rows at once. Visit them towards the new lead.
            // Ctrl navigation can move the cursor independently of the last pick.
            // A descending range ends at its lowest row, even across existing picks.
            if lead.is_some_and(|lead| added.clone().next().is_some_and(|first| lead <= first)) {
                rows.extend(added.rev());
            } else {
                rows.extend(added);
            }
        }
        *self = Self {
            rows: rows.into(),
            anchor: self.anchor,
            sorted: sorted.into(),
            all: false,
        };
    }
}

pub(super) fn context_click(
    state: &mut Table,
    row: usize,
    mods: Modifiers,
    window: &mut Window,
    cx: &mut Context<Table>,
) {
    if row >= state.delegate().rows_count(cx) {
        return;
    }
    window.focus(&state.focus_handle(cx), cx);
    state.delegate_mut().before_click = None;
    state.delegate_mut().cursor = None;
    let selected = state.is_row_selected(row, cx);
    let keep = selected || mods.secondary(cx);
    let rows = if keep { state.selected_rows(cx) } else { Vec::new() };
    // set_selected_rows keeps DataTable's menu target intact and sets the lead
    // without scrolling. The selection observer retains the order of prior picks.
    if mods.shift {
        let anchor = state
            .delegate()
            .selection
            .anchor
            .or(state.selected_row())
            .filter(|&i| i < state.delegate().rows_count(cx) && (!selected || state.is_row_selected(i, cx)))
            .unwrap_or(row);
        state.delegate_mut().selection.anchor = Some(anchor);
        // The first argument anchors both the next keyboard range and the
        // next mouse range. A right click inside the group adds no new rows.
        let range = (!selected)
            .then(|| anchor.min(row)..=anchor.max(row))
            .into_iter()
            .flatten();
        state.set_selected_rows([anchor].into_iter().chain(rows).chain(range).chain([row]), cx);
    } else {
        state.set_selected_rows([row].into_iter().chain(rows).chain([row]), cx);
    }
    // The context menu may be constructed in this same pointer dispatch,
    // before the selection observer has run. Match its actions to the row now.
    changed(state, cx);
}

pub(super) fn changed(state: &mut Table, cx: &mut Context<Table>) {
    // Only the SelectAll action means source order. Picking every row individually
    // can give a completely different queue.
    if state.delegate().selection.all && state.selected_row_count(cx) == state.delegate().rows_count(cx) {
        return;
    }
    let rows = state.selected_rows(cx);
    let lead = state.selected_row();
    state.delegate_mut().selection.update(rows, lead);
}

pub(super) fn double_click(state: &mut Table, row: usize, window: &mut Window, cx: &mut Context<Table>) {
    // Both clicks have already gone through the table's single-click handler.
    if let Some((first, selection)) = state.delegate_mut().before_click.take()
        && first == row
    {
        if selection.all {
            window.dispatch_action(Box::new(SelectAll), cx);
        } else {
            state.set_selected_rows(selection.rows.iter().copied(), cx);
        }
        state.delegate_mut().selection = selection;
    }
    state.delegate().play(row, window, cx);
}

pub(super) fn key_down(state: &mut Table, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Table>) {
    let key = event.keystroke.key.as_str();
    let mods = event.keystroke.modifiers;
    let total = state.delegate().rows_count(cx);
    if key == "enter" && !mods.modified() {
        let delegate = state.delegate();
        let selection = &delegate.selection;
        let first = if selection.all {
            Some(0)
        } else {
            selection.rows.first().copied()
        };
        if !event.is_held
            && let Some(row) = first.filter(|row| *row < total)
        {
            delegate.play(row, window, cx);
        }
        cx.stop_propagation();
        return;
    }

    // Plain navigation, Shift ranges and Select All belong to DataTable.
    if !mods.secondary(cx) || mods.alt || total == 0 {
        return;
    }
    let current = state
        .delegate()
        .cursor
        .or(state.selected_row())
        .filter(|row| *row < total);
    let row = match key {
        "up" => current.unwrap_or(0).saturating_sub(1),
        "down" => current.map_or(0, |row| (row + 1).min(total - 1)),
        "home" => 0,
        "end" => total - 1,
        "space" if !mods.shift => current.unwrap_or(0),
        _ => return,
    };
    cx.stop_propagation();
    if key == "space" {
        if event.is_held {
            return;
        }
        toggle(state, row, window, cx);
    } else if mods.shift {
        let anchor = current.unwrap_or(row);
        let rows = state.selected_rows(cx);
        let range = anchor.min(row)..=anchor.max(row);
        state.set_selected_rows([anchor].into_iter().chain(rows).chain(range).chain([row]), cx);
    } else {
        state.delegate_mut().cursor = Some(row);
    }
    if !state.visible_range().rows().contains(&row) {
        state.scroll_to_row(row, cx);
    }
    cx.notify();
}

pub(super) fn toggle(state: &mut Table, row: usize, window: &mut Window, cx: &mut Context<Table>) {
    let mut rows = state.selected_rows(cx);
    if state.is_row_selected(row, cx) {
        rows.retain(|&other| other != row);
        state.set_selected_rows(rows, cx);
        // The lead can be unselected. Keep the keyboard cursor there for another toggle.
        cx.defer_in(window, move |state, _, cx| {
            state.delegate_mut().cursor = Some(row);
            cx.notify();
        });
    } else {
        // The first and last indices set the table's anchor and lead, respectively.
        state.set_selected_rows([row].into_iter().chain(rows).chain([row]), cx);
    }
}
