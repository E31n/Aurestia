//! Small parts shared by the library screens: headers, the empty library, song rows.

use std::rc::Rc;

use au_contracts::engine::SourceState;
use au_contracts::ids::SourceId;
use au_contracts::model::ArtistRef;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, IconName, button, empty_state, skeleton};
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::button::{Button, ButtonCustomVariant};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FocusHandle, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement, RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _,
    Window, div, px, text,
};

/// A calm page header: a 28 px title and a 14 px muted second line.
#[derive(IntoElement)]
pub(crate) struct PageHeader {
    title: SharedString,
    subtitle: SharedString,
}

pub(crate) fn page_header(title: impl Into<SharedString>, subtitle: impl Into<SharedString>) -> PageHeader {
    PageHeader {
        title: title.into(),
        subtitle: subtitle.into(),
    }
}

impl RenderOnce for PageHeader {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        v_flex()
            .flex_shrink_0()
            .w_full()
            .gap_1()
            .child(
                div()
                    .text_size(px(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(self.title)),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(self.subtitle)),
            )
    }
}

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
}

/// A song of an album or an artist's top songs.
#[derive(IntoElement)]
pub(crate) struct SongRow {
    id: ElementId,
    focus: FocusHandle,
    number: SharedString,
    title: SharedString,
    artists: Option<SharedString>,
    duration: SharedString,
    play: Rc<dyn Fn()>,
}

pub(crate) fn song_row(
    id: ElementId,
    focus: &FocusHandle,
    number: impl Into<SharedString>,
    title: impl Into<SharedString>,
    artists: Option<SharedString>,
    duration: impl Into<SharedString>,
    play: impl Fn() + 'static,
) -> SongRow {
    SongRow {
        id,
        focus: focus.clone(),
        number: number.into(),
        title: title.into(),
        artists,
        duration: duration.into(),
        play: Rc::new(play),
    }
}

impl RenderOnce for SongRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let label: SharedString = {
            let title = &self.title;
            let duration = &self.duration;
            match self.artists.as_ref() {
                Some(artists) => format!("{title} — {artists}, {duration}").into(),
                None => format!("{title} — {duration}").into(),
            }
        };
        let mut lines = v_flex().flex_1().min_w_0();
        lines = lines.child(div().truncate().text_size(px(14.0)).child(text!(self.title)));
        if let Some(artists) = self.artists {
            lines = lines.child(
                div()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(artists)),
            );
        }
        let focus = self.focus;
        let click_focus = focus.clone();
        let check_focus = focus.clone();
        let play = self.play;
        let click_play = Rc::clone(&play);
        let key_play = play;
        let mut row = div()
            .id(self.id)
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(label)
            .track_focus(&focus)
            .tab_index(0)
            .flex()
            .items_center()
            .gap_3()
            .w_full()
            .h(px(44.0))
            .px(px(8.0))
            .rounded(px(6.0))
            .hover(|style| style.bg(tokens.surface))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .justify_end()
                    .w(px(28.0))
                    .text_size(px(12.0))
                    .text_color(tokens.ink_subtle)
                    .child(text!(self.number)),
            )
            .child(lines)
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .justify_end()
                    .w(px(48.0))
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(self.duration)),
            )
            .on_click(move |event, window, cx| {
                window.focus(&click_focus, cx);
                if event.click_count() == 2 {
                    click_play();
                }
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.is_held {
                    return;
                }
                let key = event.keystroke.key.as_str();
                let space = key == "space" || key == " " || event.keystroke.key_char.as_deref() == Some(" ");
                if key == "enter" || space {
                    key_play();
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        if check_focus.is_focused(window) && window.last_input_was_keyboard() {
            row = row.focus_ring_style(window, cx);
        }
        row
    }
}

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

/// A page header with quiet tools aligned to the right.
#[derive(IntoElement)]
pub(crate) struct PageHeaderWithTools {
    title: SharedString,
    subtitle: Option<SharedString>,
    tools: AnyElement,
}

pub(crate) fn page_header_with_tools(
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    tools: impl IntoElement,
) -> PageHeaderWithTools {
    PageHeaderWithTools {
        title: title.into(),
        subtitle,
        tools: tools.into_any_element(),
    }
}

impl RenderOnce for PageHeaderWithTools {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        h_flex()
            .flex_shrink_0()
            .w_full()
            .items_end()
            .justify_between()
            .gap_4()
            .flex_wrap()
            .child(
                v_flex()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(28.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text!(self.title)),
                    )
                    .when_some(self.subtitle, |this, subtitle| {
                        this.child(
                            div()
                                .text_size(px(14.0))
                                .text_color(tokens.ink_muted)
                                .child(text!(subtitle)),
                        )
                    }),
            )
            .child(h_flex().flex_shrink_0().items_center().gap_2().child(self.tools))
    }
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
        .px(px(10.0))
        .rounded(px(8.0))
        .text_size(px(13.0))
        .dropdown_caret(true)
        .accessibility_label(spoken_label)
}
