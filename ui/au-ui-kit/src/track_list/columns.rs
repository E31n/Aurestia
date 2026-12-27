//! The columns of a track list: width, order, visibility and sorting, kept per list.

use au_contracts::engine::{SettingKey, TrackSort, TrackSortKey};
use gpui_kit::component::table::{Column as TableColumn, ColumnSort};
use gpui_kit::{Pixels, SharedString, px};
use serde::{Deserialize, Serialize};

use crate::registry::UiCx;
use crate::t;

/// The bar at the right edge lies over the rows. Nothing should hide below it.
const SCROLLBAR: f32 = 16.0;

/// What a track list can show of a song.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Column {
    Number,
    Title,
    Artist,
    Album,
    Duration,
    Added,
    Plays,
    Rating,
    Like,
}

impl Column {
    pub const ALL: [Self; 9] = [
        Self::Number,
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::Duration,
        Self::Added,
        Self::Plays,
        Self::Rating,
        Self::Like,
    ];

    pub fn label(self) -> SharedString {
        match self {
            Self::Number => t!("kit.column.number"),
            Self::Title => t!("kit.column.title"),
            Self::Artist => t!("kit.column.artist"),
            Self::Album => t!("kit.column.album"),
            Self::Duration => t!("kit.column.duration"),
            Self::Added => t!("kit.column.added"),
            Self::Plays => t!("kit.column.plays"),
            Self::Rating => t!("kit.column.rating"),
            Self::Like => t!("kit.column.like"),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Title => "title",
            Self::Artist => "artist",
            Self::Album => "album",
            Self::Duration => "duration",
            Self::Added => "added",
            Self::Plays => "plays",
            Self::Rating => "rating",
            Self::Like => "like",
        }
    }

    fn default_width(self) -> f32 {
        match self {
            Self::Number => 48.0,
            Self::Title => 320.0,
            Self::Artist => 180.0,
            Self::Album => 200.0,
            Self::Duration => 76.0,
            Self::Added => 108.0,
            Self::Plays => 72.0,
            Self::Rating => 92.0,
            Self::Like => 52.0,
        }
    }

    fn min_width(self) -> f32 {
        match self {
            Self::Number | Self::Like => 44.0,
            Self::Duration | Self::Plays => 60.0,
            _ => 80.0,
        }
    }

    fn max_width(self) -> f32 {
        match self {
            Self::Title => 900.0,
            Self::Number | Self::Like => 120.0,
            _ => 600.0,
        }
    }

    fn sort_key(self) -> Option<TrackSortKey> {
        match self {
            Self::Title => Some(TrackSortKey::Title),
            Self::Artist => Some(TrackSortKey::Artist),
            Self::Album => Some(TrackSortKey::Album),
            Self::Duration => Some(TrackSortKey::Duration),
            Self::Added => Some(TrackSortKey::Added),
            Self::Plays => Some(TrackSortKey::PlayCount),
            Self::Rating => Some(TrackSortKey::Rating),
            Self::Number | Self::Like => None,
        }
    }

    pub(super) fn centered(self) -> bool {
        matches!(self, Self::Number | Self::Rating | Self::Like)
    }

    pub(super) fn right_aligned(self) -> bool {
        matches!(self, Self::Duration | Self::Plays)
    }

