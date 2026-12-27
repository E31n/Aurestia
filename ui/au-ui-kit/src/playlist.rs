//! Playlist artwork and actions shared by the library and the navigation rail.

use std::collections::BTreeMap;

use au_contracts::engine::{
    EngineApi, Intent, PlayTarget, PlaylistArtwork, PlaylistCover, PlaylistIntent, Query, QueryResult, QueueIntent,
    Start,
};
use au_contracts::ids::PlaylistId;
use au_contracts::model::Playlist;
use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::Capabilities;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Styled, Window, div, px,
};

use crate::controls::{
    ButtonVariants as _, IconName, PopupMenu, button, field, field_state, menu_item, menu_submenu, popup_menu,
};
use crate::cover::cover;
use crate::{UiCx, t};

#[derive(Default)]
pub struct Artwork(BTreeMap<PlaylistId, PlaylistArtwork>);

impl Artwork {
    pub async fn load(engine: &dyn EngineApi, ids: impl Iterator<Item = PlaylistId>) -> Self {
        let ids: Vec<_> = ids.collect();
        if !ids.is_empty()
            && let Ok(QueryResult::PlaylistArtwork(rows)) = engine.query(Query::PlaylistArtwork { ids }).await
        {
            return Self(rows.into_iter().map(|row| (row.id, row)).collect());
        }
        Self::default()
    }

    pub fn picture(&self, list: &Playlist, size: Pixels) -> AnyElement {
        let Some(art) = self.0.get(&list.id) else {
            return cover(list.cover, size).into_any_element();
        };
        if let Some(id) = art.custom {
            return cover(Some(id), size).into_any_element();
        }
        if !art.first_only
            && let [a, b, c, d] = art.tracks.as_slice()
        {
            let gap = px(if size < px(64.) { 1. } else { 2. });
            let half = ((size - gap) * 0.5).max(px(1.));
            // Repeated songs may share a cover id. Give each tile its own image and fade state.
            let tile = |index: usize, id| {
                div()
                    .id(("playlist-cover-tile", index))
                    .size(half)
                    .child(cover(id, half).round(px(0.)))
            };
            return v_flex()
                .size(size)
                .overflow_hidden()
                .rounded(px(if size < px(64.) { 6. } else { 10. }))
                .gap(gap)
                .child(h_flex().gap(gap).child(tile(0, *a)).child(tile(1, *b)))
                .child(h_flex().gap(gap).child(tile(2, *c)).child(tile(3, *d)))
                .into_any_element();
        }
        cover(art.tracks.first().copied().flatten(), size).into_any_element()
    }

    fn editable(&self, ui: &UiCx, list: &Playlist) -> bool {
        list.source.is_none_or(|id| {
            self.0.get(&list.id).is_some_and(|art| !art.read_only)
                && ui.engine.slices().sources.borrow().sources.iter().any(|source| {
                    source.config.id == id
                        && source.config.enabled
                        && source.capabilities.contains(Capabilities::PLAYLISTS_WRITE)
                })
        })
    }

    pub fn menu(&self, ui: &UiCx, list: &Playlist) -> PlaylistMenu {
        let art = self.0.get(&list.id);
        PlaylistMenu {
            ui: ui.clone(),
            id: list.id,
            name: list.name.clone(),
            editable: self.editable(ui, list),
            custom: art.is_some_and(|art| art.custom.is_some()),
            first: art.is_some_and(|art| art.first_only),
        }
    }
}

#[derive(Clone)]
pub struct PlaylistMenu {
    ui: UiCx,
    id: PlaylistId,
    name: String,
    editable: bool,
    custom: bool,
    first: bool,
}

impl PlaylistMenu {
    pub fn apply(
        &self,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
        extra: impl FnOnce(PopupMenu) -> PopupMenu,
    ) -> PopupMenu {
        let id = self.id;
        let engine = self.ui.engine.clone();
        let menu = menu.item(menu_item(t!("kit.menu.play"), IconName::Play, move |_, _| {
            engine.dispatch(Intent::Queue(QueueIntent::Play {
                what: PlayTarget::Playlist(id),
                start: Start::First,
                shuffle: None,
            }));
        }));
        let actions = crate::track_list::Menu::collection(&self.ui, PlayTarget::Playlist(id));
        let menu = extra(actions.apply(menu, window, cx));
        if !self.editable {
            return menu;
        }

        let choices = self.clone();
        let covers = PopupMenu::build(window, cx, move |menu, window, _| {
            choices.cover_choices(popup_menu(menu, window))
        });
        let rename = self.clone();
        let delete = self.clone();
        menu.separator()
            .item(menu_item(t!("playlists.rename"), IconName::Pen, move |window, cx| {
                rename.rename(window, cx);
            }))
            .item(menu_submenu(t!("playlists.cover"), IconName::Gallery, covers))
            .item(menu_item(
                t!("playlists.delete"),
                IconName::TrashBinTrash,
                move |window, cx| delete.ask_delete(window, cx),
            ))
    }

