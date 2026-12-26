//! Short lists for Search and Mixes. Only ask for these while the view is mounted.
use au_contracts::engine::{Query, QueryResult, Ranked, RecentItem, RecentKind, StatsRange};
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement as _, Render, Styled as _, Task, Window,
    div, px, text,
};

use super::page::{RowContext, recent_row};
use crate::stats::lists::{RankCard, RankedKind, TOP_ROWS};
use crate::tracks::ui::FocusPool;

pub(crate) struct Preview {
    ui: UiCx,
    revision: u64,
    played: Vec<RecentItem>,
    added: Vec<RecentItem>,
    artists: Vec<Ranked>,
    rows: FocusPool,
    ranks: FocusPool,
    _task: Option<Task<()>>,
}

impl Preview {
    pub(crate) fn mount<V: 'static>(ui: &UiCx, cx: &mut Context<V>) -> Entity<Self> {
        cx.new(|cx| {
            let mut view = Self {
                ui: ui.clone(),
                revision: ui.engine.slices().library.borrow().revision,
                played: Vec::new(),
                added: Vec::new(),
                artists: Vec::new(),
                rows: FocusPool::default(),
                ranks: FocusPool::default(),
                _task: None,
            };
            follow(&ui.engine.slices().library, cx, |view: &mut Self, slice, cx| {
                if view.revision != slice.revision {
                    view.revision = slice.revision;
                    view.load(true, cx);
                }
            });
            view.load(false, cx);
            view
        })
    }

    fn load(&mut self, settle: bool, cx: &mut Context<Self>) {
        let engine = self.ui.engine.clone();
        let revision = self.revision;
        if engine.slices().library.borrow().tracks == 0 {
            self._task = None;
            self.played.clear();
            self.added.clear();
            self.artists.clear();
            return;
        }
        self._task = Some(cx.spawn(async move |view, cx| {
            if settle {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
            }
            for what in [RecentKind::Played, RecentKind::Added] {
                if let Ok(QueryResult::Recent(mut items)) = engine
                    .query(Query::Recent {
                        what,
                        limit: TOP_ROWS as u32,
                    })
                    .await
                {
                    items.truncate(TOP_ROWS);
                    items.retain(|item| item.track.is_some() || item.album.is_some());
                    let _ = view.update(cx, |view, cx| {
                        if view.revision == revision {
                            if what == RecentKind::Played {
                                view.played = items;
                            } else {
                                view.added = items;
                            }
                            cx.notify();
                        }
                    });
                }
            }
            if let Ok(QueryResult::Stats(mut report)) = engine
                .query(Query::Stats {
                    range: StatsRange::Week,
                })
                .await
            {
                report.top_artists.truncate(TOP_ROWS);
                let _ = view.update(cx, |view, cx| {
                    if view.revision == revision {
                        view.artists = report.top_artists;
                        cx.notify();
                    }
                });
            }
        }));
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        self.rows.ensure(self.played.len() + self.added.len(), cx);
        self.ranks.ensure(self.artists.len(), cx);
        let context = RowContext {
            tokens: &tokens,
            window,
            cx,
        };
        let mut sections = h_flex().w_full().flex_wrap().items_start().gap_4();
        let mut offset = 0;
        for (key, title, items) in [
            ("played", t!("discover.recent-played"), &self.played),
            ("added", t!("discover.recent-added"), &self.added),
        ] {
            if items.is_empty() {
                continue;
            }
            let mut column = v_flex().flex_1().min_w(px(240.)).gap_1().child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .pb_1()
                    .child(text!(id = key, title)),
            );
            for (index, item) in items.iter().enumerate() {
                let focus = self.rows.get(offset).clone();
                offset += 1;
                column = column.child(recent_row(&self.ui, key, index, item, focus, &context));
            }
            sections = sections.child(column);
        }
        if !self.artists.is_empty() {
            let artists = RankCard {
                heading: t!("discover.week-artists"),
                items: &self.artists,
                kind: RankedKind::Artist,
                pool: &self.ranks,
                tokens: &tokens,
                ui: &self.ui,
            };
            sections = sections.child(artists.render(window, cx));
        }
        sections
    }
}
