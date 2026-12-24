//! The composition of each layout, the blurred backdrop and the empty state.

use std::sync::Arc;

use au_contracts::engine::{Bookmark, PlayStatus, PlaybackSlice};
use au_contracts::model::Track;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants, SliderState, button, empty_state};
use au_ui_kit::cover::cover;
use au_ui_kit::{IconName, Tokens, UiCx, t};
use gpui_kit::{
    AnyElement, AnyView, Context, Entity, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Pixels, Render, RenderImage, Styled as _, StyledImage as _, TestSupportExt as _, WeakEntity, Window, div, img, px,
};

use super::NowPlaying;
use super::layout::{Config, Hidden, Layout};
use super::metrics::{column_px, measure_title, song_reveal, title_px};
use crate::nerds;

/// Everything one picture of the page is made from, gathered while the player state is borrowed.
pub(super) struct Page {
    pub(super) tokens: Tokens,
    pub(super) ui: UiCx,
    pub(super) seek: Entity<SliderState>,
    pub(super) weak: WeakEntity<NowPlaying>,
    pub(super) track: Track,
    pub(super) slice: Arc<PlaybackSlice>,
    pub(super) position: u32,
    pub(super) bookmarks: Vec<Bookmark>,
    pub(super) config: Config,
    pub(super) slot: Option<AnyView>,
    pub(super) slide: f32,
    pub(super) alpha: f32,
    pub(super) line: String,
    pub(super) phone: bool,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) reduce_motion: bool,
    pub(super) animating: bool,
    pub(super) title_width: Pixels,
    pub(super) title_size: f32,
    pub(super) title_available: f32,
    pub(super) backdrop_image: Option<Arc<RenderImage>>,
}

impl Render for NowPlaying {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.observe_visibility(window, cx);
        let tokens = *Tokens::get(cx);
        let slice = self.ui.engine.slices().playback.borrow().clone();
        let now = self.ui.engine.mono_ms();
        let position = self.playhead.at(slice.as_ref(), now);
        self.sync_seek(slice.as_ref(), position, window, cx);
        self.schedule_tick(slice.as_ref(), position, now, window, cx);
        self.sync_bookmarks(slice.track.as_ref().map(|track| track.id), cx);
        self.sync_backdrop(cx);
        for old in std::mem::take(&mut self.backdrop.retired) {
            cx.drop_image(old, Some(&mut *window));
        }

        let Some(track) = slice.track.clone() else {
            return empty_page(&self.ui, &tokens);
        };

        let size = window.viewport_size();
        let width = f32::from(size.width);
        let height = f32::from(size.height);
        let phone = width < 720.0;
        let layout = self.config.layout;
        let slot = self.slot(layout, window, cx);
        let has_slot = slot.is_some();
        let title_size = title_px(layout, has_slot, phone);
        let title_available = column_px(layout, has_slot, phone, width);
        let title_width = measure_title(window, &track.title, title_size);
        let line = nerds::line(&nerds::Facts::of(&slice, &track, position));
        let reduce_motion = cx.reduce_motion();
        let animating = slice.status == PlayStatus::Playing;
        let (slide, alpha) = song_reveal(slice.play, window, cx);
        let page = Page {
            tokens,
            ui: self.ui.clone(),
            seek: self.seek.clone(),
            weak: cx.weak_entity(),
            track,
            slice,
            position,
            bookmarks: self.bookmarks.clone(),
            config: self.config.clone(),
            slot,
            slide,
            alpha,
            line,
            phone,
            width,
            height,
            reduce_motion,
            animating,
            title_width,
            title_size,
            title_available,
            backdrop_image: self.backdrop.image.clone(),
        };
        page.render()
    }
}

