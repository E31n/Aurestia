//! Dialogs for searching lyrics and pasting custom text.

use au_contracts::engine::LyricsIntent;
use au_contracts::ids::TrackId;
use au_contracts::lyrics::LyricsOrigin;
use au_ui_kit::Tokens;
use au_ui_kit::controls::{ButtonVariants as _, button, field, field_state};
use au_ui_kit::t;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::{App, AppContext as _, FontWeight, ParentElement as _, Styled as _, WeakEntity, Window, div, px, text};

use super::LyricsView;

/// A dialog can outlive the song that opened it. Do not send its edits to the next song.
fn submit(weak: &WeakEntity<LyricsView>, track: TrackId, intent: LyricsIntent, window: &mut Window, cx: &mut App) {
    let applied = weak.update(cx, |view, cx| {
        let playing = view
            .ui
            .engine
            .slices()
            .playback
            .borrow()
            .track
            .as_ref()
            .map(|song| song.id);
        if playing != Some(track) {
            return false;
        }
        view.dispatch_lyrics(intent, cx);
        true
    });
    if matches!(applied, Ok(true)) {
        window.close_dialog(cx);
    } else {
        window.open_alert_dialog(cx, |alert, _, _| {
            alert
                .title(t!("lyrics.changed-song"))
                .description(t!("lyrics.changed-song-help"))
        });
    }
}

/// Opens a centered dialog to search lyrics by artist and song title.
pub(super) fn open_search(weak: WeakEntity<LyricsView>, window: &mut Window, cx: &mut App) {
    let Some(view) = weak.upgrade() else { return };
    let playback = view.read(cx).ui.engine.slices().playback.borrow().clone();
    let Some(song) = playback.track.as_ref() else { return };
    let track = song.id;
    let default_artist = song
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let default_title = song.title.clone();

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
                content
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(artist_group)
                    .child(title_group)
            })
            .footer(
                DialogFooter::new()
                    .child(
                        button("lyrics-search-cancel", t!("lyrics.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        button("lyrics-search-submit", t!("lyrics.search-action"))
                            .primary()
                            .on_click(move |_, window, cx| {
                                let artist = artist_ok.read(cx).value().trim().to_owned();
                                let title = title_ok.read(cx).value().trim().to_owned();
                                if title.is_empty() {
                                    title_ok.update(cx, |field, cx| field.focus(window, cx));
                                    return;
                                }
                                submit(&weak_ok, track, LyricsIntent::Search { artist, title }, window, cx);
                            }),
                    ),
            )
    });
}

/// Removing custom lyrics requires the separate, confirmed action.
pub(super) fn open_paste(weak: WeakEntity<LyricsView>, window: &mut Window, cx: &mut App) {
    let Some(view) = weak.upgrade() else { return };
    let slices = view.read(cx).ui.engine.slices();
    let Some(track) = slices.playback.borrow().track.as_ref().map(|song| song.id) else {
        return;
    };
    let lyrics = slices.lyrics.borrow().clone();
    let custom = lyrics.track == Some(track)
        && (lyrics.doc.as_ref().is_some_and(|doc| doc.origin == LyricsOrigin::User)
            || lyrics.choices.iter().any(|choice| choice.origin == LyricsOrigin::User));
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
                    .children(custom.then(|| {
                        button("lyrics-paste-clear", t!("lyrics.paste-clear"))
                            .ghost()
                            .on_click(move |_, window, cx| {
                                let weak = weak_rm.clone();
                                window.open_alert_dialog(cx, move |alert, _, _| {
                                    let weak = weak.clone();
                                    alert
                                        .title(t!("lyrics.paste-clear"))
                                        .description(t!("lyrics.paste-confirm"))
                                        .confirm()
                                        .ok_text(t!("lyrics.paste-clear"))
                                        .cancel_text(t!("lyrics.cancel"))
                                        .on_ok(move |_, window, cx| {
                                            // The confirmation closes first. Keep the editor open on cancel.
                                            let weak = weak.clone();
                                            window.defer(cx, move |window, cx| {
                                                submit(
                                                    &weak,
                                                    track,
                                                    LyricsIntent::SetTrackText {
                                                        track,
                                                        body: String::new(),
                                                    },
                                                    window,
                                                    cx,
                                                );
                                            });
                                            true
                                        })
                                });
                            })
                    }))
                    .child(
                        button("lyrics-paste-cancel", t!("lyrics.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(button("lyrics-paste-save", t!("lyrics.paste-save")).primary().on_click(
                        move |_, window, cx| {
                            let body = body_ok.read(cx).value().to_string();
                            if body.trim().is_empty() {
                                body_ok.update(cx, |state, cx| state.focus(window, cx));
                                return;
                            }
                            submit(&weak_ok, track, LyricsIntent::SetTrackText { track, body }, window, cx);
                        },
                    )),
            )
    });
}
