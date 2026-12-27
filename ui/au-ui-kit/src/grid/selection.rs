//! Shared pointer and keyboard selection for album rows and cover grids.
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use super::GridSource;
use crate::track_list::{Menu, pages::PAGE_SIZE};
use crate::{Tokens, UiCx, t};
use au_contracts::engine::{
    Intent, PlayTarget, Query, QueryResult, QueueIntent, Start, TrackFilter, TrackSort, TrackSortKey,
};
use au_contracts::ids::{AlbumId, ArtistId};
use au_contracts::nav::{Route, RouteKind};
use gpui_kit::component::{
    Sizable, WindowExt,
    checkbox::Checkbox,
    notification::{Notification, NotificationType},
};
use gpui_kit::{App, Context, FocusHandle, KeyDownEvent, Modifiers, Styled, Window, px};

#[derive(Default)]
pub struct CoverSelection {
    cursor: Option<usize>,
    anchor: Option<usize>,
    ordered: Rc<Vec<usize>>,
    picked: HashSet<usize>,
}

impl CoverSelection {
    pub fn cursor(&self) -> Option<usize> {
        self.cursor
    }

    pub fn contains(&self, index: usize) -> bool {
        self.picked.contains(&index)
    }

    /// Animate only the surface behind visible cards. Artwork and hit targets stay fixed.
    pub fn highlight(&self, index: usize, window: &mut Window, cx: &mut App) -> f32 {
        let id = gpui_kit::ElementId::from(("cover-selection", index));
        let amount = crate::motion::Category::Selection.spring(
            (id, "highlight"),
            self.contains(index),
            crate::motion::Preset::Snappy,
            window,
            cx,
        );
        0.36 * amount.0.clamp(0., 1.)
    }

    pub fn indices(&self) -> &[usize] {
        &self.ordered
    }

    /// Place the check over the art only while selecting. Keep the center of small covers clickable.
    pub fn checkbox<V: 'static>(
        &self,
        (id, index): (&'static str, usize),
        name: &str,
        side: f32,
        focus: &FocusHandle,
        selection: fn(&mut V) -> &mut Self,
        cx: &Context<V>,
    ) -> Option<Checkbox> {
        if self.picked.is_empty() {
            return None;
        }
        let focus = focus.clone();
        let compact = side < 64.;
        let inset = px(if compact { 2. } else { 7. });
        let check = Checkbox::new((id, index))
            .absolute()
            .bottom(inset)
            .left(inset)
            .rounded(px(5.))
            .bg(Tokens::get(cx).surface)
            .p(px(1.))
            .tab_stop(false)
            .accessibility_label(t!("kit.select-cover", name = name.to_owned()))
            .checked(self.contains(index))
            .on_click(cx.listener(move |view, _, window, cx| {
                cx.stop_propagation();
                window.focus(&focus, cx);
                selection(view).click_check(index, window.modifiers(), cx);
                cx.notify();
            }));
        Some(if compact { check.small() } else { check })
    }

    /// A plain second click opens a single picked cover. Modified clicks or clicks while
    /// multiple covers are selected adjust the selection instead of opening.
    pub fn click_cover(&mut self, index: usize, mods: Modifiers, cx: &App) -> bool {
        if self.contains(index) && !self.multiple() && !mods.shift && !mods.secondary(cx) {
            return true;
        }
        self.select(index, mods, false, cx);
        false
    }

    /// A plain click on a title opens outside multi-selection. Modified clicks or clicks while
    /// multiple covers are selected adjust the selection instead of opening.
    pub fn click_title(&mut self, index: usize, mods: Modifiers, cx: &App) -> bool {
        if !self.multiple() && !mods.shift && !mods.secondary(cx) {
            return true;
        }
        self.select(index, mods, false, cx);
        false
    }

    pub fn click_check(&mut self, index: usize, mods: Modifiers, cx: &App) {
        if mods.shift {
            self.select(index, mods, false, cx);
        } else {
            self.toggle(index);
        }
    }