impl Page {
    pub(super) fn render(&self) -> AnyElement {
        let layout = self.config.layout;
        let pad = self.pad();
        let mut root = div()
            .id(layout.id())
            .test_support()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(self.tokens.background)
            .text_color(self.tokens.ink);

        if layout == Layout::Poster {
            root = root.child(self.backdrop_layer());
            if self.shows(Hidden::Cover) {
                let size = if self.phone { self.width } else { self.height };
                root = root.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .relative()
                                .flex_shrink_0()
                                .left(px(24.0 * self.slide))
                                .child(cover(self.track.cover, px(size))),
                        ),
                );
            }
            if self.backdrop_image.is_some() || self.shows(Hidden::Cover) {
                root = root.child(self.tint_layer());
            }
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .px(px(pad))
                    .py(px(pad))
                    .gap(px(16.0))
                    .child(self.top_bar())
                    .child(self.poster_body()),
            );
            return root.into_any_element();
        }

        let body = match layout {
            Layout::Focus => self.centered_column(self.cover_size()),
            Layout::Lyrics | Layout::Queue => match &self.slot {
                Some(slot) => self.split_body(slot.clone()),
                None => self.centered_column(self.cover_size()),
            },
            Layout::Stage => self.stage_body(),
            Layout::Poster => self.centered_column(self.cover_size()),
        };
        root = root.child(self.backdrop_layer());
        if self.backdrop_image.is_some() {
            root = root.child(self.tint_layer());
        }
        root.child(
            div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .px(px(pad))
                .py(px(pad))
                .gap(px(16.0))
                .child(self.top_bar())
                .child(div().flex_1().min_h_0().w_full().child(body)),
        )
        .into_any_element()
    }

    pub(super) fn pad(&self) -> f32 {
        if self.phone { 20.0 } else { 48.0 }
    }

    pub(super) fn column_width(&self) -> f32 {
        column_px(self.config.layout, self.slot.is_some(), self.phone, self.width)
    }

    pub(super) fn seek_width(&self) -> f32 {
        self.column_width()
    }

    pub(super) fn shows(&self, part: Hidden) -> bool {
        !self.config.hidden.contains(&part)
    }

    pub(super) fn shows_nerds(&self) -> bool {
        self.shows(Hidden::Nerds) && !self.line.is_empty()
    }


    fn cover_size(&self) -> f32 {
        let has_slot = self.slot.is_some();
        if self.phone {
            match self.config.layout {
                Layout::Lyrics | Layout::Queue if has_slot => 280.0,
                Layout::Stage if has_slot => 220.0,
                _ => (self.width - 40.0).min(420.0),
            }
        } else {
            match self.config.layout {
                Layout::Lyrics | Layout::Queue if has_slot => 360.0,
                Layout::Stage if has_slot => 240.0,
                Layout::Lyrics | Layout::Queue | Layout::Stage => 380.0,
                _ => 360.0,
            }
        }
    }

    fn centered_column(&self, cover_size: f32) -> AnyElement {
        let mut column = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(16.0));
        if self.shows(Hidden::Cover) {
            column = column.child(self.cover_element(cover_size));
        }
        if let Some(meta) = self.meta(true) {
            column = column.child(meta);
        }
        if self.shows(Hidden::Seek) {
            column = column.child(self.seek_row());
        }
        if self.shows(Hidden::Transport) {
            column = column.child(self.transport());
        }
        if self.shows_nerds() {
            column = column.child(self.nerd_line(true));
        }
        column.into_any_element()
    }

    fn cover_element(&self, size: f32) -> AnyElement {
        div()
            .relative()
            .flex_shrink_0()
            .left(px(24.0 * self.slide))
            .child(cover(self.track.cover, px(size)))
            .into_any_element()
    }

    fn split_body(&self, slot: AnyView) -> AnyElement {
        if self.phone {
            let mut column = div().size_full().flex().flex_col().items_center().gap(px(12.0));
            if self.shows(Hidden::Cover) {
                column = column.child(self.cover_element(self.cover_size()));
            }
            if let Some(meta) = self.meta(true) {
                column = column.child(meta);
            }
            if self.shows(Hidden::Seek) {
                column = column.child(self.seek_row());
            }
            if self.shows(Hidden::Transport) {
                column = column.child(self.transport());
            }
            if self.shows_nerds() {
                column = column.child(self.nerd_line(true));
            }
            return column
                .child(div().w_full().flex_1().min_h(px(96.0)).min_w_0().child(slot))
                .into_any_element();
        }
        let mut left = div()
            .w(px(360.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(16.0));
        if self.shows(Hidden::Cover) {
            left = left.child(self.cover_element(self.cover_size()));
        }
        if let Some(meta) = self.meta(false) {
            left = left.child(meta);
        }
        if self.shows(Hidden::Seek) {
            left = left.child(self.seek_row());
        }
        if self.shows(Hidden::Transport) {
            left = left.child(self.transport());
        }
        if self.shows_nerds() {
            left = left.child(self.nerd_line(false));
        }
        div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(40.0))
            .child(left)
            .child(div().flex_1().min_w_0().min_h_0().child(slot))
            .into_any_element()
    }

    fn stage_body(&self) -> AnyElement {
        let mut root = div().relative().size_full();
        if let Some(slot) = &self.slot {
            root = root.child(div().absolute().inset_0().child(slot.clone()));
        }
        root.child(self.centered_column(self.cover_size()))
            .into_any_element()
    }

    fn poster_body(&self) -> AnyElement {
        let mut column = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .justify_end()
            .items_start()
            .gap(px(16.0));
        if let Some(meta) = self.meta(false) {
            column = column.child(meta);
        }
        if self.shows(Hidden::Seek) {
            column = column.child(self.seek_row());
        }
        if self.shows(Hidden::Transport) {
            column = column.child(self.transport());
        }
        if self.shows_nerds() {
            column = column.child(self.nerd_line(false));
        }
        column.into_any_element()
    }

    fn backdrop_layer(&self) -> AnyElement {
        let mut layer = div().absolute().inset_0();
        if let Some(image) = &self.backdrop_image {
            layer = layer.child(img(image.clone()).size_full().object_fit(ObjectFit::Cover));
        }
        layer.into_any_element()
    }

    fn tint_layer(&self) -> AnyElement {
        let wash = if self.tokens.background.l < 0.5 {
            0.35
        } else {
            0.72
        };
        div()
            .absolute()
            .inset_0()
            .bg(self.tokens.scrim)
            .child(div().absolute().inset_0().bg(self.tokens.background.opacity(wash)))
            .into_any_element()
    }
}

fn empty_page(ui: &UiCx, tokens: &Tokens) -> AnyElement {
    let nav = ui.nav.clone();
    let library = button("now-playing-library", t!("now_playing.open-library"))
        .primary()
        .icon(IconName::MusicLibrary2)
        .on_click(move |_, _, cx| {
            nav.go(
                Route {
                    kind: RouteKind::Tracks,
                    id: None,
                    text: None,
                },
                cx,
            );
        });
    div()
        .id("now-playing-empty")
        .test_support()
        .size_full()
        .bg(tokens.background)
        .text_color(tokens.ink)
        .child(
            empty_state(
                IconName::MusicNote,
                t!("now_playing.empty-title"),
                t!("now_playing.empty-help"),
            )
            .action(library),
        )
        .into_any_element()
}
