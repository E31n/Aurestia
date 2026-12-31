//! User-facing pages are independent of the smaller, virtualized engine requests.
use std::ops::Range;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{AnyElement, Context, Div, Entity, IntoElement, ParentElement, Styled, div, px, text};

use crate::controls::{Disableable, IconName, icon_button};
use crate::t;

const ENTRIES: usize = 1_000;

#[derive(Clone, Copy, Debug)]
pub struct Pagination {
    index: usize,
    total: usize,
}

impl Pagination {
    pub fn new(index: usize, total: usize) -> Self {
        Self {
            index: index.min(total.saturating_sub(1) / ENTRIES),
            total,
        }
    }

    pub fn index(self) -> usize {
        self.index
    }

    /// Zero-based absolute item indices. A partial last grid row must stop at the end.
    pub fn range(self) -> Range<usize> {
        let start = self.index * ENTRIES;
        start..start.saturating_add(ENTRIES).min(self.total)
    }

    /// Keep the controls outside the scrollable viewport and its key handlers.
    pub fn wrap<V: 'static>(
        self,
        body: impl IntoElement,
        view: &Entity<V>,
        change: fn(&mut V, usize, &mut Context<V>),
    ) -> AnyElement {
        let Some(controls) = self.controls(view, change) else {
            return body.into_any_element();
        };
        v_flex()
            .size_full()
            .child(div().relative().flex_1().min_h_0().w_full().child(body))
            .child(controls)
            .into_any_element()
    }

    pub fn controls<V: 'static>(
        self,
        view: &Entity<V>,
        change: fn(&mut V, usize, &mut Context<V>),
    ) -> Option<AnyElement> {
        self.inline_controls(view, change)
            .map(|row| row.w_full().justify_center().py(px(4.)).into_any_element())
    }

    pub(crate) fn inline_controls<V: 'static>(
        self,
        view: &Entity<V>,
        change: fn(&mut V, usize, &mut Context<V>),
    ) -> Option<Div> {
        let count = self.total.div_ceil(ENTRIES);
        if count <= 1 {
            return None;
        }
        let current = self.index;
        let last = count - 1;
        let position = t!("kit.page-position", current = current + 1, count = count);
        let button = |id: &'static str, icon, label: gpui_kit::SharedString, destination| {
            let view = view.downgrade();
            icon_button(id, icon, label)
                .disabled(current == destination)
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| change(view, destination, cx));
                })
        };
        Some(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .child(button(
                    "pagination-first",
                    IconName::SkipPrevious,
                    t!("kit.page-first"),
                    0,
                ))
                .child(button(
                    "pagination-previous",
                    IconName::AltArrowLeft,
                    t!("kit.page-previous"),
                    current.saturating_sub(1),
                ))
                .child(div().min_w_0().truncate().text_size(px(13.)).child(text!(position)))
                .child(button(
                    "pagination-next",
                    IconName::AltArrowRight,
                    t!("kit.page-next"),
                    (current + 1).min(last),
                ))
                .child(button("pagination-last", IconName::SkipNext, t!("kit.page-last"), last)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_boundaries_survive_deletion_and_large_totals() {
        for (index, total, expected) in [
            (2, 0, 0..0),
            (1, 1000, 0..1000),
            (1, 1001, 1000..1001),
            (2, 2000, 1000..2000),
            (9, 2001, 2000..2001),
        ] {
            assert_eq!(Pagination::new(index, total).range(), expected);
        }
        assert_eq!(Pagination::new(usize::MAX, usize::MAX).range().end, usize::MAX);
    }
}
