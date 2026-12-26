//! Intrinsic sizes for cached views. Flex and grid still do the final placement in GPUI.

use std::rc::Rc;

use au_contracts::widget::{Align, Block, Justify, Node, TextValue};
use gpui_kit::{AnyElement, Div, Entity, IntoElement as _, ParentElement as _, StyleRefinement, Styled as _, div, px};

use super::render::Part;
use super::style::Appearance;
use super::{headline, typography};

#[derive(Clone)]
pub(super) struct Child {
    pub view: Entity<Part>,
    pub natural: (f32, f32),
    pub node: Rc<Node>,
}

impl Child {
    /// An overlay has the whole slot unless the author gave it a size.
    pub fn overlay(&self) -> Div {
        let mut style = StyleRefinement::default().size_full();
        let (w, h) = self.natural;
        if matches!(self.node.block, Block::Emblem { .. } | Block::Text { .. }) {
            style = style.max_w_full().max_h_full();
        }
        if self.node.common.w.is_some() || square(&self.node.block) {
            style = style.w(px(w));
        }
        if self.node.common.h.is_some() || square(&self.node.block) {
            style = style.h(px(h));
        }
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(self.view.clone().cached(style))
    }

    pub fn flow(&self, row: bool, stretch: bool, scrolling: bool) -> AnyElement {
        let c = &self.node.common;
        let (w, h) = self.natural;
        let mut style = StyleRefinement::default().min_w_0().min_h_0().max_w_full();
        // A centred child may otherwise be taller than the row that clips it.
        if row && !scrolling {
            style = style.max_h_full();
        }
        let stretch_w = !row
            && c.w.is_none()
            && !square(&self.node.block)
            && (stretch
                || matches!(
                    self.node.block,
                    Block::Bar { .. }
                        | Block::Slider { .. }
                        | Block::Row { .. }
                        | Block::Chart { .. }
                        | Block::Spectrum { .. }
                        | Block::Picture { .. }
                        | Block::Scroll { .. }
                ));
        style = if stretch_w { style.w_full() } else { style.w(px(w)) };
        if !row || !stretch || c.h.is_some() || square(&self.node.block) {
            style = style.h(px(h));
        }
        let fixed = if row { c.w } else { c.h };
        if scrolling || square(&self.node.block) || fixed.is_some() {
            style = style.flex_shrink_0();
        }
        if c.grow > 0. {
            style = style.flex_grow(c.grow);
            if row && c.w.is_none() {
                style = style.w(px(0.));
            } else if !row && c.h.is_none() {
                style = style.h(px(0.));
            }
        }
        self.view.clone().cached(style).into_any_element()
    }
}

fn square(block: &Block) -> bool {
    matches!(
        block,
        Block::Cover { .. } | Block::Emblem { .. } | Block::Icon { .. } | Block::Ring { .. }
    )
}

pub(super) fn measure(node: &Node, children: &[Child], skin: &Appearance) -> (f32, f32) {
    let u = skin.unit;
    let (mut width, mut height, mut total_w, mut total_h) = (0_f32, 0_f32, 0., 0.);
    for child in children {
        let (w, h) = child.natural;
        width = width.max(w);
        height = height.max(h);
        total_w += w;
        total_h += h;
    }
    let gaps = children.len().saturating_sub(1) as f32 * u;
    let (w, h) = match &node.block {
        Block::Column { gap, .. } => (width, total_h + gap * gaps),
        Block::Row { gap, .. } => (total_w + gap * gaps, height),
        Block::Grid { columns, gap, .. } => {
            let cols = usize::from((*columns).max(1));
            let rows = children.len().div_ceil(cols);
            (
                width * cols as f32 + gap * u * (cols - 1) as f32,
                height * rows as f32 + gap * u * rows.saturating_sub(1) as f32,
            )
        }
        Block::Cover { size, .. } | Block::Icon { size, .. } | Block::Emblem { size } | Block::Ring { size, .. } => {
            (size * u, size * u)
        }
        Block::Text {
            role,
            value,
            lines,
            scale,
            ..
        } => {
            let em =
                typography::units(*role) * scale * u * skin.look.text_scale * typography::scale(*role, *lines, skin);
            let wide = typography::wide(*role, skin);
            let line = if typography::cut_out(*role, *lines, skin) {
                headline::TALL
            } else {
                1.25
            };
            let count = match value {
                TextValue::Fixed(s) => s.chars().map(|ch| if ch.is_ascii() { wide } else { 1. }).sum::<f32>(),
                _ => 6.,
            };
            (em * count.ceil(), em * line * f32::from((*lines).max(1)))
        }
        Block::Bar { .. } => (8. * u, skin.gauge.width.max(0.25) * u),
        Block::Button { text, .. } => (text.as_ref().map_or(4., |t| t.chars().count() as f32 + 6.) * u, 4. * u),
        Block::Toggle { .. } => (4. * u, 4. * u),
        Block::Slider { .. } => (12. * u, 4. * u),
        Block::Stars { .. } => (15. * u, 3. * u),
        Block::Lyric { lines, translation, .. } => (
            16. * u,
            (2.5 + if *translation { 2. } else { 0. }) * u * f32::from(*lines),
        ),
        Block::Spectrum { .. } | Block::Chart { .. } | Block::Picture { .. } => (10. * u, 6. * u),
        _ => (width, height),
    };
    let c = &node.common;
    let pad = c.pad * u * 2.;
    (
        c.w.map_or(w + pad, |v| v * u).max(0.),
        c.h.map_or(h + pad, |v| v * u).max(0.),
    )
}

pub(super) fn container(block: &Block, items: &[Child], skin: &Appearance) -> Div {
    let base = div().relative().size_full();
    match block {
        Block::Row {
            gap, align, justify, ..
        }
        | Block::Column {
            gap, align, justify, ..
        } => {
            let row = matches!(block, Block::Row { .. });
            let base = base.flex().gap(skin.px(*gap));
            let base = match (row, skin.look.mirror) {
                (true, false) => base.flex_row(),
                (true, true) => base.flex_row_reverse(),
                _ => base.flex_col(),
            };
            let base = match align {
                Align::Center => base.items_center(),
                Align::End => base.items_end(),
                Align::Stretch => base.items_stretch(),
                _ => base.items_start(),
            };
            let base = match justify {
                Justify::Center => base.justify_center(),
                Justify::End => base.justify_end(),
                Justify::Between => base.justify_between(),
                _ => base.justify_start(),
            };
            base.children(items.iter().map(|item| item.flow(row, *align == Align::Stretch, false)))
        }
        Block::Grid { columns, gap, .. } => {
            let cols = u16::from((*columns).max(1));
            let rows = items.len().div_ceil(usize::from(cols)).max(1) as u16;
            base.grid().grid_cols(cols).grid_rows(rows).gap(skin.px(*gap)).children(
                items
                    .iter()
                    .map(|item| div().relative().min_w_0().min_h_0().child(item.overlay())),
            )
        }
        _ => base.children(items.iter().map(Child::overlay)),
    }
}
