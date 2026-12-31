//! The page is sized by the shell. Solve inside that rectangle, not the window viewport.

pub(crate) mod input;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use au_contracts::engine::{HomeSlice, Intent, PlayStatus, PlaybackSlice, WidgetIntent};
use au_contracts::home::{Accent, Entrance, LayoutKind};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::{ThemeMode, ThemeTokens};
use au_contracts::widget::WidgetState;
use au_theme::palette::BRAND_SEED;
use au_theme::skin::{ResolvedSkin, Skin, readable_skins};
use au_theme::tokens::{NEUTRAL_SEED, ResolvedMode, tokens as palette, words_on};
use au_ui_kit::controls::{ButtonVariants as _, button, empty_state};
use au_ui_kit::{Command, IconName, Registry, Tokens, UiCx, Zoomed, follow, t};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, AppContext as _, AvailableSpace, Bounds, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SpringConfig, Styled as _, Subscription,
    Task, WeakEntity, Window, canvas, div, px, sampled_easing, text,
};

use crate::tile::{Frames, Spec};
use crate::{StageArea, Tempo, TileArea, TileBody, editor, scene};

#[derive(Default)]
struct Visit {
    page: Option<WeakEntity<Stage>>,
    frames: Frames,
}

type Current = Rc<RefCell<Visit>>;

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Home, |_, ui, window, cx| {
        cx.new(|cx| Stage::new(ui, window, cx)).into()
    });
    reg.command(Command {
        id: "home.loosen",
        title: "editor.change",
        section: "stage.title",
        keys: &[],
        widgets: Some("app"),
        run: |ui, cx| {
            if ui.nav.current(cx).kind == RouteKind::Home {
                let visit: Current = ui.nav.keep("stage", cx);
                if let Some(page) = &visit.borrow().page {
                    let _ = page.update(cx, |stage, cx| stage.toggle(cx));
                }
            }
        },
    });
    reg.command(Command {
        id: "home.hideTiles",
        title: "stage.hide",
        section: "stage.title",
        keys: &[],
        widgets: Some("app"),
        run: |ui, cx| {
            if ui.nav.current(cx).kind == RouteKind::Home {
                let visit: Current = ui.nav.keep("stage", cx);
                if let Some(page) = &visit.borrow().page {
                    let _ = page.update(cx, |stage, cx| stage.set_hidden(true, cx));
                }
            }
        },
    });
}

pub(crate) struct Stage {
    pub(crate) editor: editor::Editor,
    pub(crate) ui: UiCx,
    pub(crate) area: Option<Rc<StageArea>>,
    pub(crate) rest: Option<Rc<StageArea>>,
    pub(crate) scene: scene::State,
    pub(crate) tiles: HashMap<String, Entity<TileBody>>,
    frames: Frames,
    resolved: Option<Rc<ResolvedSkin>>,
    hidden: bool,
    returning: bool,
    pub(crate) input: input::Input,
    _events: Vec<Subscription>,
    playback_watch: Option<Task<()>>,
}

fn playback(slice: &PlaybackSlice) -> (PlayStatus, Option<f32>, Option<au_contracts::ids::CoverId>) {
    let track = slice.track.as_ref();
    (slice.status, track.and_then(|t| t.bpm), track.and_then(|t| t.cover))
}

/// During startup the document can arrive before the engine's resolved skin and palette.
pub(crate) fn selected(home: &HomeSlice) -> &Skin {
    if home.skin.id == home.doc.skin.id || home.skin.id != Skin::default().id {
        return &home.skin;
    }
    static BUNDLED: OnceLock<Vec<Skin>> = OnceLock::new();
    let bundled = BUNDLED.get_or_init(|| readable_skins().0);
    home.skins
        .iter()
        .chain(bundled)
        .find(|skin| skin.id == home.doc.skin.id)
        .unwrap_or(&home.skin)
}

pub(crate) fn resolve(home: &HomeSlice, theme: &au_contracts::engine::ThemeSlice) -> ResolvedSkin {
    let mode = match theme.mode {
        ThemeMode::Light => ResolvedMode::Light,
        ThemeMode::Amoled => ResolvedMode::Amoled,
        _ => ResolvedMode::Dark,
    };
    let mut tokens = *theme.tokens;
    if tokens == ThemeTokens::default() {
        tokens = palette(BRAND_SEED, mode, theme.contrast);
    }
    match home.doc.skin.accent {
        Accent::Fixed { color } => {
            tokens.accent = color;
            tokens.accent_ink = words_on(color);
        }
        Accent::Neutral => tokens.accent = palette(NEUTRAL_SEED, mode, theme.contrast).accent,
        _ => {}
    }
    ResolvedSkin::new(selected(home), &tokens)
}

