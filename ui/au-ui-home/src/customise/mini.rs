//! What a card shows of a lobby: its background and, in the middle, its character. The tiles say nothing at this size.
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::engine::{HomeSlice, ThemeSlice};
use au_contracts::home::{ArtRef, ArtState, Trigger};
use au_contracts::ids::PresetId;
use au_ui_kit::{Tokens, colour, small_picture, t};
use gpui_kit::{
    AnyElement, AvailableSpace, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Pixels, Styled as _, StyledImage as _, black, canvas, div, linear_color_stop, linear_gradient, px, relative, text,
};

use super::Lobbies;

pub(super) const RADIUS: Pixels = px(12.);

pub(super) struct Mini {
    pub(super) home: Arc<HomeSlice>,
    /// Behind the character of a lobby whose background is the cover of the song.
    glow: Hsla,
}

pub(super) fn miniature(id: PresetId, preview: Option<Rc<Mini>>, failed: bool, cx: &Context<Lobbies>) -> AnyElement {
    let view = cx.weak_entity();
    let tokens = *Tokens::get(cx);
    let mut frame = div()
        .relative()
        .w_full()
        .aspect_ratio(16. / 10.)
        .rounded(RADIUS)
        .overflow_hidden()
        .bg(tokens.surface_raised);
    if failed {
        frame = frame
            .flex()
            .items_center()
            .justify_center()
            .child(text!(t!("customise.retry")));
    }
    frame
        .child(
            canvas(
                move |bounds, window, cx| {
                    let visible = window.is_visible() && window.content_mask().bounds.intersects(&bounds);
                    if !visible || (preview.is_none() && !failed) {
                        let _ = view.update(cx, |page, cx| page.visibility(id, visible, cx));
                    }
                    if !visible {
                        return None;
                    }
                    let mut element = preview.as_ref()?.draw();
                    element.prepaint_as_root(bounds.origin, bounds.size.map(AvailableSpace::Definite), window, cx);
                    Some(element)
                },
                |_, element, window, cx| {
                    if let Some(mut element) = element {
                        element.paint(window, cx);
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .into_any_element()
}

impl Mini {
    pub(super) fn new(home: Arc<HomeSlice>, theme: &ThemeSlice) -> Rc<Self> {
        let glow = colour(crate::stage::resolve(&home, theme).gauge.fill);
        Rc::new(Self { home, glow })
    }

    fn draw(&self) -> AnyElement {
        let scene = &self.home.doc.scene;
        let mut root = div().relative().size_full().overflow_hidden();
        if scene.art == ArtRef::Cover {
            root = root.child(div().absolute().inset_0().rounded(RADIUS).bg(linear_gradient(
                180.,
                linear_color_stop(self.glow.opacity(0.1), 0.),
                linear_color_stop(self.glow.opacity(0.5), 1.),
            )));
        } else if let ArtState::Ready { path, .. } = &self.home.scene {
            root = root.child(
                small_picture(path.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded(RADIUS)
                    .object_fit(ObjectFit::Cover),
            );
        }
        // Less than in the lobby, where tiles have to be read on it.
        root = root.child(
            div()
                .absolute()
                .inset_0()
                .rounded(RADIUS)
                .bg(black().opacity(scene.dim.clamp(0., 0.4) * 0.6)),
        );
        if let Some(path) = self.character() {
            root = root.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(relative(0.96))
                    .debug_selector(|| "lobby-character".into())
                    .child(
                        small_picture(path)
                            .size_full()
                            .rounded(RADIUS)
                            .object_fit(ObjectFit::Contain),
                    ),
            );
        }
        root.into_any_element()
    }

    /// A video replaces the picture of the character, and its first moment stands for it.
    fn character(&self) -> Option<String> {
        let hero = self.home.doc.hero.as_ref()?;
        let video = hero
            .reactions
            .iter()
            .filter(|reaction| reaction.when == Trigger::Playing && reaction.spot.is_none())
            .find_map(|reaction| match &reaction.clip {
                Some(ArtRef::File { path }) if !au_home::pack::is_skeleton(path) => Some(path.clone()),
                _ => None,
            });
        video.or_else(|| match &self.home.hero {
            ArtState::Ready { path, .. } => Some(path.clone()),
            _ => None,
        })
    }
}
