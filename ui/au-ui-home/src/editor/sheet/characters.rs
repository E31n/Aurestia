//! The sheet owns requests, never decoded images. A saved lobby is read only
//! when its card becomes visible, since Query::Lobby also resolves its art.
use au_contracts::engine::{HomeSlice, Query, QueryResult};
use au_contracts::home::{ArtRef, ArtState};
use au_contracts::ids::PresetId;
use au_ui_kit::{IconName, Tokens, UiCx, small_picture, t};
use gpui_kit::component::Icon;
use gpui_kit::{
    AccessibleAction, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Task, Window, div, px, text,
};

use super::{At, BoxPx, Search, Stage};
use crate::editor::art::Picture;
#[cfg(not(target_family = "wasm"))]
use crate::editor::art::motion::Import;

// Base filenames from the Git tree at this exact revision. Only names ship with the app.
const ROOT: &str = "https://cdn.jsdelivr.net/gh/arkpedia/arkpedia-skin-assets@2de60c2701a4f3b6a32850028e6f91222add5505/six-star-skins/";
const NAMES: &str = include_str!("../../../../../assets/operators.txt");

#[derive(Clone)]
enum Source {
    #[cfg(not(target_family = "wasm"))]
    File,
    #[cfg(not(target_family = "wasm"))]
    Animations(Import),
    RemoveAnimations,
    Paste,
    Art(ArtRef),
    Lobby(PresetId),
    Empty,
}

struct Card {
    source: Source,
    label: String,
    search: String,
    path: Option<String>,
    request: Option<Task<()>>,
    bounds: Option<BoxPx>,
}

#[derive(Default)]
pub(super) struct Gallery {
    cards: Vec<Card>,
}

fn operator(name: &str) -> ArtRef {
    let mut url = ROOT.to_owned();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' {
            url.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url.push_str("%20-%20Base.webp");
    ArtRef::Link {
        url,
        fallback: "muse-01".into(),
    }
}

fn name_for(art: &ArtRef, lobby: &str) -> String {
    match art {
        ArtRef::Link { url, .. } if url.contains("/arkpedia-skin-assets") => url
            .rsplit('/')
            .next()
            .unwrap_or(lobby)
            .trim_end_matches(".webp")
            .trim_end_matches("%20-%20Base")
            .replace("%20", " ")
            .replace("%27", "'"),
        ArtRef::File { path } => std::path::Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(lobby)
            .to_owned(),
        _ => lobby.to_owned(),
    }
}

impl Gallery {
    pub(super) fn new(home: &HomeSlice) -> Self {
        let mut gallery = Self::default();
        #[cfg(not(target_family = "wasm"))]
        gallery.add(Source::File, t!("editor.from-file").to_string());
        gallery.add(Source::Paste, t!("editor.paste-link").to_string());
        if let Some(hero) = &home.doc.hero {
            #[cfg(not(target_family = "wasm"))]
            {
                gallery.add(Source::Animations(Import::Clips), t!("editor.animations").to_string());
                gallery.add(
                    Source::Animations(Import::Skeleton),
                    t!("editor.spine-file").to_string(),
                );
                gallery.add(
                    Source::Animations(Import::Folder),
                    t!("editor.spine-folder").to_string(),
                );
            }
            if crate::editor::art::motion::attached(hero) {
                gallery.add(Source::RemoveAnimations, t!("editor.remove-animations").to_string());
            }
        }
        for doc in au_home::presets::builtin_presets().unwrap_or_default() {
            if let Some(hero) = doc.hero {
                let label = name_for(&hero.art, &doc.name);
                gallery.add(Source::Art(hero.art), label);
            }
        }
        if let Some(hero) = &home.doc.hero {
            gallery.add(Source::Art(hero.art.clone()), name_for(&hero.art, &home.doc.name));
        }
        for preset in home.presets.iter().filter(|p| !p.builtin && !p.active) {
            gallery.add(Source::Lobby(preset.id), preset.name.clone());
        }
        for name in NAMES.lines() {
            gallery.add(Source::Art(operator(name)), name.to_owned());
        }
        gallery
    }

    fn add(&mut self, source: Source, label: String) {
        if let Source::Art(art) = &source
            && self
                .cards
                .iter()
                .any(|c| matches!(&c.source, Source::Art(other) if other == art))
        {
            return;
        }
        self.cards.push(Card {
            source,
            search: label.to_lowercase(),
            label,
            path: None,
            request: None,
            bounds: None,
        });
    }