    fn cover_choices(&self, menu: PopupMenu) -> PopupMenu {
        let id = self.id;
        let automatic = self.ui.engine.clone();
        let first = self.ui.engine.clone();
        let menu = menu
            .item(
                menu_item(t!("playlists.cover-auto"), IconName::MagicWand2, move |_, _| {
                    automatic.dispatch(Intent::Playlist(PlaylistIntent::SetCover {
                        id,
                        choice: PlaylistCover::Automatic,
                    }));
                })
                .checked(!self.first && !self.custom),
            )
            .item(
                menu_item(t!("playlists.cover-first"), IconName::MusicNote, move |_, _| {
                    first.dispatch(Intent::Playlist(PlaylistIntent::SetCover {
                        id,
                        choice: PlaylistCover::First,
                    }));
                })
                .checked(self.first),
            );
        #[cfg(not(target_family = "wasm"))]
        let menu = {
            let ui = self.ui.clone();
            menu.item(
                menu_item(t!("playlists.cover-file"), IconName::Folder, move |window, cx| {
                    pick_image(&ui, id, window, cx);
                })
                .checked(self.custom),
            )
        };
        menu
    }

    fn rename(&self, window: &mut Window, cx: &mut App) {
        let input = field_state(t!("playlists.name-placeholder"), window, cx);
        input.update(cx, |state, cx| state.set_value(self.name.clone(), window, cx));
        let field_input = input.clone();
        let id = self.id;
        let engine = self.ui.engine.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let entry = field_input.clone();
            let engine = engine.clone();
            let save = move |cx: &mut App| {
                let name = entry.read(cx).value().trim().to_owned();
                if name.is_empty() {
                    return false;
                }
                engine.dispatch(Intent::Playlist(PlaylistIntent::Rename { id, name }));
                true
            };
            let submit = save.clone();
            dialog
                .title(t!("playlists.rename"))
                .centered()
                .w(px(380.))
                .child(field(&field_input, t!("playlists.name-label")).id("playlist-rename-input"))
                .on_ok(move |_, _, cx| submit(cx))
                .footer(
                    DialogFooter::new()
                        .child(
                            button("playlist-rename-cancel", t!("playlists.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(button("playlist-rename-save", t!("playlists.save")).primary().on_click(
                            move |_, window, cx| {
                                if save(cx) {
                                    window.close_dialog(cx);
                                }
                            },
                        )),
                )
        });
        input.update(cx, |state, cx| state.focus(window, cx));
    }

    fn ask_delete(&self, window: &mut Window, cx: &mut App) {
        let ui = self.ui.clone();
        let name = self.name.clone();
        let id = self.id;
        window.open_alert_dialog(cx, move |alert, _, _| {
            let ui = ui.clone();
            alert
                .title(t!("playlists.delete-title", name = name.clone()))
                .description(t!("playlists.delete-help"))
                .confirm()
                .ok_text(t!("playlists.delete"))
                .cancel_text(t!("playlists.cancel"))
                .on_ok(move |_, _, cx| {
                    ui.engine.dispatch(Intent::Playlist(PlaylistIntent::Delete { id }));
                    let current = ui.nav.current(cx);
                    if current.kind == RouteKind::Playlist && current.id == Some(id.0) {
                        ui.nav.go(
                            Route {
                                kind: RouteKind::Playlists,
                                id: None,
                                text: None,
                            },
                            cx,
                        );
                    }
                    true
                })
        });
    }
}

#[cfg(not(target_family = "wasm"))]
fn pick_image(ui: &UiCx, id: PlaylistId, window: &mut Window, cx: &mut App) {
    let picker = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(t!("playlists.cover-file")),
    });
    let engine = ui.engine.clone();
    window
        .spawn(cx, async move |_| {
            let Ok(Ok(Some(paths))) = picker.await else { return };
            let Some(path) = paths.first() else { return };
            engine.dispatch(Intent::Playlist(PlaylistIntent::SetCover {
                id,
                choice: PlaylistCover::File {
                    path: path.to_string_lossy().into_owned(),
                },
            }));
        })
        .detach();
}
