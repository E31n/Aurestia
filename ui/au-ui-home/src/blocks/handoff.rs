//! A card and its destination can have different parents and clipping masks.
//! Paint the departing artwork in one cached layer above the widget. Only the
//! new tree participates in hit testing, focus traversal and accessibility.
use std::cell::Cell;
use std::rc::Rc;

use au_contracts::ids::CoverId;
use au_contracts::widget::{Block, Node, TextValue};
use au_ui_kit::cover::cover;
use au_ui_kit::motion::Preset;
use gpui_kit::{
    AnyElement, App, AppContext as _, AvailableSpace, Bounds, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, StyleRefinement, Styled as _, Window, canvas, div, point, size,
};

use super::{BlockCx, Entry, blend::Phase, children, layout, style::Appearance};

type Rect = Bounds<Pixels>;
type Slot = Rc<Cell<Rect>>;

// Keep the cost bounded even for a custom widget with a key on every item.
const LIMIT: usize = 12;

#[derive(Clone, Copy)]
struct Pose {
    rect: Rect,
    alpha: f32,
}

impl Pose {
    fn towards(self, target: Option<Rect>, t: f32) -> Self {
        let from = self.rect;
        let to = target.filter(|r| !r.is_empty()).unwrap_or(from);
        let mix = |a: Pixels, b: Pixels| a + (b - a) * t;
        let rect = Rect {
            origin: point(mix(from.origin.x, to.origin.x), mix(from.origin.y, to.origin.y)),
            size: size(
                mix(from.size.width, to.size.width),
                mix(from.size.height, to.size.height),
            ),
        };
        // Keep the card legible on its way across, then dissolve into the destination.
        let fade = if from == to { t } else { t * t };
        Self {
            rect,
            alpha: self.alpha * (1. - fade),
        }
    }
}

struct Face {
    node: Rc<Node>,
    children: Vec<layout::Child>,
    style: Rc<Appearance>,
}

/// The picture of a card. Only that travels: words on their way across other words cannot be read.
fn art(node: &Node) -> Option<CoverId> {
    match &node.block {
        Block::Cover { of, .. } => *of,
        block => children(block).iter().find_map(art),
    }
}

impl Face {
    fn draw(&self, pose: Pose, round: f32, index: usize) -> AnyElement {
        let common = &self.node.common;
        let area = pose.rect.size;
        let round = self.style.px(round);
        let mut face = div()
            .id(("outgoing", index))
            .relative()
            .w(area.width)
            .h(area.height)
            .overflow_hidden()
            .rounded(round)
            .opacity(pose.alpha * common.opacity)
            .flex()
            .items_center()
            .justify_center();
        if let Some(of) = art(&self.node) {
            let side = area.width.max(area.height);
            face = face.child(cover(Some(of), side).turned(common.turn).round(round));
        } else {
            face = face.child(layout::container(&self.node.block, &self.children, &self.style));
        }
        face.into_any_element()
    }
}

pub(super) struct Departure {
    face: Rc<Face>,
    slot: Slot,
    from: Pose,
}

struct Flight {
    face: Rc<Face>,
    from: Pose,
    target: Option<Target>,
    last: Cell<Pose>,
}

struct Target {
    slot: Slot,
    round: f32,
}

pub(super) struct Overlay {
    flights: Vec<Rc<Flight>>,
    phase: Phase,
}

// Reusing controls here would give an old action a second life.
pub(super) fn passive(node: &Node) -> bool {
    node.common.press.is_none()
        && node.common.hold.is_none()
        && matches!(
            &node.block,
            Block::Text {
                value: TextValue::Fixed(_),
                ..
            } | Block::Cover { .. }
                | Block::Space
                | Block::Column { .. }
                | Block::Row { .. }
                | Block::Stack { .. }
        )
        && children(&node.block).iter().all(passive)
}

fn visit(entry: &Entry, f: &mut impl FnMut(&Entry)) {
    if entry.node.common.key.is_some() {
        f(entry);
    } else if matches!(entry.node.block, Block::Carousel { .. }) {
        if let Some(page) = entry.children.get(entry.page.get()) {
            visit(page, f);
        }
    } else {
        for child in &entry.children {
            visit(child, f);
        }
    }
}

pub(super) fn capture(root: Option<&Entry>, cx: &App) -> Vec<Departure> {
    let mut before = Vec::new();
    let Some(root) = root else { return before };
    visit(root, &mut |entry| {
        let rect = entry.bounds.get();
        if before.len() == LIMIT || rect.is_empty() {
            return;
        }
        match &entry.node.block {
            Block::Cover { .. } => {}
            Block::Stack { children } if children.iter().all(passive) => {}
            _ => return,
        }
        let part = entry.child.view.read(cx);
        before.push(Departure {
            face: Rc::new(Face {
                node: entry.node.clone(),
                children: part.data.children.clone(),
                style: part.data.style.clone(),
            }),
            slot: entry.bounds.clone(),
            from: Pose {
                rect,
                alpha: part.blend.shown,
            },
        });
    });
    before
}