impl Stage {
    fn new(ui: UiCx, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let visit: Current = ui.nav.keep("stage", cx);
        let returning = visit.borrow_mut().page.replace(cx.weak_entity()).is_some();
        let frames = visit.borrow().frames.clone();
        let slices = ui.engine.slices();
        follow(&slices.home, cx, |stage: &mut Self, _, _| stage.invalidate());
        follow(&slices.theme, cx, |stage: &mut Self, _, _| stage.invalidate());
        follow(&slices.widgets, cx, |stage: &mut Self, _, _| stage.invalidate());
        let playback_watch = window.is_visible().then(|| Self::watch_playback(&ui, cx));
        let events = vec![
            cx.observe_window_visibility(window, |stage, visibility, _, cx| {
                if visibility.is_visible() {
                    stage.playback_watch = Some(Self::watch_playback(&stage.ui, cx));
                } else {
                    // Retain the controller for pending imports, undo and unsaved edits.
                    // Only the visible Lobby needs a live scene and playback tick updates.
                    stage.playback_watch = None;
                    std::mem::take(&mut stage.scene).release(cx);
                    stage.unmount_tiles();
                    stage.tiles.shrink_to_fit();
                    *stage.frames.borrow_mut() = Default::default();
                }
                stage.invalidate();
                cx.notify();
            }),
            cx.observe(ui.nav.history(), |stage, _, cx| {
                stage.hidden = false;
                stage.invalidate();
                if stage.ui.nav.current(cx).kind != RouteKind::Home {
                    stage.scene.suspend();
                    stage.unmount();
                }
                cx.notify();
            }),
            input::restore_key(window, cx),
        ];
        cx.on_release(|stage, cx| {
            stage.unmount();
            stage.scene.release(cx);
        })
        .detach();
        Self {
            ui,
            editor: editor::Editor::default(),
            area: None,
            rest: None,
            scene: scene::State::default(),
            tiles: HashMap::new(),
            frames,
            resolved: None,
            hidden: false,
            returning,
            input: input::Input::default(),
            _events: events,
            playback_watch,
        }
    }