    pub fn multiple(&self) -> bool {
        self.ordered.len() > 1
    }

    pub fn clamp(&mut self, total: usize) {
        if self.cursor.is_some_and(|i| i >= total)
            || self.anchor.is_some_and(|i| i >= total)
            || self.picked.len() > total
        {
            *self = Self::default();
        }
    }

    fn add(&mut self, index: usize) {
        if self.picked.insert(index) {
            Rc::make_mut(&mut self.ordered).push(index);
        }
    }

    pub fn toggle(&mut self, index: usize) {
        self.cursor = Some(index);
        self.anchor = Some(index);
        if self.picked.remove(&index) {
            Rc::make_mut(&mut self.ordered).retain(|i| *i != index);
        } else {
            self.add(index);
        }
    }

    pub fn select(&mut self, index: usize, mods: Modifiers, keyboard: bool, cx: &App) {
        let additive = mods.secondary(cx);
        if mods.shift {
            let anchor = self.anchor.or(self.cursor).unwrap_or(index);
            if !additive {
                // Keep the order of surviving picks when a range grows or shrinks.
                let range = anchor.min(index)..=anchor.max(index);
                self.picked.retain(|row| range.contains(row));
                Rc::make_mut(&mut self.ordered).retain(|row| range.contains(row));
            }
            self.anchor = Some(anchor);
            for delta in 0..=anchor.abs_diff(index) {
                self.add(if anchor <= index {
                    anchor + delta
                } else {
                    anchor - delta
                });
            }
        } else if !additive {
            *self = Self::default();
            self.anchor = Some(index);
            self.add(index);
        } else if keyboard {
            self.anchor = Some(index);
        } else {
            self.toggle(index);
        }
        self.cursor = Some(index);
    }

    pub fn shortcut(&mut self, event: &KeyDownEvent, total: usize, cx: &App) -> bool {
        self.shortcut_in(event, 0..total, cx)
    }

    pub fn shortcut_in(&mut self, event: &KeyDownEvent, rows: std::ops::Range<usize>, cx: &App) -> bool {
        if rows.is_empty() {
            return false;
        }
        let mods = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "a" if mods.secondary(cx) && !mods.shift => {
                self.cursor = self.cursor.filter(|i| rows.contains(i)).or(Some(rows.start));
                self.anchor = self.cursor;
                self.ordered = Rc::new(rows.clone().collect());
                self.picked = rows.collect();
            }
            "space" if mods.secondary(cx) && !event.is_held => self.toggle(self.cursor.unwrap_or(rows.start)),
            "escape" if !self.picked.is_empty() => *self = Self::default(),
            _ => return false,
        }
        true
    }

    fn batch(&self, revision: u64, source: Rc<dyn GridSource>) -> Batch {
        Batch {
            source,
            rows: self.ordered.clone(),
            revision,
        }
    }

    pub fn menu(&self, ui: &UiCx, revision: u64, source: Rc<dyn GridSource>, index: usize, route: Route) -> Menu {
        let batch = (self.multiple() && self.contains(index)).then(|| self.batch(revision, source));
        Menu::covers(ui.clone(), CoverChoice { route, batch })
    }

    pub fn play(&self, ui: &UiCx, revision: u64, source: Rc<dyn GridSource>, window: &mut Window, cx: &mut App) {
        if !self.multiple() {
            return;
        }
        self.batch(revision, source)
            .with_target(ui.clone(), window, cx, |what, ui, _, _| {
                ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
                    what,
                    start: Start::First,
                    shuffle: None,
                }));
            });
    }
}

#[derive(Clone)]
pub(crate) struct CoverChoice {
    pub route: Route,
    batch: Option<Batch>,
}

#[derive(Clone)]
struct Batch {
    source: Rc<dyn GridSource>,
    rows: Rc<Vec<usize>>,
    revision: u64,
}