fn destination(root: &Entry, face: &Face) -> Option<Target> {
    let mut found = None;
    let mut duplicate = false;
    visit(root, &mut |entry| {
        if entry.node.common.key == face.node.common.key {
            duplicate |= found.is_some();
            found = Some(Target {
                slot: entry.bounds.clone(),
                round: entry.node.common.round,
            });
        }
    });
    if duplicate { None } else { found }
}

impl Overlay {
    fn retarget(&mut self, before: Vec<Departure>, root: &Entry) {
        // A skip during a skip starts where the last frame left the card.
        // There is no animation queue. Retire faint copies first.
        let mut flights = Vec::with_capacity(LIMIT);
        let mut add = |face: Rc<Face>, from: Pose| {
            if from.alpha > 0.01 {
                flights.push(Rc::new(Flight {
                    target: destination(root, &face),
                    face,
                    from,
                    last: Cell::new(from),
                }));
            }
        };
        for item in before {
            add(item.face, item.from);
        }
        for old in self.flights.drain(..) {
            add(old.face.clone(), old.last.get());
        }
        if flights.len() > LIMIT {
            flights.sort_by(|a, b| b.from.alpha.total_cmp(&a.from.alpha));
            flights.truncate(LIMIT);
        }
        self.flights = flights;
        self.phase.start();
    }
}

pub(super) fn compose(body: AnyElement, mut before: Vec<Departure>, root: &Entry, cx: &mut BlockCx) -> AnyElement {
    if !cx.style.moves {
        cx.tree.handoff = None;
        return body;
    }
    before.retain(|old| {
        let mut reused = false;
        visit(root, &mut |entry| reused |= Rc::ptr_eq(&entry.bounds, &old.slot));
        !reused
    });
    if !before.is_empty() {
        let overlay = cx.tree.handoff.get_or_insert_with(|| {
            cx.cx.new(|_| Overlay {
                flights: Vec::new(),
                phase: Phase::default(),
            })
        });
        overlay.update(cx.cx, |overlay, cx| {
            overlay.retarget(before, root);
            cx.notify();
        });
    }
    let Some(overlay) = &cx.tree.handoff else { return body };
    if overlay.read(cx.cx).flights.is_empty() {
        return body;
    }
    let drawings = overlay.clone().cached(StyleRefinement::default().size_full());
    div()
        .relative()
        .size_full()
        .child(body)
        .child(div().absolute().inset_0().child(drawings))
        .into_any_element()
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.phase.sample("handoff", Preset::Smooth, window, cx);
        if t >= 1. {
            self.flights.clear();
        }
        div()
            .relative()
            .size_full()
            .children(self.flights.iter().enumerate().map(|(i, flight)| {
                let flight = flight.clone();
                // Read final bounds after flex/grid prepaint. The old drawing has
                // its own tiny layout and never contributes to the widget size.
                canvas(
                    move |_, window, cx| {
                        let pose = flight.from.towards(flight.target.as_ref().map(|to| to.slot.get()), t);
                        flight.last.set(pose);
                        let round = flight.face.node.common.round;
                        let round = round + (flight.target.as_ref().map_or(round, |to| to.round) - round) * t;
                        let mut face = flight.face.draw(pose, round, i);
                        face.prepaint_as_root(
                            pose.rect.origin,
                            pose.rect.size.map(AvailableSpace::Definite),
                            window,
                            cx,
                        );
                        face
                    },
                    |_, mut face, window, cx| face.paint(window, cx),
                )
                .absolute()
                .inset_0()
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::px;

    fn card(x: f32, width: f32) -> Rect {
        Rect {
            origin: point(px(x), px(20.)),
            size: size(px(width), px(60.)),
        }
    }

    #[test]
    fn reverse_from_the_current_position_and_fade_in_place_without_a_match() {
        let start = Pose {
            rect: card(200., 90.),
            alpha: 1.,
        };
        let half = start.towards(Some(card(0., 130.)), 0.5);
        assert_eq!(half.rect, card(100., 110.));
        assert_eq!(half.towards(Some(start.rect), 0.).rect, half.rect);
        assert_eq!(half.towards(Some(start.rect), 0.5).rect, card(150., 100.));
        let gone = half.towards(None, 1.);
        assert_eq!(gone.rect, half.rect);
        assert_eq!(gone.alpha, 0.);
    }
}