    fn watch_playback(ui: &UiCx, cx: &mut Context<Self>) -> Task<()> {
        let mut receiver = ui.engine.slices().playback.clone();
        let signature = |slice: &PlaybackSlice| {
            let (status, bpm, cover) = playback(slice);
            (
                status,
                bpm,
                cover,
                slice.play,
                slice.track.as_ref().is_some_and(|t| t.state.liked),
            )
        };
        let mut last = signature(&receiver.borrow_and_update());
        cx.spawn(async move |stage, cx| {
            while receiver.changed().await.is_ok() {
                let next = signature(&receiver.borrow_and_update());
                if next == last && next.0 == PlayStatus::Playing {
                    if stage
                        .update(cx, |stage, cx| {
                            if stage.scene.sample(&stage.ui) {
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                } else if next != last {
                    last = next;
                    if stage
                        .update(cx, |stage, cx| {
                            // A song change can change tempo or art, but must not swallow a press.
                            if stage.ui.nav.current(cx).kind == RouteKind::Home {
                                stage.rest = None;
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }
        })
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn accepts_sign(&self, sign: &au_contracts::home::Emblem) -> bool {
        let check = |skin: &ResolvedSkin| skin.emblem(crate::tile::VECTOR, Some(sign)).len() == sign.layers.len();
        if let Some(skin) = &self.resolved {
            return check(skin);
        }
        // A native file picker may have hidden the window and invalidated the skin.
        let slices = self.ui.engine.slices();
        check(&resolve(&slices.home.borrow(), &slices.theme.borrow()))
    }

    fn invalidate(&mut self) {
        self.input = input::Input::default();
        if let Some(settings) = &mut self.editor.settings {
            settings.row_tokens = None;
        }
        self.resolved = None;
        self.area = None;
        self.rest = None;
    }

    fn set_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        self.hidden = hidden;
        self.invalidate();
        if hidden {
            self.scene.cancel();
            self.unmount();
        }
        cx.notify();
    }

    fn unmount(&mut self) {
        self.editor.close(&self.ui);
        self.unmount_tiles();
    }

    fn unmount_tiles(&mut self) {
        for (instance, _) in self.tiles.drain() {
            self.ui
                .engine
                .dispatch(Intent::Widget(WidgetIntent::Unmount { instance }));
        }
    }

    fn sync(&mut self, home: &HomeSlice, area: &StageArea, visible: bool, preview: bool, cx: &mut Context<Self>) {
        let slices = self.ui.engine.slices();
        let theme = slices.theme.borrow().clone();
        let widgets = slices.widgets.borrow().clone();
        let source = selected(home);
        let skin = if let Some(skin) = &self.resolved {
            skin.clone()
        } else {
            let skin = Rc::new(resolve(home, &theme));
            self.scene
                .skin(skin.clone(), source.id.strip_prefix("aurestia.").map(str::to_owned));
            self.resolved = Some(skin.clone());
            skin
        };
        let (status, bpm, _) = playback(&slices.playback.borrow());
        let playing = status == PlayStatus::Playing;
        let motion = &home.doc.motion;
        let reduced = theme.reduce_motion || cx.reduce_motion();
        let animate = visible && !reduced && matches!(status, PlayStatus::Playing | PlayStatus::Idle);
        let mut tempo = Tempo::new(animate, reduced, playing, motion.idle, bpm.unwrap_or(120.));
        tempo.pulse = motion.beat * skin.motion.beat;
        let layout = if area.kind == LayoutKind::Portrait {
            &home.doc.layouts.portrait
        } else {
            &home.doc.layouts.landscape
        };
        let engine = &self.ui.engine;
        if !preview {
            self.frames.borrow_mut().retain(|id, (widget, _)| {
                home.doc
                    .layouts
                    .landscape
                    .tiles
                    .iter()
                    .chain(&home.doc.layouts.portrait.tiles)
                    .any(|tile| &tile.id == id && tile.widget == *widget)
            });
            self.tiles.retain(|id, body| {
                let keep = layout
                    .tiles
                    .iter()
                    .any(|tile| !tile.hidden && &tile.id == id && tile.widget == body.read(cx).widget());
                if !keep {
                    engine.dispatch(Intent::Widget(WidgetIntent::Unmount { instance: id.clone() }));
                }
                keep
            });
        }
        for placed in &area.tiles {
            if preview && !self.editor.selected.contains(&placed.id) {
                continue;
            }
            let Some(tile) = layout.tiles.iter().find(|t| t.id == placed.id) else {
                continue;
            };
            let info = widgets.installed.iter().find(|item| item.id.0 == tile.widget);
            let mut tile = tile.clone();
            if let Some(settings) = &self.editor.settings {
                settings.preview(&mut tile);
            }
            let sign = crate::tile::sign_widget(&tile);
            let sign_info = if sign == tile.widget {
                info
            } else {
                widgets.installed.iter().find(|item| item.id.0 == sign)
            };
            let spec = Spec {
                bounds: placed.bounds,
                unit: area.solved.unit,
                content_unit: area.content_unit(),
                rank: placed.reading_order,
                skin: skin.clone(),
                folder: source.id.strip_prefix("aurestia.").map(str::to_owned),
                picture: home.pictures.get(&tile.id).cloned(),
                emblem: crate::tile::layers(
                    &tile,
                    &skin,
                    sign_info.and_then(|i| i.emblem.as_ref()),
                    &skin.tile(&tile.style),
                ),
                broken: info.is_some_and(|i| !matches!(&i.state, WidgetState::Ready)),
                name: info.map_or_else(|| tile.widget.clone(), |i| i.name.clone()),
                tile,
                tempo,
                editing: self.editor.loose,
                moves: visible && !reduced,
                animate,
            };
            if let Some(body) = self.tiles.get(&placed.id) {
                body.update(cx, |body, cx| body.configure(spec, cx));
            } else {
                let body = cx.new(|cx| TileBody::new(spec, self.ui.clone(), self.frames.clone(), cx));
                self.tiles.insert(placed.id.clone(), body);
            }
        }
    }

    fn draw(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let visible = window.is_visible();
        if !visible {
            return div().size_full().into_any_element();
        }
        let home = self.ui.engine.slices().home.borrow().clone();
        let active = self.ui.nav.current(cx).kind == RouteKind::Home;
        let zoom = Zoomed::now(cx);
        let mut layout_changed = false;
        let mut area = if let Some(area) = self
            .rest
            .as_ref()
            .filter(|area| area.bounds == bounds && area.window_zoom == zoom)
        {
            // Only the pose and the editor's displayed bounds can change between solves.
            // Reuse both vectors and their tile IDs unless a drag still owns this frame.
            let mut frame = self.area.take().unwrap_or_else(|| area.clone());
            let pose = Rc::make_mut(&mut frame);
            pose.scene = area.scene;
            pose.character = area.character;
            if self.editor.loose {
                for (tile, rest) in pose.tiles.iter_mut().zip(&area.tiles) {
                    tile.bounds = rest.bounds;
                }
            }
            frame
        } else {
            let area = Rc::new(StageArea::new(&home, bounds).zoomed(zoom));
            layout_changed = true;
            self.rest = Some(area.clone());
            area
        };
        let reduced = cx.reduce_motion() || self.ui.engine.slices().theme.borrow().reduce_motion;
        let animate = visible && active && !reduced;
        self.editor.prepare(&area, bounds);
        let preview = self
            .editor
            .settings
            .as_mut()
            .is_some_and(|s| std::mem::take(&mut s.preview_dirty));
        if active && !self.hidden && (layout_changed || preview) {
            self.sync(&home, &area, visible, !layout_changed, cx);
        }
        self.editor.preview(&home.doc, Rc::make_mut(&mut area), cx);
        if active && self.editor.loose {
            self.project(Rc::make_mut(&mut area), animate, window, cx);
        }
        let emblem = area.tiles.iter().rev().find_map(|p| {
            let body = self.tiles.get(&p.id)?.read(cx);
            (body.widget() == "now-playing").then(|| body.emblem_center())
        });
        let presentation = scene::Presentation {
            visible: visible && active,
            // Keep layout effects steady while editing without stopping the rig.
            reduced,
            editing: self.editor.loose,
            emblem,
        };
        let mut layers = scene::layer(
            &home,
            Rc::make_mut(&mut area),
            &self.ui,
            &mut self.scene,
            presentation,
            window,
            cx,
        );
        // Keep the editor's placeholder and intentional reactions, but never shield
        // a tile with the empty rectangle of a missing decorative character.
        if !self.editor.loose
            && area.hero_image.is_none()
            && !self.scene.has_hero_rig()
            && home.doc.hero.as_ref().is_some_and(|hero| hero.reactions.is_empty())
        {
            Rc::make_mut(&mut area).character = None;
        }
        if active
            && !self.hidden
            && !self.editor.loose
            && (self.scene.has_hero_rig()
                || home.doc.hero.as_ref().is_some_and(|hero| {
                    au_home::react::pick(&hero.reactions, au_contracts::home::Trigger::Tap, None).is_some()
                }))
            && let Some(group) = layers.character.take()
        {
            let page = cx.weak_entity();
            let button = self.scene.button(
                &area,
                &home.doc.name,
                move |hold, cx| {
                    let _ = page.update(cx, |stage, cx| {
                        stage.scene.enter(hold, &stage.ui);
                        cx.notify();
                    });
                },
                cx,
            );
            // The art lives in the group. This separate keyboard/accessibility
            // target must never paint its rectangular focus ring over the art.
            // The editor draws its own selection handles.
            layers.character = Some(group.children(button.map(|target| target.opacity(0.))));
        }
        self.area = Some(area.clone());
        let welcome = !self.editor.loose && area.tiles.is_empty() && home.doc.id.is_empty() && home.doc.hero.is_none();
        let root = self.draw_content(&area, layers, active, animate, welcome, cx);
        let mut page = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .tab_group()
            .bg(Tokens::get(cx).background)
            .child(root);
        if active && !self.hidden {
            if self.editor.loose || self.editor.has_overlay() {
                // Editing also uses Shift+arrows to resize the selected tile.
                page = page.key_context("LobbyEditor");
            }
            let settings = self.draw_settings(&area, window, cx);
            let layer = self.overlay(&area, animate, window, cx).children(settings);
            if self.editor.loose {
                // Keep even nested controls (sliders, buttons, scroll views) out of hit testing.
                return page.child(input::listen(layer.occlude(), cx)).into_any_element();
            }
            page = page.child(layer);
        }
        if active {
            page = input::listen(page, cx);
        }
        page.into_any_element()
    }

    fn draw_content(
        &self,
        area: &StageArea,
        layers: scene::Layers,
        active: bool,
        animate: bool,
        welcome: bool,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let bounds = self.editor.viewport;
        let scene::Layers {
            background,
            mut character,
            reply,
            frost,
        } = layers;
        let mut root = crate::area::at(bounds, bounds).child(background);
        if self.hidden || area.hero_index == 0 {
            root = root.children(character.take());
        }
        if self.editor.loose {
            root = root.child(div().absolute().inset_0().bg(Tokens::get(cx).background.opacity(0.25)));
        }
        if self.hidden {
            root = root.child(
                div()
                    .absolute()
                    .bottom_4()
                    .right_4()
                    .text_color(Tokens::get(cx).ink_muted)
                    .child(text!(t!("stage.show"))),
            );
        } else if active {
            if welcome {
                let nav = self.ui.nav.clone();
                root = root.child(
                    div().absolute().inset_0().flex().items_center().justify_center().child(
                        empty_state(IconName::MusicLibrary2, t!("stage.welcome"), t!("stage.help")).action(
                            button("open-library", t!("stage.browse"))
                                .primary()
                                .on_click(move |_, _, cx| {
                                    nav.go(
                                        Route {
                                            kind: RouteKind::Tracks,
                                            id: None,
                                            text: None,
                                        },
                                        cx,
                                    );
                                }),
                        ),
                    ),
                );
            }
            let mut lifted = Vec::new();
            for (index, placed) in area.tiles.iter().enumerate() {
                if index == area.hero_index {
                    root = root.children(character.take());
                }
                if let Some(body) = self.tiles.get(&placed.id) {
                    let mut tile = TileBody::at(body, placed.bounds, bounds)
                        .debug_selector(|| format!("lobby-tile-{}", placed.id));
                    if let Some(glass) = body.read(cx).frost(&frost) {
                        tile = crate::area::at(placed.bounds, bounds)
                            .child(glass)
                            .child(tile.left_0().top_0());
                    }
                    if self.editor.lifted(&placed.id) {
                        let lean = self.editor.lean();
                        let shade = crate::area::at(placed.bounds, bounds)
                            .left(placed.bounds.origin.x - bounds.origin.x + lean.x)
                            .top(placed.bounds.origin.y - bounds.origin.y + lean.y)
                            .rounded(px(10.))
                            .shadow_lg();
                        lifted.push((shade, tile));
                        continue;
                    }
                    root = root.child(enter(
                        tile,
                        placed,
                        area,
                        body.read(cx).entrance(),
                        self.returning,
                        animate && !self.editor.loose,
                    ));
                }
            }
            root = root.children(character).child(reply);
            for (shade, tile) in lifted {
                root = root.child(shade).child(tile);
            }
        }
        root
    }
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = cx.entity();
        canvas(
            move |bounds, window, cx| {
                let mut element = page.update(cx, |stage, cx| stage.draw(bounds, window, cx));
                element.prepaint_as_root(bounds.origin, bounds.size.map(AvailableSpace::Definite), window, cx);
                element
            },
            |_, mut element, window, cx| element.paint(window, cx),
        )
        .size_full()
    }
}

fn enter(
    tile: gpui_kit::Div,
    placed: &TileArea,
    area: &StageArea,
    mode: Entrance,
    returning: bool,
    animate: bool,
) -> AnyElement {
    if !animate || matches!(mode, Entrance::None) {
        return tile.into_any_element();
    }
    let duration = if returning { 160 } else { 420 };
    let delay = if returning {
        0.
    } else {
        (placed.reading_order as f32 * 35.).min(280.) / 420.
    };
    static EASE: OnceLock<Box<dyn Fn(f32) -> f32 + Send + Sync>> = OnceLock::new();
    let ease = EASE.get_or_init(|| Box::new(sampled_easing(SpringConfig::new(260., 28., 1.), 0.005).1));
    let animation = Animation::new(Duration::from_millis(duration))
        .with_easing(move |t| ease(((t - delay) / (1. - delay)).max(0.)).clamp(0., 1.));
    let offset = placed.bounds.origin - area.bounds.origin;
    let origin = area
        .tiles
        .iter()
        .find(|p| p.block == placed.block)
        .unwrap_or(placed)
        .bounds
        .center();
    let edge = origin - area.bounds.center();
    let horizontal = edge.x.abs() >= edge.y.abs();
    let shift = px(6.
        * area.solved.unit
        * if horizontal {
            edge.x.as_f32().signum()
        } else {
            edge.y.as_f32().signum()
        });
    tile.with_animation(format!("enter-{}", placed.id), animation, move |tile, t| {
        if mode == Entrance::Fade {
            tile.opacity(t)
        } else if horizontal {
            tile.left(offset.x + shift * (1. - t))
        } else {
            tile.top(offset.y + shift * (1. - t))
        }
    })
    .into_any_element()
}
