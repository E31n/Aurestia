//! App shell and player bar, on its own.

use au_contracts::audio::Span;
use au_contracts::engine::{PlayStatus, PlaybackSlice};
use au_contracts::ids::{ArtistId, TrackId};
use au_contracts::model::{ArtistRef, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_testkit::FakeEngine;
use au_ui_kit::{Nav, Registry, Tokens, UiCx, home};
use au_ui_shell::window::Shell;
use gpui_kit::assets::AllAssets;
use gpui_kit::{
    AnyView, App, AppContext, Context, FontWeight, IntoElement, ParentElement, Render, Styled, TaskExt, Window, div, px,
    text,
};

struct Sample {
    kind: RouteKind,
}

impl Render for Sample {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let title = match self.kind {
            RouteKind::Home => "Lobby",
            RouteKind::Tracks => "Songs",
            _ => "Aurestia",
        };
        div()
            .size_full()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .p_6()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(px(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(title)),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(tokens.ink_muted)
                    .child(text!("The frame around every page.")),
            )
    }
}

fn page(route: Route, _: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| Sample { kind: route.kind }).into()
}

fn demo_track() -> Track {
    Track {
        id: TrackId(1),
        title: "Morning Rain".into(),
        artists: vec![ArtistRef {
            id: ArtistId(1),
            name: "Aurestia".into(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 214_000,
        cover: None,
        versions: Vec::new(),
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(AllAssets)
        .run(|cx: &mut App| {
            au_ui_kit::init(cx);
            let engine = FakeEngine::new();
            engine.set_playback(PlaybackSlice {
                status: PlayStatus::Paused,
                play: 1,
                track: Some(demo_track()),
                position_ms: 48_000,
                duration_ms: 214_000,
                buffered: vec![Span {
                    start_ms: 0,
                    end_ms: 120_000,
                }],
                ..PlaybackSlice::default()
            });
            let ui = UiCx {
                engine,
                nav: Nav::new(home(), cx),
            };
            ui.share(cx);
            let mut reg = Registry::default();
            reg.view(RouteKind::Home, page);
            reg.view(RouteKind::Tracks, page);
            au_ui_shell::register(&mut reg);
            let options = Shell::window_options(&ui, cx);
            gpui_kit::open_window(options, cx, move |_, cx| cx.new(|_| Shell::new(ui, reg)))
                .detach_and_log_err(cx);
        });
}
