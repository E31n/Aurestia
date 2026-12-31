//! Covers: a quiet placeholder until the picture is there, then it fades in.

mod cache;
mod load;
mod tint;
mod turn;

pub use tint::{Tint, tint};
pub use turn::turned_picture;

use std::sync::Arc;

use au_contracts::ids::CoverId;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    App, ElementId, IntoElement, ObjectFit, ParentElement, Pixels, RenderImage, RenderOnce, Styled, StyledImage, Task,
    Window, div, img, px,
};

use self::cache::CacheKey;
pub(crate) use self::load::format_of;
use crate::controls::IconName;
use crate::motion::{Category, Preset};
use crate::registry::{Registry, UiCx};
use crate::theme::Tokens;

pub fn register(_: &mut Registry) {}

pub const MEMORY_SETTING: &str = "covers.keep_in_memory";

pub fn keep_in_memory(settings: &au_contracts::engine::SettingsSlice) -> bool {
    settings.ui::<bool>(MEMORY_SETTING).unwrap_or(false)
}

/// Apply the preference to both thumbnails and rendered rotations.
pub fn set_memory_cache(enabled: bool, cx: &mut App) {
    cache::set_retention::<CacheKey>(cx, enabled);
    cache::set_retention::<turn::Turn>(cx, enabled);
}

/// Give back decoded pictures after the main window has let go of its frame.
/// A visible mini player can still own either kind of image.
pub fn trim_idle(cx: &mut App) {
    cache::trim::<CacheKey>(cx, 0);
    cache::trim::<turn::Turn>(cx, 0);
}

/// A cover of `size` px. A cache hit is drawn at once; a new one fades in from the placeholder.
pub fn cover(id: Option<CoverId>, size: Pixels) -> Cover {
    Cover {
        id,
        size,
        sample_size: size,
        angle: 0,
        radius: None,
    }
}

#[derive(IntoElement)]
pub struct Cover {
    id: Option<CoverId>,
    size: Pixels,
    sample_size: Pixels,
    angle: u16,
    radius: Option<Pixels>,
}

impl Cover {
    /// An animated cover can cross a texture bucket on every beat. Pin the
    /// decoded image to its resting size while layout follows the animation.
    pub fn sample_at(mut self, size: Pixels) -> Self {
        self.sample_size = size;
        self
    }

    /// Other corners than the size suggests. Half the size gives a disc.
    pub fn round(mut self, radius: Pixels) -> Self {
        self.radius = Some(radius.min(self.size * 0.5));
        self
    }

    /// Turn clockwise around the centre, keeping the original square in layout.
    pub fn turned(mut self, degrees: f32) -> Self {
        self.angle = turn::angle(degrees);
        self
    }
}

#[derive(Default)]
struct CoverState {
    failed: bool,
    retried: Option<u64>,
    image: Option<Arc<RenderImage>>,
    /// Kept so that dropping the element cancels the query and the decode.
    _task: Option<Task<()>>,
}

