//! A widget instance lives across moves. Only a change of widget, configuration or usable size remounts it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::engine::{HomeIntent, Intent, WidgetIntent};
use au_contracts::home::{ArtState, Emblem, Press, Tile, TileStyle, Variant};
use au_contracts::ids::WidgetId;
use au_contracts::widget::WidgetFrame;
use au_theme::skin::{DrawnLayer, DrawnTile, ResolvedSkin};
use au_ui_kit::{Tokens, UiCx, colour, t};
use gpui_kit::{
    AccessibleAction, Bounds, Context, Div, Entity, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Pixels, Point, Render, Role, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled as _, Task, Window, div, point, px, size, text,
};

use crate::area::at;
use crate::blocks;
use crate::{Tempo, card, decor, material, scene};

/// An explicit tile choice may name a locally installed family without a skin file.
pub(crate) fn family(
    font: &au_contracts::home::FontRef,
    explicit: bool,
    folder: Option<&str>,
    cx: &mut gpui_kit::App,
) -> String {
    if explicit && font.file.is_none() && !font.family.is_empty() {
        font.family.clone()
    } else {
        material::family(font, folder, cx)
    }
}

// Lobby-only choice. The media itself stays in TileStyle so loading, consent
// and sharing use the same path as a background picture.
pub(crate) const EMBLEM: &str = "aurestia.emblem";
pub(crate) const PICTURE: &str = "@picture";

pub(crate) const VECTOR: &str = "@vector";

pub(crate) fn emblem(tile: &Tile) -> Option<&str> {
    let value = tile.config.get(EMBLEM)?;
    if value.is_object() {
        Some(VECTOR)
    } else {
        value.as_str()
    }
}

/// Saved vector art also passes the skin's path checks when it comes from a pack.
pub(crate) fn layers(tile: &Tile, skin: &ResolvedSkin, own: Option<&Emblem>, look: &DrawnTile) -> Vec<DrawnLayer> {
    use serde::Deserialize as _;
    if let Some(value) = tile.config.get(EMBLEM)
        && let Some(raw) = value.get("layers").and_then(serde_json::Value::as_array)
        && (1..=16).contains(&raw.len())
        && let Ok(sign) = Emblem::deserialize(value)
    {
        let drawn = skin.sign(VECTOR, Some(&sign), look);
        if drawn.len() == raw.len() {
            return drawn;
        }
    }
    skin.sign(sign_widget(tile), own, look)
}

pub(crate) fn sign_widget(tile: &Tile) -> &str {
    emblem(tile)
        .filter(|id| !matches!(*id, PICTURE | VECTOR))
        .unwrap_or(&tile.widget)
}

pub(crate) type Frames = Rc<RefCell<HashMap<String, (String, Arc<WidgetFrame>)>>>;

pub(crate) struct Spec {
    pub tile: Tile,
    pub bounds: Bounds<Pixels>,
    pub unit: f32,
    pub content_unit: f32,
    pub rank: usize,
    pub picture: Option<ArtState>,
    pub skin: Rc<ResolvedSkin>,
    pub folder: Option<String>,
    pub emblem: Vec<DrawnLayer>,
    pub broken: bool,
    pub name: String,
    pub tempo: Tempo,
    /// What loops by itself, only while music plays.
    pub animate: bool,
    /// What answers a change or a hand, also while the music is paused.
    pub moves: bool,
    pub editing: bool,
}

impl Spec {
    pub(crate) fn sign_picture(&self) -> Option<&ArtState> {
        if emblem(&self.tile) == Some(PICTURE) {
            self.picture.as_ref().filter(|p| matches!(p, ArtState::Ready { .. }))
        } else {
            None
        }
    }

