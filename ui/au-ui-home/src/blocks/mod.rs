//! Retained GPUI views and the hit map for one widget instance.

mod bindings;
mod blend;
mod button;
mod chart;
mod gauge;
mod handoff;
mod headline;
mod layout;
mod live;
mod lyric;
mod media;
mod pages;
mod render;
mod style;
mod typography;

use std::cell::Cell;
use std::rc::Rc;

use au_contracts::home::TileStyle;
use au_contracts::widget::{Block, Live, Node, TextValue, WidgetFrame};
use au_theme::skin::{DrawnTile, ResolvedSkin};
use au_ui_kit::{Registry, Tokens, UiCx};
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, IntoElement as _, Pixels, Point, Size, StyleRefinement, Styled as _,
};

use crate::Tempo;
use crate::tile::Spec;
use layout::Child;
pub use live::live_number;
use render::Part;
use style::Appearance;

pub fn register(_: &mut Registry) {}

/// Keep this with the view, one per tile or preview. Dropping it drops its interactive state.
#[derive(Default)]
pub struct BlockTree {
    root: Option<Entry>,
    handoff: Option<gpui_kit::Entity<handoff::Overlay>>,
    appearance: Option<Rc<Appearance>>,
    builds: usize,
}

/// An address in the finished frame. The node includes the displayed value, Live or Bind.
/// Fixed values carry no template expression. The editor must look that up in the manifest.
#[derive(Debug)]
pub struct BlockHit<'a> {
    pub path: &'a [usize],
    pub node: &'a Node,
    /// The last sample used to draw a live label or gauge.
    pub live: Option<(Live, f32)>,
    pub bounds: Bounds<Pixels>,
}

impl BlockTree {
    pub fn at(&self, at: Point<Pixels>) -> Option<BlockHit<'_>> {
        let entry = self.root.as_ref()?.target(at)?;
        Some(BlockHit {
            path: &entry.path,
            node: &entry.node,
            bounds: entry.bounds.get(),
            live: live::source(&entry.node.block).map(|name| (name, entry.sample.get())),
        })
    }

    pub fn action(&self, at: Point<Pixels>, hold: bool) -> Option<&str> {
        let mut entry = self.root.as_ref()?;
        let path = &entry.target(at)?.path;
        let mut action = entry.action(hold);
        for &i in path {
            entry = &entry.children[i];
            action = entry.action(hold).or(action);
        }
        action
    }

    /// Cumulative number of new or changed block descriptions, excluding animation ticks.
    pub fn builds(&self) -> usize {
        self.builds
    }
}

pub struct BlockCx<'a> {
    tree: &'a mut BlockTree,
    ui: &'a UiCx,
    style: Rc<Appearance>,
    cx: &'a mut App,
}

impl<'a> BlockCx<'a> {
    /// A standalone preview uses the current skin and the widget's own sign.
    pub fn new(
        ui: &'a UiCx,
        tree: &'a mut BlockTree,
        instance: &str,
        widget: &str,
        unit: f32,
        cx: &'a mut App,
    ) -> Self {
        let slices = ui.engine.slices();
        let theme = slices.theme.borrow();
        let home = slices.home.borrow();
        let skin = ResolvedSkin::new(&home.skin, &theme.tokens);
        let widgets = slices.widgets.borrow();
        let own = widgets
            .installed
            .iter()
            .find(|w| w.id.0 == widget)
            .and_then(|w| w.emblem.as_ref());
        let animate = !theme.reduce_motion && !cx.reduce_motion();
        let play = slices.playback.borrow();
        let mut tempo = Tempo::new(
            true,
            !animate,
            play.status == au_contracts::engine::PlayStatus::Playing,
            home.doc.motion.idle,
            play.track.as_ref().and_then(|t| t.bpm).unwrap_or(120.),
        );
        tempo.pulse = home.doc.motion.beat * skin.motion.beat;
        let style = Appearance {
            instance: instance.into(),
            widget: widget.into(),
            unit: unit.max(8.),
            look: skin.tile(&TileStyle::default()),
            fonts: skin.fonts.clone(),
            cutout: None,
            override_font: false,
            folder: au_theme::skin::folder_of(&home.skin.id).map(str::to_owned),
            emblem: skin.emblem(widget, own),
            sign_picture: None,
            gauge: skin.gauge.clone(),
            tokens: *Tokens::get(cx),
            tempo,
            animate,
            moves: animate,
        };
        Self {
            ui,
            tree,
            style: Rc::new(style),
            cx,
        }
    }

    /// The builder may be editing a sign which isn't installed yet.
    pub fn with_emblem(mut self, layers: Vec<au_theme::skin::DrawnLayer>) -> Self {
        Rc::make_mut(&mut self.style).emblem = layers;
        self
    }

    pub(crate) fn tile(ui: &'a UiCx, tree: &'a mut BlockTree, spec: &Spec, look: &DrawnTile, cx: &'a mut App) -> Self {
        let style = Appearance {
            instance: spec.tile.id.clone(),
            widget: spec.tile.widget.clone(),
            // Match the units used to choose the widget view, including zoom.
            unit: spec.content_unit,
            look: look.clone(),
            fonts: spec.skin.fonts.clone(),
            cutout: spec.skin.cutout.clone().filter(|_| look.cutout),
            override_font: spec.tile.style.font.is_some(),
            folder: spec.folder.clone(),
            emblem: spec.emblem.clone(),
            sign_picture: spec.sign_picture().cloned(),
            gauge: spec.skin.gauge.clone(),
            tokens: *Tokens::get(cx),
            tempo: spec.tempo,
            animate: spec.moves,
            moves: spec.moves,
        };
        Self {
            ui,
            tree,
            style: Rc::new(style),
            cx,
        }
    }
}