impl RenderOnce for Cover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let radius = self.radius.unwrap_or_else(|| corner_radius(self.size));
        let mut base = div()
            .size(self.size)
            .rounded(radius)
            .bg(tokens.surface_raised)
            .relative()
            .overflow_hidden();
        let note = (self.size.as_f32() * 0.32).clamp(10.0, 32.0);
        base = base.child(
            div().size_full().flex().items_center().justify_center().child(
                Icon::new(IconName::MusicNote)
                    .with_size(gpui_kit::component::Size::Size(px(note)))
                    .text_color(tokens.ink_subtle),
            ),
        );
        let Some(id) = self.id else {
            return base.into_any_element();
        };

        let pixel_size = target_px(self.sample_size, window.scale_factor());
        let key = CacheKey { id, px: pixel_size };
        if self.angle != 0 {
            let Some(image) = turn::cover(key, self.size, radius, self.angle, window, cx) else {
                return base.into_any_element();
            };
            let side = px(image.size(0).width.0 as f32 / window.scale_factor());
            let offset = (self.size - side) * 0.5;
            return div()
                .relative()
                .size(self.size)
                .child(img(image).absolute().size(side).left(offset).top(offset))
                .into_any_element();
        }
        let cached = cache::get(cx, &key);
        let state = window.use_keyed_state::<CoverState>(cover_key(key, false), cx, |window, cx| {
            cx.on_release(|state: &mut CoverState, cx| cache::leave::<CacheKey>(state.image.take(), cx))
                .detach();
            if let Some(image) = &cached {
                CoverState {
                    image: Some(image.clone()),
                    ..Default::default()
                }
            } else if let Some(ui) = UiCx::shared(cx).cloned() {
                let task = load::start(key, ui, cx.svg_renderer(), false, window, cx);
                CoverState {
                    image: None,
                    _task: Some(task),
                    ..Default::default()
                }
            } else {
                CoverState::default()
            }
        });
        // The theme listener publishes the cover only after the provider
        // has returned real pixels. Retry a stale placeholder once per play.
        if cached.is_none()
            && state.read(cx).failed
            && crate::theme::backdrop_cover(cx) == Some(id)
            && let Some(ui) = UiCx::shared(cx).cloned()
        {
            let playback = ui.engine.slices().playback.borrow().clone();
            if playback.status == au_contracts::engine::PlayStatus::Playing
                && playback.track.as_ref().and_then(|t| t.cover) == Some(id)
                && state.read(cx).retried != Some(playback.play)
            {
                state.update(cx, |state, cx| {
                    state.failed = false;
                    state.retried = Some(playback.play);
                    state._task = Some(load::start(key, ui, cx.svg_renderer(), true, window, cx));
                });
            }
        }
        // A visible row can still hold its image after eviction from the shared cache.
        let image = cached.or_else(|| state.read(cx).image.clone());
        let target: f32 = if image.is_some() { 1.0 } else { 0.0 };
        let fade = cover_key(key, true);
        let shown = Category::Covers.spring(fade, target, Preset::Smooth, window, cx);
        if let Some(image) = image {
            let picture = img(image)
                .w(self.size)
                .h(self.size)
                .object_fit(ObjectFit::Cover)
                .rounded(radius)
                .absolute()
                .top_0()
                .left_0()
                .opacity(shown);
            base = base.child(picture);
        }
        base.into_any_element()
    }
}

fn corner_radius(size: Pixels) -> Pixels {
    if size <= px(64.0) {
        px(6.0)
    } else if size <= px(200.0) {
        px(8.0)
    } else {
        px(12.0)
    }
}

/// The query size: the display size times the scale factor, rounded up to a cover size the engine keeps.
fn target_px(size: Pixels, scale_factor: f32) -> u32 {
    let wanted = (size.as_f32() * scale_factor).ceil();
    for bucket in [64_u32, 128, 256, 512, 1024] {
        if bucket as f32 >= wanted {
            return bucket;
        }
    }
    1024
}

// A CoverId occupies all 64 bits. Packing the size into it used to alias different covers.
fn cover_key(key: CacheKey, fade: bool) -> ElementId {
    let mut bytes = [0; 20];
    bytes[..7].copy_from_slice(b"aucover");
    bytes[7] = u8::from(fade);
    bytes[8..16].copy_from_slice(&key.id.0.to_le_bytes());
    bytes[16..].copy_from_slice(&key.px.to_le_bytes());
    ElementId::OpaqueId(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_scale_uses_physical_cover_buckets() {
        assert_eq!(target_px(px(32.0), 2.0), 64);
        assert_eq!(target_px(px(32.5), 2.0), 128);
        assert_eq!(target_px(px(560.0), 2.0), 1024);
    }

    #[test]
    fn cover_state_preserves_the_entire_id_and_the_bucket() {
        let key = CacheKey {
            id: CoverId(17),
            px: 64,
        };
        let high = CacheKey {
            id: CoverId(17 + (1_i64 << 48)),
            ..key
        };
        assert_ne!(cover_key(key, false), cover_key(high, false));
        assert_ne!(cover_key(key, false), cover_key(CacheKey { px: 128, ..key }, false));
        assert_ne!(cover_key(key, false), cover_key(key, true));
    }
}
