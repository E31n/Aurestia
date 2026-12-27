//! Small parts shared by the library screens: headers, the empty library, song rows.

use au_contracts::engine::SourceState;
use au_contracts::ids::SourceId;
use au_contracts::model::ArtistRef;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, IconName, button, empty_state, skeleton};

use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::button::{Button, ButtonCustomVariant};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, div, px, text,
};

/// Whether there is nothing to show and nothing on its way.
pub(crate) fn library_is_empty(ui: &UiCx) -> bool {
    if ui.engine.slices().library.borrow().tracks != 0 {
        return false;
    }
    let sources = ui.engine.slices().sources.borrow();
    !sources
        .sources
        .iter()
        .any(|source| matches!(&source.state, SourceState::Syncing { .. }))
}

/// The songs are on their way: the first source is being read and has brought nothing yet.
pub(crate) fn library_is_arriving(ui: &UiCx) -> bool {
    ui.engine.slices().library.borrow().tracks == 0 && !library_is_empty(ui)
}

/// Rows without words, and which source is being read.
pub(crate) fn arriving_library_state(ui: &UiCx, cx: &App) -> impl IntoElement + use<> {
    let tokens = *Tokens::get(cx);
    let sources = ui.engine.slices().sources.borrow().clone();
    let reading = sources.sources.iter().find_map(|source| match source.state {
        SourceState::Syncing { done, total } => Some((source.config.name.clone(), done, total)),
        _ => None,
    });
    let words = match reading {
        Some((name, done, Some(total))) if total > 0 => {
            t!("library.arriving-of", source = name, done = done, total = total)
        }
        Some((name, ..)) => t!("library.arriving", source = name),
        None => SharedString::default(),
    };
    v_flex()
        .id("library-arriving")
        .test_support()
        .size_full()
        .overflow_hidden()
        .gap_4()
        .child(
            div()
                .text_size(px(13.0))
                .text_color(tokens.ink_muted)
                .child(text!(words)),
        )
        .children((0..12).map(|row| {
            h_flex()
                .gap_3()
                .flex_shrink_0()
                .child(skeleton(px(40.0), px(40.0)))
                .child(
                    v_flex()
                        .gap_2()
                        .child(skeleton(px(150.0 + (row * 53 % 110) as f32), px(12.0)))
                        .child(skeleton(px(80.0 + (row * 31 % 70) as f32), px(10.0))),
                )
        }))
}

/// One sentence and the way to add music.
pub(crate) fn empty_library_state(ui: &UiCx) -> impl IntoElement {
    let nav = ui.nav.clone();
    empty_state(
        IconName::MusicLibrary2,
        t!("library.empty-title"),
        t!("library.empty-help"),
    )
    .action(
        button("library-add-music", t!("library.empty-action"))
            .primary()
            .on_click(move |_, _, cx| {
                nav.go(
                    Route {
                        kind: RouteKind::Sources,
                        id: None,
                        text: None,
                    },
                    cx,
                );
            }),
    )
}

/// Keeps one focus handle per row of a loaded detail.
#[derive(Default)]
pub(crate) struct FocusPool {
    handles: Vec<FocusHandle>,
}

impl FocusPool {
    pub(crate) fn ensure(&mut self, count: usize, cx: &App) {
        if self.handles.len() != count {
            self.handles.resize_with(count, || cx.focus_handle());
        }
    }

    pub(crate) fn get(&self, index: usize) -> &FocusHandle {
        &self.handles[index]
    }
}

/// A page's detail read: what there is, or that it is gone.
pub(crate) enum Load<T> {
    Loading,
    Ready(T),
    Missing,
    Failed,
}

pub(crate) const SONG_ROW_HEIGHT: f32 = 52.;

pub(crate) fn artists_line(artists: &[ArtistRef]) -> String {
    artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn format_duration_ms(ms: u64) -> String {
    if ms == 0 {
        // Some sources only know it when the song plays.
        return "–".to_owned();
    }
    let total = ms / 1000;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub(crate) fn detail_loading() -> AnyElement {
    h_flex()
        .size_full()
        .items_start()
        .gap_6()
        .child(skeleton(px(232.0), px(232.0)))
        .child(
            v_flex()
                .flex_1()
                .gap_3()
                .child(skeleton(px(280.0), px(28.0)))
                .child(skeleton(px(160.0), px(14.0)))
                .child(skeleton(px(220.0), px(14.0)))
                .child(skeleton(px(160.0), px(36.0))),
        )
        .into_any_element()
}

/// Switched-on sources in order, for filter menus.
pub(crate) fn enabled_sources(ui: &UiCx) -> Vec<(SourceId, String)> {
    ui.engine
        .slices()
        .sources
        .borrow()
        .sources
        .iter()
        .filter(|source| source.config.enabled)
        .map(|source| (source.config.id, source.config.name.clone()))
        .collect()
}

/// A quiet 36 px menu button for header tools, muted until hovered or active.
pub(crate) fn tool_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    spoken_label: impl Into<SharedString>,
    active: bool,
    cx: &App,
) -> Button {
    let tokens = *Tokens::get(cx);
    let fg = if active { tokens.ink } else { tokens.ink_muted };
    let variant = ButtonCustomVariant::new(cx)
        .foreground(fg)
        .hover_foreground(tokens.ink)
        .hover(tokens.pressable(0.07))
        .active(tokens.pressable(0.11));
    button(id, label)
        .custom(variant)
        .h(px(36.0))
        .max_w(px(240.))
        .px(px(10.0))
        .rounded(px(8.0))
        .text_size(px(13.0))
        .dropdown_caret(true)
        .accessibility_label(spoken_label)
}