pub fn draw(frame: &WidgetFrame, area: Size<Pixels>, cx: &mut BlockCx<'_>) -> AnyElement {
    let restyle = cx.tree.appearance.as_ref() != Some(&cx.style);
    let old = cx.tree.root.take();
    let before = if cx.style.moves && old.as_ref().is_some_and(|entry| entry.node.as_ref() != &frame.root) {
        handoff::capture(old.as_ref(), cx.cx)
    } else {
        Vec::new()
    };
    let root = reconcile(old, &frame.root, &mut Vec::new(), restyle, cx);
    let mut style = StyleRefinement::default().w(area.width).h(area.height);
    if let Some(w) = frame.root.common.w {
        style = style.w(cx.style.px(w));
    }
    if let Some(h) = frame.root.common.h {
        style = style.h(cx.style.px(h));
    }
    let element = root.child.view.clone().cached(style).into_any_element();
    let element = handoff::compose(element, before, &root, cx);
    cx.tree.root = Some(root);
    cx.tree.appearance = Some(cx.style.clone());
    element
}

pub(crate) fn children(block: &Block) -> &[Node] {
    match block {
        Block::Column { children, .. }
        | Block::Row { children, .. }
        | Block::Stack { children }
        | Block::Grid { children, .. }
        | Block::Scroll { children }
        | Block::Carousel { children, .. }
        | Block::Ring { children, .. } => children,
        _ => &[],
    }
}

pub(crate) fn has_emblem(node: &Node) -> bool {
    matches!(node.block, Block::Emblem { .. }) || children(&node.block).iter().any(has_emblem)
}

pub(crate) fn label(node: &Node) -> Option<&str> {
    node.common
        .label
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| match &node.block {
            Block::Text {
                value: TextValue::Fixed(s),
                ..
            }
            | Block::Button { text: Some(s), .. }
                if !s.is_empty() =>
            {
                Some(s)
            }
            _ => children(&node.block).iter().find_map(label),
        })
}

struct Entry {
    node: Rc<Node>,
    path: Vec<usize>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    sample: Rc<Cell<f32>>,
    page: Rc<Cell<usize>>,
    child: Child,
    children: Vec<Entry>,
}

impl Entry {
    fn target(&self, at: Point<Pixels>) -> Option<&Self> {
        let bounds = self.bounds.get();
        if bounds.is_empty() || !bounds.contains(&at) {
            return None;
        }
        // A retained off-screen carousel page still knows where it used to be.
        let inner = if matches!(self.node.block, Block::Carousel { .. }) {
            self.children.get(self.page.get()).and_then(|child| child.target(at))
        } else {
            self.children.iter().rev().find_map(|child| child.target(at))
        };
        Some(inner.unwrap_or(self))
    }

    fn action(&self, hold: bool) -> Option<&str> {
        let common = &self.node.common;
        if hold {
            common.hold.as_deref()
        } else {
            common.press.as_deref()
        }
    }
}

fn reconcile(mut old: Option<Entry>, node: &Node, path: &mut Vec<usize>, restyle: bool, cx: &mut BlockCx) -> Entry {
    if !restyle && let Some(entry) = old.take_if(|e| e.node.as_ref() == node) {
        return entry;
    }
    let mounting = cx.tree.appearance.is_none();
    // A different identity gets fresh bindings. The outgoing visual holds
    // only its passive children, never an old press or focus target.
    old = old.filter(|e| e.node.common.key == node.common.key);
    cx.tree.builds += 1;
    let mut previous = old
        .as_mut()
        .map(|e| std::mem::take(&mut e.children))
        .unwrap_or_default()
        .into_iter();
    let children: Vec<_> = children(&node.block)
        .iter()
        .enumerate()
        .map(|(index, child)| {
            path.push(index);
            let next = reconcile(previous.next(), child, path, restyle, cx);
            path.pop();
            next
        })
        .collect();
    let parts: Vec<_> = children.iter().map(|child| child.child.clone()).collect();
    let natural = layout::measure(node, &parts, &cx.style);
    let node = Rc::new(node.clone());
    let bounds = old.as_ref().map(|entry| entry.bounds.clone()).unwrap_or_default();
    let sample = Rc::default();
    let page = old.as_ref().map(|e| e.page.clone()).unwrap_or_default();
    let data = render::Data {
        node: node.clone(),
        children: parts,
        bounds: Rc::clone(&bounds),
        page: Rc::clone(&page),
        sample: Rc::clone(&sample),
        style: cx.style.clone(),
    };
    let view = if let Some(old) = old.filter(|e| render::compatible(&e.node.block, &node.block)) {
        old.child.view.update(cx.cx, |part, cx| {
            part.blend.change(&part.data.node, &data.node, data.style.moves);
            part.data = data;
            cx.notify();
        });
        old.child.view
    } else {
        cx.cx.new(|app| Part::new(cx.ui.clone(), data, mounting, app))
    };
    let child = Child {
        view,
        natural,
        node: node.clone(),
    };
    Entry {
        node,
        path: path.clone(),
        bounds,
        sample,
        page,
        child,
        children,
    }
}
