//! The compact Lyrics options menu: layers, source choices, timing offset, search, paste and refetch.

use au_contracts::engine::{Intent, LyricsIntent, LyricsSlice, SettingKey, SettingsIntent};
use au_contracts::lyrics::{LyricLayers, LyricsChoice, LyricsDoc, SyncLevel};
use au_ui_kit::controls::{DropdownMenu as _, IconSized as _, PopupMenu, PopupMenuItem, icon_button, menu_item};
use au_ui_kit::{IconName, Tokens, strings, t};
use gpui_kit::component::Side;
use gpui_kit::{AnyElement, IntoElement, Styled as _, WeakEntity, px};

use super::LyricsView;
use super::dialogs;
use super::metrics::{
    AvailableLayers, SIZE_PERCENT, active_choice_key, format_offset_s, origin_label_key, size_percent, sync_label_key,
};

const OFFSET_STEP_MS: i32 = 100;

/// Small quiet menu button that opens the lyrics options dropdown.
pub(super) fn menu_button(weak: WeakEntity<LyricsView>, slice: &LyricsSlice, tokens: &Tokens) -> AnyElement {
    let doc = slice.doc.clone();
    let choices = slice.choices.clone();
    let layers = slice.layers;
    let offset_ms = slice.offset_ms;
    let translating = slice.translating;
    let track = slice.track;
    icon_button("lyrics-menu", IconName::MenuDots, t!("lyrics.menu"))
        .sized(px(32.0), px(18.0))
        .rounded(px(999.0))
        .text_color(tokens.ink_muted)
        .dropdown_menu(move |mut menu, _window, cx| {
            if doc.as_deref().is_some_and(|doc| !AvailableLayers::of(doc).translation)
                && let Some(view) = weak.upgrade()
            {
                let target = view.read(cx).ui.engine.slices().settings.borrow().lyrics_translate_to();
                let label = if translating {
                    t!("lyrics.translating")
                } else {
                    t!("lyrics.translate", language = strings::language(&target).as_ref())
                };
                let request = weak.clone();
                menu = menu.item(
                    PopupMenuItem::new(label)
                        .disabled(translating)
                        .on_click(move |_, _, cx| {
                            let _ = request.update(cx, |view, cx| {
                                // The menu might still be open after the player moved to another song.
                                if view
                                    .ui
                                    .engine
                                    .slices()
                                    .playback
                                    .borrow()
                                    .track
                                    .as_ref()
                                    .map(|song| song.id)
                                    == track
                                {
                                    view.dispatch_lyrics(LyricsIntent::Translate, cx);
                                }
                            });
                        }),
                );
            }
            let size = weak
                .upgrade()
                .map(|view| size_percent(&view.read(cx).ui.engine.slices().settings.borrow()))
                .unwrap_or(100);
            build_menu(menu, weak.clone(), doc.as_deref(), &choices, layers, offset_ms, size)
        })
        .into_any_element()
}

