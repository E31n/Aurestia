//! The compact Lyrics options menu: layers, source choices, timing offset, search, paste and refetch.

use au_contracts::engine::LyricsIntent;
use au_contracts::lyrics::{LyricLayers, LyricsChoice, LyricsDoc, SyncLevel};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{
    DropdownMenu as _, IconSized as _, PopupMenu, icon_button, menu_choice, menu_item, popup_menu,
};
use au_ui_kit::sung_line::JapaneseDictionaryPrompt;
use au_ui_kit::{IconName, Tokens, strings, t};

use gpui_kit::{AnyElement, IntoElement, Styled as _, WeakEntity, px};

use super::LyricsView;
use super::dialogs;
use super::metrics::{AvailableLayers, active_choice_key, origin_label_key, sync_label_key};

/// Small quiet menu button that opens the lyrics options dropdown.
pub(super) fn menu_button(weak: WeakEntity<LyricsView>, tokens: &Tokens) -> AnyElement {
    icon_button("lyrics-menu", IconName::MenuDots, t!("lyrics.menu"))
        .sized(px(32.0), px(18.0))
        .rounded(px(999.0))
        .text_color(tokens.ink_muted)
        .dropdown_menu(move |menu, window, cx| {
            let mut menu = popup_menu(menu, window);
            // Settings and dictionary changes may have arrived since the header was drawn.
            let Some(view) = weak.upgrade() else { return menu };
            let engine = view.read(cx).ui.engine.clone();
            let slice = engine.slices().lyrics.borrow().clone();
            let settings = engine.slices().settings.borrow().clone();
            if slice
                .doc
                .as_deref()
                .is_some_and(|doc| !AvailableLayers::of(doc).translation)
            {
                let track = slice.track;
                let translating = slice.translating;
                let target = settings.lyrics_translate_to();
                let label = if translating {
                    t!("lyrics.translating")
                } else {
                    t!("lyrics.translate", language = strings::language(&target).as_ref())
                };
                let request = weak.clone();
                menu = menu.item(menu_choice(label).disabled(translating).on_click(move |_, _, cx| {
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
                }));
            }
            let missing = view.read(cx).missing_japanese;
            let dictionary = cx.try_global::<JapaneseDictionaryPrompt>();
            let needs_dictionary = missing && dictionary.is_some_and(|prompt| (prompt.0)(cx).is_some());
            if needs_dictionary {
                let nav = view.read(cx).ui.nav.clone();
                menu = menu.item(
                    menu_choice(t!("lyrics.romanization-dictionary")).on_click(move |_, _, cx| {
                        nav.go(
                            Route {
                                kind: RouteKind::Settings,
                                id: None,
                                text: Some("settings.dictionary-label".to_owned()),
                            },
                            cx,
                        );
                    }),
                );
            } else if missing
                && dictionary.is_none()
                && !slice
                    .doc
                    .as_deref()
                    .is_some_and(|doc| AvailableLayers::of(doc).romanized)
            {
                menu = menu.item(menu_choice(t!("lyrics.romanization-unavailable")).disabled(true));
            }
            build_menu(
                menu,
                weak.clone(),
                slice.doc.as_deref(),
                &slice.choices,
                slice.layers,
                missing,
            )
        })
        .into_any_element()
}

fn build_menu(
    mut menu: PopupMenu,
    weak: WeakEntity<LyricsView>,
    doc: Option<&LyricsDoc>,
    choices: &[LyricsChoice],
    layers: LyricLayers,
    missing_japanese: bool,
) -> PopupMenu {
    // Keep checkmarks in the leading gutter, away from the scroll thumb.

    let available = doc.map(AvailableLayers::of).unwrap_or_default();
    // The preference can be on even if this song has no usable reading.
    #[derive(Clone, Copy)]
    enum Layer {
        Reading,
        Romanization,
        Translation,
    }
    for (label, visible, checked, field) in [
        (
            t!("lyrics.layer-reading"),
            available.reading,
            layers.reading,
            Layer::Reading,
        ),
        (
            t!("lyrics.layer-romanized"),
            !missing_japanese || available.romanized,
            layers.romanized && available.romanized,
            Layer::Romanization,
        ),
        (
            t!("lyrics.layer-translation"),
            available.translation,
            layers.translation,
            Layer::Translation,
        ),
    ] {
        if !visible {
            continue;
        }
        if matches!(field, Layer::Romanization) && !available.romanized {
            menu = menu.item(menu_choice(label).disabled(true));
            continue;
        }
        let weak_toggle = weak.clone();
        menu = menu.item(menu_choice(label).checked(checked).on_click(move |_, _, cx| {
            let _ = weak_toggle.update(cx, |view, cx| {
                let mut next = view.ui.engine.slices().lyrics.borrow().layers;
                match field {
                    Layer::Reading => next.reading = !next.reading,
                    Layer::Romanization => next.romanized = !next.romanized,
                    Layer::Translation => next.translation = !next.translation,
                }
                view.dispatch_lyrics(LyricsIntent::SetLayers { layers: next }, cx);
            });
        }));
    }
    menu = menu.separator();

    let style = weak.clone();
    menu = menu.item(menu_item(t!("lyrics.style"), IconName::Text, move |window, cx| {
        if let Some(view) = style.upgrade() {
            let view = view.read(cx);
            super::style::open(view.ui.clone(), view.scroll.clone(), view.is_standalone(cx), window, cx);
        }
    }));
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
                menu_choice(choice_label(choice))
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
        let toggle = weak.clone();
        menu = menu.item(menu_item(
            t!("lyrics.offset-adjust"),
            IconName::ClockCircle,
            move |_, cx| {
                let _ = toggle.update(cx, |view, cx| {
                    view.tuning = true;
                    cx.notify();
                });
            },
        ));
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
