//! Dialogs for searching lyrics and pasting custom text.

use au_contracts::engine::LyricsIntent;
use au_ui_kit::Tokens;
use au_ui_kit::controls::{ButtonVariants as _, button, field, field_state};
use au_ui_kit::t;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::{App, AppContext as _, FontWeight, ParentElement as _, Styled as _, WeakEntity, Window, div, px, text};

use super::LyricsView;

/// Opens a centered dialog to search lyrics by artist and song title.
pub(super) fn open_search(weak: WeakEntity<LyricsView>, window: &mut Window, cx: &mut App) {
    let (default_artist, default_title) = weak
        .upgrade()
        .map(|entity| {
            let playback = entity.read(cx).ui.engine.slices().playback.borrow().clone();
            match playback.track.as_ref() {
                Some(track) => {
                    let artist = track
                        .artists
                        .iter()
                        .map(|artist| artist.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    (artist, track.title.clone())
                }
                None => (String::new(), String::new()),
            }
        })
        .unwrap_or_default();

    let artist_state = field_state(t!("lyrics.search-artist-placeholder"), window, cx);
    let title_state = field_state(t!("lyrics.search-song-placeholder"), window, cx);
    if !default_artist.is_empty() {
        artist_state.update(cx, |state, cx| state.set_value(default_artist, window, cx));
    }
    if !default_title.is_empty() {
        title_state.update(cx, |state, cx| state.set_value(default_title, window, cx));
    }

    let weak_submit = weak.clone();
    let artist_submit = artist_state.clone();
    let title_submit = title_state.clone();

    window.open_dialog(cx, move |dialog, _window, _cx| {
        let artist_view = artist_state.clone();
        let title_view = title_state.clone();
        let weak_ok = weak_submit.clone();
        let artist_ok = artist_submit.clone();
        let title_ok = title_submit.clone();
        dialog
            .title(t!("lyrics.search-title"))
            .centered()
            .w(px(400.0))
            .content(move |content, _window, cx| {
                let tokens = *Tokens::get(cx);
                let artist_group = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_muted)
                            .child(text!(id = "lyrics-search-artist-lbl", t!("lyrics.search-artist-label"))),
                    )
                    .child(field(&artist_view, t!("lyrics.search-artist-label")));
                let title_group = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_muted)
                            .child(text!(id = "lyrics-search-title-lbl", t!("lyrics.search-song-label"))),
                    )
                    .child(field(&title_view, t!("lyrics.search-song-label")));
                content.flex().flex_col().gap(px(12.0)).child(artist_group).child(title_group)
            })
            .footer(
                DialogFooter::new()
                    .child(
                        button("lyrics-search-cancel", t!("lyrics.cancel"))
                            .outline()
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        button("lyrics-search-submit", t!("lyrics.search-action"))
                            .primary()
                            .on_click(move |_, window, cx| {
                                let artist = artist_ok.read(cx).value().to_string();
                                let title = title_ok.read(cx).value().to_string();
                                let _ = weak_ok.update(cx, |view, cx| {
                                    view.dispatch_lyrics(LyricsIntent::Search { artist, title }, cx);
                                });
                                window.close_dialog(cx);
                            }),
                    ),
            )
    });
}

/// Opens a centered dialog to paste plain or timed lyrics, or clear custom text by submitting empty text.
pub(super) fn open_paste(weak: WeakEntity<LyricsView>, window: &mut Window, cx: &mut App) {
    let body_state = cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder(t!("lyrics.paste-placeholder"))
            .rows(10)
    });
    body_state.update(cx, |state, cx| state.focus(window, cx));

    let weak_submit = weak.clone();
    let body_submit = body_state.clone();
    let weak_clear = weak;

    window.open_dialog(cx, move |dialog, _window, _cx| {
        let body_view = body_state.clone();
        let weak_ok = weak_submit.clone();
        let body_ok = body_submit.clone();
        let weak_rm = weak_clear.clone();
        dialog
            .title(t!("lyrics.paste-title"))
            .centered()
            .w(px(480.0))
            .content(move |content, _window, _cx| {
                content.flex().flex_col().gap(px(10.0)).child(
                    Textarea::new(&body_view)
                        .h(px(220.0))
                        .aria_label(t!("lyrics.paste-title")),
                )
            })
            .footer(
                DialogFooter::new()
                    .child(
                        button("lyrics-paste-clear", t!("lyrics.paste-clear"))
                            .ghost()
                            .on_click(move |_, window, cx| {
                                let _ = weak_rm.update(cx, |view, cx| {
                                    view.dispatch_lyrics(LyricsIntent::SetText { body: String::new() }, cx);
                                });
                                window.close_dialog(cx);
                            }),
                    )
                    .child(
                        button("lyrics-paste-cancel", t!("lyrics.cancel"))
                            .outline()
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        button("lyrics-paste-save", t!("lyrics.paste-save"))
                            .primary()
                            .on_click(move |_, window, cx| {
                                let body = body_ok.read(cx).value().to_string();
                                let _ = weak_ok.update(cx, |view, cx| {
                                    view.dispatch_lyrics(LyricsIntent::SetText { body }, cx);
                                });
                                window.close_dialog(cx);
                            }),
                    ),
            )
    });
}
