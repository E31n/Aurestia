//! The first few songs and the coverage of the two optional analysis fields.
use std::time::Duration;

use au_contracts::engine::{
    Query, QueryResult, Rule, RuleField as F, RuleOp, RuleValue, SmartRules, TrackFilter, TrackPage,
};
use au_ui_kit::controls::{ButtonVariants as _, button};
use au_ui_kit::cover::cover;
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled, Task, TestSupportExt as _, div, px, text,
};

use super::Editor;
use super::rules::{keys, newest};
use crate::tracks::ui::{artists_line, format_duration_ms};

#[derive(Default)]
pub(super) struct Preview {
    requested: Option<SmartRules>,
    generation: u64,
    task: Option<Task<()>>,
    page: Option<TrackPage>,
    failed: bool,
}

#[derive(Default)]
pub(super) struct Coverage {
    tempo: Count,
    key: Count,
}

#[derive(Default)]
struct Count {
    asked: bool,
    total: Option<u32>,
    _task: Option<Task<()>>,
}

impl Coverage {
    fn count(&mut self, field: F) -> &mut Count {
        if field == F::Bpm {
            &mut self.tempo
        } else {
            &mut self.key
        }
    }
}

fn tracks(rules: SmartRules, limit: u32) -> Query {
    Query::Tracks {
        sort: rules.sort,
        filter: TrackFilter::Rules(rules),
        offset: 0,
        limit,
    }
}

impl Editor {
    pub(super) fn refresh(&mut self, debounce: bool, cx: &mut Context<Self>) {
        for field in [F::Bpm, F::Key] {
            if self.uses(field) && !self.coverage.count(field).asked {
                self.count_known(field, cx);
            }
        }
        let rules = self.draft.rules();
        let preview = &mut self.preview;
        if debounce && preview.requested == rules {
            return;
        }
        preview.generation = preview.generation.wrapping_add(1);
        preview.task = None;
        preview.failed = false;
        preview.requested = rules.clone();
        let Some(rules) = rules else {
            preview.page = None;
            return;
        };
        let generation = preview.generation;
        let engine = self.ui.engine.clone();
        // Dropping the old task cancels the wait or the query. Keep its last good page in place.
        preview.task = Some(cx.spawn(async move |view, cx| {
            if debounce {
                cx.background_executor().timer(Duration::from_millis(250)).await;
            }
            let result = engine.query(tracks(rules, 10)).await;
            let _ = view.update(cx, |view, cx| {
                let preview = &mut view.preview;
                if generation != preview.generation {
                    return;
                }
                if let Ok(QueryResult::Tracks(page)) = result {
                    preview.page = Some(page);
                } else {
                    preview.failed = true;
                    preview.page = None;
                }
                cx.notify();
            });
        }));
    }

    fn uses(&self, field: F) -> bool {
        self.draft.rows.iter().any(|row| row.field == field)
    }

    // The library's analysed total includes tracks for which analysis found no tempo or key.
    // Count positive tempos or the union of all 24 keys, independently of the user's filters.
    fn count_known(&mut self, field: F, cx: &mut Context<Self>) {
        let rules = if field == F::Bpm {
            vec![Rule {
                field,
                op: RuleOp::GreaterThan,
                value: RuleValue::Number(0.),
                negate: false,
            }]
        } else {
            keys()
                .map(|key| Rule {
                    field,
                    op: RuleOp::Is,
                    value: RuleValue::Text(key),
                    negate: false,
                })
                .collect()
        };
        let query = tracks(
            SmartRules {
                match_all: field == F::Bpm,
                rules,
                sort: newest(),
                limit: None,
            },
            1,
        );
        let engine = self.ui.engine.clone();
        let revision = self.revision;
        let counter = self.coverage.count(field);
        counter.asked = true;
        counter._task = Some(cx.spawn(async move |view, cx| {
            if let Ok(QueryResult::Tracks(page)) = engine.query(query).await {
                let _ = view.update(cx, |view, cx| {
                    if view.revision == revision {
                        view.coverage.count(field).total = Some(page.total);
                        cx.notify();
                    }
                });
            }
        }));
    }

    pub(super) fn note(&self) -> Option<SharedString> {
        let tempo = self.uses(F::Bpm);
        let key = self.uses(F::Key);
        let mut note = match (tempo, key) {
            (true, true) => t!("smart.no-both"),
            (true, false) => t!("smart.no-bpm"),
            (false, true) => t!("smart.no-key"),
            _ => return None,
        }
        .to_string();
        if tempo && let Some(total) = self.coverage.tempo.total {
            note.push_str(&format!("  {}", t!("smart.known-bpm", count = total)));
        }
        if key && let Some(total) = self.coverage.key.total {
            note.push_str(&format!("  {}", t!("smart.known-key", count = total)));
        }
        Some(note.into())
    }

    pub(super) fn results(&self, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let preview = &self.preview;
        let mut list = v_flex()
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(tokens.border)
            .pt_4()
            .gap_1();
        let heading = preview
            .page
            .as_ref()
            .map_or_else(|| t!("smart.preview"), |page| t!("kit.songs", count = page.total));
        list = list.child(
            div()
                .id("smart-count")
                .test_support()
                .role(Role::Status)
                .aria_label(heading.clone())
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .pb_2()
                .child(text!(heading)),
        );
        if let Some(page) = &preview.page {
            for (i, song) in page.items.iter().take(10).enumerate() {
                let artist = artists_line(&song.artists);
                let length = format_duration_ms(u64::from(song.duration_ms));
                list = list.child(
                    h_flex()
                        .id(("smart-song", i))
                        .test_support()
                        .w_full()
                        .h(px(44.))
                        .flex_shrink_0()
                        .items_center()
                        .gap_3()
                        .child(cover(song.cover, px(36.)))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().child(text!(SharedString::from(song.title.clone()))))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(12.))
                                        .text_color(tokens.ink_muted)
                                        .child(text!(SharedString::from(artist))),
                                ),
                        )
                        .child(
                            div()
                                .text_color(tokens.ink_muted)
                                .child(text!(SharedString::from(length))),
                        ),
                );
            }
        } else {
            let hint = if preview.failed {
                t!("smart.preview-error")
            } else if preview.requested.is_some() {
                t!("smart.waiting")
            } else {
                t!("smart.empty")
            };
            let mut status = h_flex().gap_2().text_color(tokens.ink_muted).child(text!(hint));
            if preview.failed {
                status = status.child(button("smart-retry", t!("smart.retry")).ghost().on_click(cx.listener(
                    |editor, _: &ClickEvent, _, cx| {
                        editor.refresh(false, cx);
                        cx.notify();
                    },
                )));
            }
            list = list.child(status);
        }
        list.into_any_element()
    }
}