    pub(super) fn matches<'a>(&'a self, query: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.cards
            .iter()
            .enumerate()
            .filter_map(move |(i, c)| (!matches!(c.source, Source::Empty) && c.search.contains(query)).then_some(i))
    }

    pub(super) fn begin(&mut self) {
        for card in &mut self.cards {
            card.bounds = None;
        }
    }

    pub(super) fn trim(&mut self) {
        for card in &mut self.cards {
            if card.bounds.is_none() {
                card.request = None;
            }
        }
    }

    pub(super) fn card(
        &mut self,
        id: usize,
        b: BoxPx,
        active: bool,
        search: Option<&Search>,
        ui: &UiCx,
        cx: &mut Context<Stage>,
    ) -> impl IntoElement + use<> {
        let item = &mut self.cards[id];
        item.bounds = Some(b);
        if item.request.is_none() && item.path.is_none() {
            item.load(id, ui, cx);
        }
        let t = *Tokens::get(cx);
        let page = cx.weak_entity();
        let mut preview = div()
            .absolute()
            .inset(px(8.))
            .bottom(px(30.))
            .flex()
            .items_center()
            .justify_center();
        if let Some(path) = &item.path {
            preview = preview.child(small_picture(path.clone()).size_full().object_fit(ObjectFit::Contain));
        } else {
            let icon = match item.source {
                #[cfg(not(target_family = "wasm"))]
                Source::File => IconName::Folder,
                #[cfg(not(target_family = "wasm"))]
                Source::Animations(Import::Folder) => IconName::Folder,
                #[cfg(not(target_family = "wasm"))]
                Source::Animations(_) => IconName::Play,
                Source::RemoveAnimations => IconName::Pause,
                Source::Paste => IconName::ClipboardPaste,
                _ => IconName::Gallery,
            };
            preview = preview.text_color(t.ink_muted).child(Icon::new(icon).size(px(26.)));
            #[cfg(not(target_family = "wasm"))]
            if let Source::Animations(import) = item.source {
                let hint = match import {
                    Import::Clips => t!("editor.animation-roles"),
                    Import::Skeleton => t!("editor.spine-files"),
                    Import::Folder => t!("editor.spine-pages"),
                };
                preview = preview.flex_col().gap_1().child(text!(hint));
            }
        }
        let mut card = div()
            .id(("character", id))
            .relative()
            .size_full()
            .role(Role::Button)
            .aria_label(item.label.clone())
            .aria_selected(active)
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                let _ = page.update(cx, |stage, cx| stage.choose_character(id, window, cx));
            })
            .cursor_pointer()
            .rounded(px(12.))
            .overflow_hidden()
            .bg(t.surface_raised)
            .hover(move |style| style.bg(t.pressable(0.12)))
            .text_color(t.ink)
            .text_size(px(13.))
            .child(preview)
            .child(
                div()
                    .absolute()
                    .bottom(px(8.))
                    .left(px(10.))
                    .right(px(10.))
                    .text_center()
                    .truncate()
                    .child(text!(item.label.clone())),
            );
        if active && let Some(search) = search {
            card = card.track_focus(&search.grid).border_2().border_color(t.focus);
        }
        card
    }
}

impl Card {
    fn load(&mut self, id: usize, ui: &UiCx, cx: &mut Context<Stage>) {
        let query = match &self.source {
            Source::Art(ArtRef::Link { url, .. }) => Query::ArtPreview { link: url.clone() },
            Source::Art(ArtRef::File { path }) => {
                self.path = Some(path.clone());
                return;
            }
            Source::Lobby(preset) => Query::Lobby { preset: *preset },
            _ => return,
        };
        let answer = ui.engine.query(query);
        self.request = Some(cx.spawn(async move |stage, cx| {
            let result = answer.await;
            let _ = stage.update(cx, |stage, cx| {
                let Some(gallery) = &mut stage.editor.sheet.gallery else {
                    return;
                };
                let Some(card) = gallery.cards.get_mut(id) else { return };
                match result {
                    Ok(QueryResult::ArtPreview(Ok(found))) => card.path = Some(found.path),
                    Ok(QueryResult::Lobby(saved)) => {
                        if let Some(hero) = saved.doc.hero {
                            let label = name_for(&hero.art, &card.label);
                            card.search.push_str(&format!(" {}", label.to_lowercase()));
                            card.label = label;
                            card.source = Source::Art(hero.art);
                            if let ArtState::Ready { path, .. } = saved.hero {
                                card.path = Some(path);
                            }
                        } else {
                            card.source = Source::Empty;
                        }
                    }
                    _ => return,
                }
                cx.notify();
            });
        }));
    }
}

impl Stage {
    pub(in crate::editor) fn press_character_card(
        &mut self,
        pos: At,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(gallery) = &self.editor.sheet.gallery else {
            return false;
        };
        if let Some(id) = gallery
            .cards
            .iter()
            .position(|c| c.bounds.is_some_and(|b| b.contains(&pos)))
        {
            self.choose_character(id, window, cx);
        }
        true
    }

    pub(super) fn choose_character(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.editor.sheet.gallery.as_ref().and_then(|g| g.cards.get(id)) else {
            return;
        };
        let source = card.source.clone();
        if matches!(source, Source::Lobby(_) | Source::Empty) {
            return;
        }
        self.close_sheet(window, cx);
        match source {
            #[cfg(not(target_family = "wasm"))]
            Source::File => self.choose_character_file(cx),
            #[cfg(not(target_family = "wasm"))]
            Source::Animations(import) => self.choose_animations(import, cx),
            Source::RemoveAnimations => self.remove_animations(cx),
            Source::Paste => self.paste_character_link(cx),
            Source::Art(art) => self.place(Picture::Saved(art), true, false, cx),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operators_share_the_pinned_paths_and_escape_names() {
        let gallery = Gallery::new(&HomeSlice::default());
        assert_eq!(gallery.matches("the reignfrost").count(), 1);
        assert_eq!(gallery.matches("amiya").count(), 1);
        assert!(matches!(operator("Młynar"), ArtRef::Link {url, ..} if url.ends_with("/M%C5%82ynar%20-%20Base.webp")));
        assert!(matches!(operator("Ch'en"), ArtRef::Link {url, ..} if url.ends_with("/Ch%27en%20-%20Base.webp")));
    }
}