    fn mount(&self) -> WidgetIntent {
        let units = |length: Pixels| (length.as_f32() / self.content_unit * 10.).round() / 10.;
        let mut config = self.tile.config.clone();
        if let Some(fields) = config.as_object_mut() {
            fields.remove(EMBLEM);
        }
        WidgetIntent::Mount {
            instance: self.tile.id.clone(),
            id: WidgetId(self.tile.widget.clone()),
            width: units(self.bounds.size.width),
            height: units(self.bounds.size.height),
            config,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PressKind {
    Tap,
    Double,
    Hold,
    Up,
    Down,
}

pub struct TileBody {
    ui: UiCx,
    spec: Spec,
    look: DrawnTile,
    pub blocks: blocks::BlockTree,
    frame: Arc<WidgetFrame>,
    cache: Frames,
    pub(crate) focus: FocusHandle,
    _watch: Task<()>,
    selection: Option<SharedString>,
    mounted: WidgetIntent,
}

impl TileBody {
    pub(crate) fn new(spec: Spec, ui: UiCx, cache: Frames, cx: &mut Context<Self>) -> Self {
        let mounted = spec.mount();
        ui.engine.dispatch(Intent::Widget(mounted.clone()));
        let mut receiver = ui.engine.frame(&spec.tile.id);
        let mut frame = receiver.borrow_and_update().clone();
        if frame.revision == 0
            && let Some((widget, last)) = cache.borrow().get(&spec.tile.id)
            && *widget == spec.tile.widget
        {
            frame = last.clone();
        }
        let watch = cx.spawn(async move |tile, cx| {
            while receiver.changed().await.is_ok() {
                let next = receiver.borrow_and_update().clone();
                if tile
                    .update(cx, |tile, cx| {
                        tile.accept(next);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let look = spec.skin.tile(&spec.tile.style);
        let mut body = Self {
            ui,
            spec,
            look,
            frame: Arc::default(),
            cache,
            blocks: Default::default(),
            focus: cx.focus_handle(),
            _watch: watch,
            selection: None,
            mounted,
        };
        body.accept(frame);
        body
    }

    pub(crate) fn entrance(&self) -> au_contracts::home::Entrance {
        self.spec.skin.motion.entrance
    }

    pub(crate) fn widget(&self) -> &str {
        &self.spec.tile.widget
    }

    pub(crate) fn configure(&mut self, spec: Spec, cx: &mut Context<Self>) {
        self.spec = spec;
        self.mount_size();
        if !self.spec.editing {
            self.selection = None;
        }
        self.resolve();
        cx.notify();
    }

    fn mount_size(&mut self) {
        let mount = self.spec.mount();
        if mount != self.mounted {
            self.mounted = mount.clone();
            self.ui.engine.dispatch(Intent::Widget(mount));
        }
    }

    pub(crate) fn preview(
        &mut self,
        bounds: Bounds<Pixels>,
        selection: Option<SharedString>,
        resizing: bool,
        cx: &mut Context<Self>,
    ) {
        let redraw = self.spec.bounds.size != bounds.size || selection != self.selection;
        self.selection = selection;
        self.spec.bounds = bounds;
        // A lift is only a visual change. Resizing, on the other hand, asks for a different view.
        if resizing {
            self.mount_size();
        }
        if redraw {
            cx.notify();
        }
    }

    fn accept(&mut self, frame: Arc<WidgetFrame>) {
        if frame.revision != 0 {
            self.cache.borrow_mut().insert(
                self.spec.tile.id.clone(),
                (self.spec.tile.widget.clone(), frame.clone()),
            );
        }
        let was_missing = self.missing();
        self.frame = frame;
        if self.missing() || was_missing {
            self.resolve();
        }
    }

    fn missing(&self) -> bool {
        self.spec.broken || self.frame.revision == 0
    }

    fn resolve(&mut self) {
        self.look = if self.missing() {
            self.spec.skin.tile(&TileStyle {
                variant: Variant::Quiet,
                ..TileStyle::default()
            })
        } else {
            self.spec.skin.tile(&self.spec.tile.style)
        };
    }

    fn label(&self) -> SharedString {
        if self.missing() {
            return t!("stage.missing", name = self.spec.name.as_str());
        }
        self.frame
            .root
            .common
            .label
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .or_else(|| blocks::label(&self.frame.root))
            .unwrap_or(&self.spec.name)
            .into()
    }

    /// A preview can position the existing entity without rebuilding the frame or mounting a second widget.
    pub fn at(body: &Entity<Self>, bounds: Bounds<Pixels>, stage: Bounds<Pixels>) -> Div {
        at(bounds, stage).child(body.clone().cached(StyleRefinement::default().size_full()))
    }

    pub(crate) fn emblem_center(&self) -> Point<Pixels> {
        let (content, sign) = self.content();
        scene::emblem_center(
            self.spec.bounds,
            content.origin.x - self.spec.bounds.origin.x,
            sign > 0.,
        )
    }

    pub(crate) fn frost(&self, frost: &scene::Frost) -> Option<gpui_kit::AnyElement> {
        // A picture can only be cut out as a rectangle.
        if !self.look.frosted || card::special(&self.look) {
            return None;
        }
        let round = self.look.corner == au_contracts::home::Corner::Round;
        scene::blurred_scene(
            frost,
            px(if round {
                self.look.corner_size * self.spec.unit
            } else {
                0.
            }),
        )
    }

    fn content(&self) -> (Bounds<Pixels>, f32) {
        let bounds = self.spec.bounds;
        let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let pad = (self.look.pad * self.spec.unit).min(w.min(h) / 2.);
        let (left, top, right, bottom) = card::inside(&self.look, self.spec.unit);
        let width = (w - pad * 2. - left - right).max(0.);
        let height = (h - pad * 2. - top - bottom).max(0.);
        // Beside a widget that has no place for its sign, only where the skin wants one.
        let sign = if (self.spec.emblem.is_empty() && self.spec.sign_picture().is_none())
            || (self.spec.skin.icon.watermark <= 0. && emblem(&self.spec.tile).is_none())
            || self.missing()
            || blocks::has_emblem(&self.frame.root)
        {
            0.
        } else {
            height.min(width / 3.)
        };
        (
            Bounds {
                origin: bounds.origin + point(px(pad + left), px(pad + top)),
                size: size(px(width - sign), px(height)),
            },
            sign,
        )
    }

    pub fn node(&self, position: Option<Point<Pixels>>, hold: bool) -> Option<&str> {
        if self.missing() {
            return None;
        }
        let common = &self.frame.root.common;
        position.and_then(|p| self.blocks.action(p, hold)).or(if hold {
            common.hold.as_deref()
        } else {
            common.press.as_deref()
        })
    }

    pub(crate) fn double(&self, at: Point<Pixels>) -> bool {
        self.spec.tile.actions.double.is_some() && self.node(Some(at), false).is_none()
    }

    pub(crate) fn activate(&self, kind: PressKind, at: Option<Point<Pixels>>) -> bool {
        if self.spec.editing {
            return false;
        }
        if matches!(kind, PressKind::Tap | PressKind::Hold)
            && let Some(node) = self.node(at, kind == PressKind::Hold)
        {
            self.ui.engine.dispatch(Intent::Widget(WidgetIntent::Press {
                instance: self.spec.tile.id.clone(),
                node: node.into(),
            }));
            return true;
        }
        let actions = &self.spec.tile.actions;
        let action = match kind {
            PressKind::Tap => &actions.tap,
            PressKind::Hold => &actions.hold,
            PressKind::Double => &actions.double,
            PressKind::Up => &actions.scroll_up,
            PressKind::Down => &actions.scroll_down,
        };
        if let Some(action) = action {
            self.ui
                .engine
                .dispatch(Intent::Home(HomeIntent::Act { action: action.clone() }));
            return true;
        }
        false
    }
}

impl Render for TileBody {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let spec = &self.spec;
        let look = &self.look;
        let label = self.label();
        let tokens = *Tokens::get(cx);
        let (area, sign) = self.content();
        let family = family(&look.font, spec.tile.style.font.is_some(), spec.folder.as_deref(), cx);
        let weak = cx.weak_entity();
        let mut body = div()
            .id(spec.tile.id.clone())
            .size_full()
            .relative()
            .role(Role::Button)
            .aria_label(self.selection.clone().unwrap_or_else(|| label.clone()))
            .aria_selected(self.selection.is_some())
            // A handle of its own has to say itself that Tab stops here.
            .track_focus(&self.focus.clone().tab_index(spec.rank as isize).tab_stop(true))
            .cursor_pointer()
            .opacity(look.opacity)
            .on_a11y_action(AccessibleAction::Click, move |_, _, cx| {
                let _ = weak.update(cx, |tile, _| tile.activate(PressKind::Tap, None));
            })
            .on_key_down(cx.listener(|tile, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" {
                    let kind = if event.keystroke.modifiers.shift {
                        PressKind::Hold
                    } else {
                        PressKind::Tap
                    };
                    tile.activate(kind, None);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(material::surface(
                look,
                spec.bounds,
                spec.unit,
                spec.folder.as_deref(),
                window,
                cx,
            ));
        if emblem(&spec.tile) != Some(PICTURE)
            && let Some(source) = &look.picture
            && let Some(image) = scene::art(
                spec.picture.as_ref(),
                source,
                spec.bounds,
                &self.ui,
                "tile-picture",
                spec.animate,
            )
        {
            body = body.child(div().absolute().inset_0().overflow_hidden().child(image));
        }
        let accent = colour(look.accent);
        for item in &look.ornaments {
            body = body.child(decor::ornament(
                item,
                spec.bounds,
                spec.unit,
                spec.tempo,
                accent,
                window,
                cx,
            ));
        }
        if let Some(bar) = material::bar(&spec.skin, look, spec.unit, spec.tempo) {
            body = body.child(bar);
        }
        if sign > 0. {
            let art = if let Some(image) = scene::sign_picture(spec.sign_picture(), spec.animate) {
                div().absolute().size(px(sign)).child(image)
            } else {
                decor::layers(&spec.emblem, sign, sign, spec.tempo, accent, window, cx)
            };
            body = body.child(
                art.left(area.origin.x - spec.bounds.origin.x + area.size.width)
                    .top((spec.bounds.size.height - px(sign)) / 2.),
            );
        }
        let mut content = at(area, spec.bounds)
            .overflow_hidden()
            .font_family(family)
            .font_weight(FontWeight(f32::from(look.font.weight)))
            .text_size(px(14. * look.text_scale))
            .text_color(colour(look.ink));
        if self.missing() {
            content = content.flex().items_center().child(text!(label));
        } else {
            content = content.child(blocks::draw(
                &self.frame,
                area.size,
                &mut blocks::BlockCx::tile(&self.ui, &mut self.blocks, spec, look, cx),
            ));
        }
        let feedback = match spec.skin.motion.press {
            Press::Invert => colour(look.ink).opacity(0.3),
            Press::Flash => accent.opacity(0.3),
            _ => tokens.press,
        };
        let answer = div().absolute().inset_0().id("feedback");
        let answer = if card::special(look) {
            // In the shape of the card. A flat colour would show the rectangle under it.
            let shade = card::shade(look);
            answer
                .opacity(0.)
                .hover(|s| s.opacity(0.09))
                .active(|s| s.opacity(0.2))
                .child(material::surface(&shade, spec.bounds, spec.unit, None, window, cx))
        } else {
            // As round as the tile, or its corners would light up beside it.
            let round = if look.corner == au_contracts::home::Corner::Round {
                look.corner_size * spec.unit
            } else {
                0.
            };
            answer
                .rounded(px(round))
                .hover(|s| s.bg(tokens.hover))
                .active(|s| s.bg(feedback))
        };
        body.child(content)
            .child(answer)
            .focus_visible(|s| s.border_2().border_color(tokens.focus))
    }
}