fn build_menu(
    mut menu: PopupMenu,
    weak: WeakEntity<LyricsView>,
    doc: Option<&LyricsDoc>,
    choices: &[LyricsChoice],
    layers: LyricLayers,
    offset_ms: i32,
    size: u8,
) -> PopupMenu {
    menu = menu.check_side(Side::Right);

    if let Some(doc) = doc {
        let available = AvailableLayers::of(doc);
        if available.any() {
            if available.reading {
                let weak_toggle = weak.clone();
                let mut next = layers;
                next.reading = !next.reading;
                menu = menu.item(
                    PopupMenuItem::new(t!("lyrics.layer-reading"))
                        .checked(layers.reading)
                        .on_click(move |_, _, cx| {
                            let _ = weak_toggle.update(cx, |view, cx| {
                                view.dispatch_lyrics(LyricsIntent::SetLayers { layers: next }, cx);
                            });
                        }),
                );
            }
            if available.romanized {
                let weak_toggle = weak.clone();
                let mut next = layers;
                next.romanized = !next.romanized;
                menu = menu.item(
                    PopupMenuItem::new(t!("lyrics.layer-romanized"))
                        .checked(layers.romanized)
                        .on_click(move |_, _, cx| {
                            let _ = weak_toggle.update(cx, |view, cx| {
                                view.dispatch_lyrics(LyricsIntent::SetLayers { layers: next }, cx);
                            });
                        }),
                );
            }
            if available.translation {
                let weak_toggle = weak.clone();
                let mut next = layers;
                next.translation = !next.translation;
                menu = menu.item(
                    PopupMenuItem::new(t!("lyrics.layer-translation"))
                        .checked(layers.translation)
                        .on_click(move |_, _, cx| {
                            let _ = weak_toggle.update(cx, |view, cx| {
                                view.dispatch_lyrics(LyricsIntent::SetLayers { layers: next }, cx);
                            });
                        }),
                );
            }
            menu = menu.separator();
        }
    }

    menu = menu.label(t!("lyrics.size"));
    let labels = [
        t!("lyrics.size-smaller"),
        t!("lyrics.size-normal"),
        t!("lyrics.size-larger"),
        t!("lyrics.size-very-large"),
    ];
    for (percent, label) in SIZE_PERCENT.into_iter().zip(labels) {
        let select = weak.clone();
        menu = menu.item(
            PopupMenuItem::new(label)
                .checked(size == percent)
                .on_click(move |_, _, cx| {
                    let _ = select.update(cx, |view, cx| {
                        let mut settings = view.ui.engine.slices().settings.clone();
                        let previous = size_percent(&settings.borrow_and_update());
                        if previous == percent {
                            return;
                        }
                        view.ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
                            key: SettingKey::Ui("lyrics-size".into()),
                            value: percent.into(),
                        }));
                        // A paused view has no playback ticks to redraw it after the engine replies.
                        cx.spawn(async move |this, cx| {
                            while settings.changed().await.is_ok() {
                                if size_percent(&settings.borrow_and_update()) != previous {
                                    let _ = this.update(cx, |_, cx| cx.notify());
                                    break;
                                }
                            }
                        })
                        .detach();
                    });
                }),
        );
    }
    menu = menu.separator();

    if doc.is_some() || !choices.is_empty() {
        if let Some(doc) = doc {
            let origin = t!(origin_label_key(&doc.origin));
            menu = menu.label(t!("lyrics.source-from", source = &*origin));
        } else {
            menu = menu.label(t!("lyrics.source-section"));
        }
        let active_key = doc.and_then(|d| active_choice_key(d, choices));
        for choice in choices {
            let key = choice.key.clone();
            let weak_select = weak.clone();
            let selected = active_key == Some(choice.key.as_str());
            menu = menu.item(
                PopupMenuItem::new(choice_label(choice))
                    .checked(selected)
                    .on_click(move |_, _, cx| {
                        let _ = weak_select.update(cx, |view, cx| {
                            view.dispatch_lyrics(LyricsIntent::Select { key: key.clone() }, cx);
                        });
                    }),
            );
        }
        menu = menu.separator();
    }

    if doc.is_some_and(|d| d.sync != SyncLevel::None) {
        let formatted = format_offset_s(offset_ms);
        menu = menu.label(t!("lyrics.offset-current", value = formatted.as_str()));

        // Positive offset_ms shifts lyrics earlier in `au_lyrics::Timing`.
        let weak_earlier = weak.clone();
        let earlier = offset_ms.saturating_add(OFFSET_STEP_MS);
        menu = menu.item(menu_item(t!("lyrics.offset-earlier"), IconName::Minus, move |_, cx| {
            let _ = weak_earlier.update(cx, |view, cx| {
                view.dispatch_lyrics(LyricsIntent::SetOffset { ms: earlier }, cx);
            });
        }));

        let weak_later = weak.clone();
        let later = offset_ms.saturating_sub(OFFSET_STEP_MS);
        menu = menu.item(menu_item(t!("lyrics.offset-later"), IconName::Add, move |_, cx| {
            let _ = weak_later.update(cx, |view, cx| {
                view.dispatch_lyrics(LyricsIntent::SetOffset { ms: later }, cx);
            });
        }));

        if offset_ms != 0 {
            let weak_reset = weak.clone();
            menu = menu.item(menu_item(
                t!("lyrics.offset-reset"),
                IconName::UndoLeft,
                move |_, cx| {
                    let _ = weak_reset.update(cx, |view, cx| {
                        view.dispatch_lyrics(LyricsIntent::SetOffset { ms: 0 }, cx);
                    });
                },
            ));
        }
        menu = menu.separator();
    }

    let weak_search = weak.clone();
    menu = menu.item(menu_item(t!("lyrics.search"), IconName::Search, move |window, cx| {
        dialogs::open_search(weak_search.clone(), window, cx);
    }));

    let weak_paste = weak.clone();
    menu = menu.item(menu_item(t!("lyrics.paste"), IconName::Pen, move |window, cx| {
        dialogs::open_paste(weak_paste.clone(), window, cx);
    }));

    let weak_refetch = weak;
    menu.item(menu_item(t!("lyrics.refetch"), IconName::Refresh, move |_, cx| {
        let _ = weak_refetch.update(cx, |view, cx| {
            view.dispatch_lyrics(LyricsIntent::Refetch, cx);
        });
    }))
}

fn choice_label(choice: &LyricsChoice) -> String {
    let mut parts = vec![
        t!(origin_label_key(&choice.origin)).to_string(),
        t!(sync_label_key(choice.sync)).to_string(),
    ];
    if let Some(lang) = choice.lang.as_deref()
        && !lang.is_empty()
    {
        parts.push(lang.to_owned());
    }
    let mut label = parts.join(" · ");
    if let Some(found) = choice.found_as.as_deref()
        && !found.is_empty()
    {
        label.push_str(" — ");
        label.push_str(found);
    }
    label
}
