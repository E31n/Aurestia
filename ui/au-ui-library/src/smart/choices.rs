//! The labels and values offered by each part of a rule.
use std::rc::Rc;

use au_contracts::engine::{RuleField as F, RuleOp as Op, TrackSort, TrackSortKey as Sort};
use au_contracts::model::Codec;
use au_ui_kit::controls::{ButtonVariants as _, DropdownMenu as _, Sizable as _, button};
use au_ui_kit::t;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::{AnyElement, Context, ElementId, IntoElement, SharedString, Styled, px};

use super::Editor;
use super::rules::{Draft, Row, keys, operators};

pub(super) type Choices<T> = Vec<(T, SharedString)>;

pub(super) fn fields() -> Choices<F> {
    vec![
        (F::Genre, t!("smart.genre")),
        (F::Title, t!("smart.title")),
        (F::Artist, t!("smart.artist")),
        (F::Album, t!("smart.album")),
        (F::AlbumArtist, t!("smart.album-artist")),
        (F::Year, t!("smart.year")),
        (F::DurationMs, t!("smart.duration")),
        (F::Rating, t!("smart.rating")),
        (F::Liked, t!("smart.liked")),
        (F::PlayCount, t!("smart.plays")),
        (F::SkipCount, t!("smart.skips")),
        (F::LastPlayed, t!("smart.last")),
        (F::Added, t!("smart.added")),
        (F::Bpm, t!("smart.bpm")),
        (F::Key, t!("smart.key")),
        (F::Codec, t!("smart.codec")),
        (F::Lossless, t!("smart.lossless")),
        (F::Source, t!("smart.source")),
        (F::InPlaylist, t!("smart.playlist")),
    ]
}

pub(super) fn sorts() -> Choices<TrackSort> {
    [
        (Sort::Added, t!("smart.sort-added-desc"), t!("smart.sort-added-asc")),
        (Sort::LastPlayed, t!("smart.sort-last-desc"), t!("smart.sort-last-asc")),
        (Sort::Title, t!("smart.sort-title-desc"), t!("smart.sort-title-asc")),
        (Sort::Artist, t!("smart.sort-artist-desc"), t!("smart.sort-artist-asc")),
        (Sort::Album, t!("smart.sort-album-desc"), t!("smart.sort-album-asc")),
        (Sort::PlayCount, t!("smart.sort-plays-desc"), t!("smart.sort-plays-asc")),
        (
            Sort::Duration,
            t!("smart.sort-duration-desc"),
            t!("smart.sort-duration-asc"),
        ),
        (Sort::Rating, t!("smart.sort-rating-desc"), t!("smart.sort-rating-asc")),
    ]
    .into_iter()
    .flat_map(|(by, desc, asc)| {
        [
            (TrackSort { by, descending: true }, desc),
            (TrackSort { by, descending: false }, asc),
        ]
    })
    .collect()
}

fn comparisons(field: F) -> Choices<(Op, bool)> {
    let mut choices = Vec::new();
    for &op in operators(field) {
        let (yes, no) = match op {
            Op::Is => (t!("smart.is"), t!("smart.is-not")),
            Op::Contains => (t!("smart.contains"), t!("smart.not-contains")),
            Op::StartsWith => (t!("smart.starts"), t!("smart.not-starts")),
            Op::GreaterThan => (t!("smart.greater"), t!("smart.not-greater")),
            Op::LessThan => (t!("smart.less"), t!("smart.not-less")),
            Op::Between => (t!("smart.between"), t!("smart.not-between")),
            Op::WithinDays => (t!("smart.within"), t!("smart.not-within")),
            _ => continue,
        };
        choices.push(((op, false), yes));
        choices.push(((op, true), no));
    }
    choices
}

fn codecs() -> Choices<String> {
    [
        (Codec::Flac, t!("smart.codec-flac")),
        (Codec::Alac, t!("smart.codec-alac")),
        (Codec::Wav, t!("smart.codec-wav")),
        (Codec::Aiff, t!("smart.codec-aiff")),
        (Codec::Mp3, t!("smart.codec-mp3")),
        (Codec::Aac, t!("smart.codec-aac")),
        (Codec::HeAac, t!("smart.codec-he-aac")),
        (Codec::Opus, t!("smart.codec-opus")),
        (Codec::Vorbis, t!("smart.codec-vorbis")),
        (Codec::Other, t!("smart.other")),
    ]
    .into_iter()
    .filter_map(|(codec, label)| {
        let value = serde_json::to_value(codec).ok()?;
        Some((value.as_str()?.to_owned(), label))
    })
    .collect()
}

impl Editor {
    pub(super) fn values(&self, field: F) -> Option<Choices<String>> {
        Some(match field {
            F::Source => self
                .ui
                .engine
                .slices()
                .sources
                .borrow()
                .sources
                .iter()
                .map(|source| (source.config.id.0.to_string(), source.config.name.clone().into()))
                .collect(),
            F::InPlaylist => self.playlists.clone(),
            F::Key => keys().map(|code| (code.clone(), code.into())).collect(),
            F::Codec => codecs(),
            F::Rating => (1..=5)
                .map(|n| (n.to_string(), t!("smart.rating-value", count = n)))
                .collect(),
            _ => return None,
        })
    }

    pub(super) fn operator(&self, i: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        if matches!(row.field, F::Liked | F::Lossless) {
            return self.menu(
                ("smart-op", i),
                (row.first == "true") != row.negate,
                vec![(true, t!("smart.on")), (false, t!("smart.off"))],
                move |draft, on| {
                    let row = &mut draft.rows[i];
                    row.first = (on != row.negate).to_string();
                },
                cx,
            );
        }
        self.menu(
            ("smart-op", i),
            (row.op, row.negate),
            comparisons(row.field),
            move |draft, (op, negate)| {
                let row = &mut draft.rows[i];
                row.op = op;
                row.negate = negate;
                if op != Op::Between {
                    row.second.clear();
                }
            },
            cx,
        )
    }

    pub(super) fn menu<T: Clone + PartialEq + 'static>(
        &self,
        id: impl Into<ElementId>,
        current: T,
        choices: Choices<T>,
        change: impl Fn(&mut Draft, T) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = choices
            .iter()
            .find(|(value, _)| *value == current)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| t!("smart.choose"));
        let editor = cx.weak_entity();
        let change = Rc::new(change);
        let open = self.menu_open.clone();
        button(id, label)
            .secondary()
            .small()
            .max_w(px(252.))
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu.scrollable(true).max_h(px(320.)).max_w(px(300.));
                if choices.is_empty() {
                    return menu.label(t!("smart.no-options"));
                }
                for (value, label) in &choices {
                    let editor = editor.clone();
                    let change = change.clone();
                    let selected = value.clone();
                    menu = menu.item(PopupMenuItem::new(label.clone()).checked(value == &current).on_click(
                        move |_, _, cx| {
                            let _ = editor.update(cx, |view, cx| {
                                change(&mut view.draft, selected.clone());
                                view.changed(cx);
                            });
                        },
                    ));
                }
                menu
            })
            .on_open_change(move |shown, _, _| open.set(*shown))
            .into_any_element()
    }
}