    /// Longer texts need more room, numbers and dates never do.
    fn stretches(self) -> bool {
        matches!(self, Self::Title | Self::Artist | Self::Album)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct ColumnSlot {
    pub column: Column,
    pub width: f32,
    #[serde(default = "default_true")]
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct SortChoice {
    pub column: Column,
    pub descending: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct ColumnLayout {
    #[serde(default)]
    pub columns: Vec<ColumnSlot>,
    #[serde(default)]
    pub sort: Option<SortChoice>,
    /// Somebody has set a width by hand. Until then the texts share the room there is.
    #[serde(default)]
    pub by_hand: bool,
    /// How wide the list is. 0 before it was drawn.
    #[serde(skip)]
    pub room: f32,
}

impl ColumnLayout {
    fn defaults(columns: &[Column], hidden: &[Column]) -> Self {
        let mut ordered = Vec::new();
        for column in if columns.is_empty() { &Column::ALL[..] } else { columns } {
            if !ordered.contains(column) {
                ordered.push(*column);
            }
        }
        let sort = if ordered.contains(&Column::Title) {
            Some(SortChoice {
                column: Column::Title,
                descending: false,
            })
        } else {
            ordered
                .iter()
                .find(|column| column.sort_key().is_some())
                .map(|column| SortChoice {
                    column: *column,
                    descending: false,
                })
        };
        let hide = ordered.iter().any(|column| !hidden.contains(column));
        Self {
            columns: ordered
                .into_iter()
                .map(|column| ColumnSlot {
                    column,
                    width: column.default_width(),
                    visible: !hide || !hidden.contains(&column),
                })
                .collect(),
            sort,
            by_hand: false,
            room: 0.0,
        }
    }

    /// Loads what was saved under `ui.<name>` and fills in whatever the defaults have that the saved value
    /// does not know.
    pub fn load(ui: &UiCx, name: &str, columns: &[Column], hidden: &[Column]) -> Self {
        let defaults = Self::defaults(columns, hidden);
        let saved = {
            let settings = ui.engine.slices().settings.borrow();
            settings.ui::<Self>(name)
        };
        match saved {
            Some(saved) => defaults.merge(saved),
            None => defaults,
        }
    }

    fn merge(self, saved: Self) -> Self {
        let allowed = self.all_columns();
        let mut merged: Vec<ColumnSlot> = Vec::new();
        for slot in saved.columns {
            if allowed.contains(&slot.column) && !merged.iter().any(|other| other.column == slot.column) {
                merged.push(ColumnSlot {
                    column: slot.column,
                    width: slot.width.clamp(slot.column.min_width(), slot.column.max_width()),
                    visible: slot.visible,
                });
            }
        }
        for slot in self.columns {
            if !merged.iter().any(|other| other.column == slot.column) {
                merged.push(slot);
            }
        }
        if merged.iter().all(|slot| !slot.visible)
            && let Some(first) = merged.first_mut()
        {
            first.visible = true;
        }
        let sort = saved
            .sort
            .filter(|choice| allowed.contains(&choice.column) && choice.column.sort_key().is_some())
            .or(self.sort);
        Self {
            columns: merged,
            sort,
            by_hand: saved.by_hand,
            room: 0.0,
        }
    }

    pub fn save_value(&self) -> Option<serde_json::Value> {
        serde_json::to_value(self).ok()
    }

    pub fn setting_key(name: &str) -> SettingKey {
        SettingKey::Ui(name.to_owned())
    }

    pub fn track_sort(&self) -> TrackSort {
        self.sort
            .and_then(|choice| {
                choice.column.sort_key().map(|by| TrackSort {
                    by,
                    descending: choice.descending,
                })
            })
            .unwrap_or_default()
    }

    pub fn all_columns(&self) -> Vec<Column> {
        self.columns.iter().map(|slot| slot.column).collect()
    }

    pub fn visible_count(&self) -> usize {
        self.columns.iter().filter(|slot| slot.visible).count()
    }

    pub fn is_visible(&self, column: Column) -> bool {
        self.columns.iter().any(|slot| slot.column == column && slot.visible)
    }

    pub fn visible_column(&self, col_ix: usize) -> Option<Column> {
        self.columns
            .iter()
            .filter(|slot| slot.visible)
            .nth(col_ix)
            .map(|slot| slot.column)
    }

    /// By how much the columns with texts are wider than they say, so that all of them fill the list.
    fn stretch(&self) -> f32 {
        if self.by_hand || self.room <= 0.0 {
            return 1.0;
        }
        let (mut texts, mut others) = (0.0, SCROLLBAR);
        for slot in self.columns.iter().filter(|slot| slot.visible) {
            *(if slot.column.stretches() {
                &mut texts
            } else {
                &mut others
            }) += slot.width;
        }
        if texts > 0.0 {
            ((self.room - others) / texts).max(0.5)
        } else {
            1.0
        }
    }

    pub fn table_columns(&self, sortable: bool) -> Vec<TableColumn> {
        let stretch = self.stretch();
        self.columns
            .iter()
            .filter(|slot| slot.visible)
            .map(|slot| {
                let column = slot.column;
                let width = if column.stretches() {
                    (slot.width * stretch)
                        .floor()
                        .clamp(column.min_width(), column.max_width())
                } else {
                    slot.width
                };
                let mut table = TableColumn::new(column.key(), column.label())
                    .width(px(width))
                    .min_width(px(column.min_width()))
                    .max_width(px(column.max_width()));
                if column.centered() {
                    table = table.text_center();
                } else if column.right_aligned() {
                    table = table.text_right();
                }
                if sortable && column.sort_key().is_some() {
                    table = table.sort(self.column_sort(column));
                }
                table
            })
            .collect()
    }

    fn column_sort(&self, column: Column) -> ColumnSort {
        match self.sort {
            Some(choice) if choice.column == column && column.sort_key().is_some() => {
                if choice.descending {
                    ColumnSort::Descending
                } else {
                    ColumnSort::Ascending
                }
            }
            _ => ColumnSort::Default,
        }
    }

    pub fn set_sort(&mut self, col_ix: usize, sort: ColumnSort) -> bool {
        let Some(column) = self.visible_column(col_ix) else {
            return false;
        };
        if column.sort_key().is_none() {
            return false;
        }
        let next = match sort {
            ColumnSort::Ascending => Some(SortChoice {
                column,
                descending: false,
            }),
            ColumnSort::Descending => Some(SortChoice {
                column,
                descending: true,
            }),
            ColumnSort::Default => None,
        };
        if self.sort == next {
            return false;
        }
        self.sort = next;
        true
    }

    pub fn set_widths(&mut self, widths: &[Pixels]) {
        self.by_hand = true;
        for (slot, width) in self.columns.iter_mut().filter(|slot| slot.visible).zip(widths) {
            slot.width = width.as_f32().clamp(slot.column.min_width(), slot.column.max_width());
        }
    }

    pub fn move_column(&mut self, from: usize, to: usize) {
        let mut visible: Vec<ColumnSlot> = self.columns.iter().filter(|slot| slot.visible).cloned().collect();
        let mut hidden: Vec<ColumnSlot> = self.columns.iter().filter(|slot| !slot.visible).cloned().collect();
        if from >= visible.len() || to >= visible.len() || from == to {
            return;
        }
        let slot = visible.remove(from);
        visible.insert(to, slot);
        visible.append(&mut hidden);
        self.columns = visible;
    }

    pub fn set_visible(&mut self, column: Column, visible: bool) -> bool {
        if !visible && self.visible_count() <= 1 {
            return false;
        }
        let Some(slot) = self.columns.iter_mut().find(|slot| slot.column == column) else {
            return false;
        };
        if slot.visible == visible {
            return false;
        }
        slot.visible = visible;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_columns_remain_available_and_saved_choices_win() {
        let hidden = [Column::Added, Column::Plays, Column::Rating];
        let mut layout = ColumnLayout::defaults(&Column::ALL, &hidden);
        assert_eq!(layout.all_columns(), Column::ALL);
        for column in hidden {
            assert!(!layout.is_visible(column));
        }
        assert!(layout.set_visible(Column::Rating, true));
        assert!(layout.set_visible(Column::Artist, false));
        let mut saved: ColumnLayout = serde_json::from_value(layout.save_value().unwrap()).unwrap();
        saved.columns.retain(|slot| slot.column != Column::Added);
        let loaded = ColumnLayout::defaults(&Column::ALL, &hidden).merge(saved);
        assert!(loaded.is_visible(Column::Rating));
        assert!(!loaded.is_visible(Column::Artist));
        assert!(!loaded.is_visible(Column::Added));
        assert!(!loaded.is_visible(Column::Plays));
    }
}