fn target(route: &Route) -> Option<PlayTarget> {
    match route.kind {
        RouteKind::Album => Some(PlayTarget::Album(AlbumId(route.id?))),
        RouteKind::Artist => Some(PlayTarget::Artist(ArtistId(route.id?))),
        _ => None,
    }
}

impl CoverChoice {
    pub fn with_target(
        &self,
        ui: &UiCx,
        window: &mut Window,
        cx: &mut App,
        apply: impl FnOnce(PlayTarget, UiCx, &mut Window, &mut App) + 'static,
    ) {
        if let Some(batch) = &self.batch {
            batch.clone().with_target(ui.clone(), window, cx, apply);
        } else if let Some(what) = target(&self.route) {
            apply(what, ui.clone(), window, cx);
        }
    }
}

impl Batch {
    fn with_target(
        self,
        ui: UiCx,
        window: &mut Window,
        cx: &mut App,
        apply: impl FnOnce(PlayTarget, UiCx, &mut Window, &mut App) + 'static,
    ) {
        window
            .spawn(cx, async move |cx| {
                let result = self.resolve(&ui).await;
                let _ = cx.update(|window, cx| {
                    if let Some(what) = result {
                        apply(what, ui, window, cx);
                    } else {
                        window.push_notification(
                            Notification::new()
                                .with_type(NotificationType::Warning)
                                .message(t!("kit.selection-incomplete")),
                            cx,
                        );
                    }
                });
            })
            .detach();
    }

    // Refetch only the selected pages, which may have scrolled out of the cache.
    // Never apply part of a selection or mix two revisions.
    async fn resolve(&self, ui: &UiCx) -> Option<PlayTarget> {
        let current = || ui.engine.slices().library.borrow().revision == self.revision;
        let mut pages = BTreeMap::<u32, Vec<_>>::new();
        for (slot, &row) in self.rows.iter().enumerate() {
            let row = u32::try_from(row).ok()?;
            pages
                .entry(row / PAGE_SIZE * PAGE_SIZE)
                .or_default()
                .push((slot, (row % PAGE_SIZE) as usize));
        }
        let mut targets = vec![None; self.rows.len()];
        for (offset, rows) in pages {
            if !current() {
                return None;
            }
            let page = self.source.load_page(ui, offset, PAGE_SIZE).await?;
            for (slot, index) in rows {
                targets[slot] = target(&page.items.get(index)?.route);
            }
        }
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for what in targets {
            if !current() {
                return None;
            }
            match what? {
                PlayTarget::Album(id) => {
                    let QueryResult::Album(detail) = ui.engine.query(Query::Album { id }).await.ok()? else {
                        return None;
                    };
                    if detail.album.id != id {
                        return None;
                    }
                    ids.extend(detail.discs.into_iter().flatten().map(|track| track.id));
                }
                PlayTarget::Artist(id) => {
                    let mut offset = 0;
                    loop {
                        if !current() {
                            return None;
                        }
                        let query = Query::Tracks {
                            filter: TrackFilter::Artist(id),
                            sort: TrackSort {
                                by: TrackSortKey::Album,
                                descending: false,
                            },
                            offset,
                            limit: PAGE_SIZE,
                        };
                        let QueryResult::Tracks(page) = ui.engine.query(query).await.ok()? else {
                            return None;
                        };
                        let count = u32::try_from(page.items.len()).ok()?;
                        if page.offset != offset || count != PAGE_SIZE.min(page.total.checked_sub(offset)?) {
                            return None;
                        }
                        offset += count;
                        // A collaboration can appear in more than one artist's catalogue.
                        ids.extend(page.items.into_iter().map(|t| t.id).filter(|id| seen.insert(*id)));
                        if offset >= page.total {
                            break;
                        }
                    }
                }
                _ => return None,
            }
        }
        (current() && !ids.is_empty()).then_some(PlayTarget::Tracks(ids))
    }
}
