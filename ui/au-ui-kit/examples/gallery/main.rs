//! Every control in every state, in a window: `cargo run -p au-ui-kit --example gallery`.

mod view;

use std::collections::BTreeMap;

use au_contracts::engine::{Notice, NoticeLevel};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::controls::{button, sheet, toast};
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Tokens, UiCx, set_theme};
use gpui_kit::component::h_flex;
use gpui_kit::{
    App, AppContext, Bounds, ClickEvent, Context, Entity, IntoElement, ParentElement, Render, Styled, TaskExt,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div,
};

use self::view::Gallery;

struct Stage {
    ui: UiCx,
    gallery: Entity<Gallery>,
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = |id: &'static str, label: &'static str, mode| {
            button(id, label).on_click(move |_, _, cx| {
                // With the motion that the pictures of the tests go without.
                set_theme(
                    &au_contracts::engine::ThemeSlice {
                        reduce_motion: false,
                        ..theme(mode)
                    },
                    cx,
                );
            })
        };
        let slide = cx.listener(|stage, _: &ClickEvent, _, cx| {
            stage.gallery.update(cx, |gallery, cx| {
                gallery.open = !gallery.open;
                cx.notify();
            });
        });
        let notice = cx.listener(|stage, _: &ClickEvent, window, cx| {
            let notice = Notice {
                level: NoticeLevel::Success,
                key: "kit.not-here-title".into(),
                args: BTreeMap::new(),
                action: None,
            };
            toast(&notice, &stage.ui, window, cx);
        });
        let bar = h_flex()
            .gap_2()
            .p_3()
            .child(look("light", "Light", ThemeMode::Light))
            .child(look("dark", "Dark", ThemeMode::Dark))
            .child(look("black", "Black", ThemeMode::Amoled))
            .child(button("slide", "Slide the right part").on_click(slide))
            .child(button("sheet", "Open a sheet").on_click(|_, window, cx| {
                sheet("A sheet", window, cx, |sheet, _, _| sheet.child("Escape closes it."));
            }))
            .child(button("notice", "Show a notice").on_click(notice));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(Tokens::get(cx).background)
            .child(bar)
            .child(div().flex_1().min_h_0().child(self.gallery.clone()))
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx: &mut App| {
            au_ui_kit::init(cx);
            let ui = UiCx {
                engine: FakeEngine::new(),
                nav: Nav::new(
                    Route {
                        kind: RouteKind::Home,
                        id: None,
                        text: None,
                    },
                    cx,
                ),
            };
            ui.share(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, DESKTOP, cx))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Aurestia controls".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let gallery = Gallery::new(window, cx);
                cx.new(|_| Stage { ui, gallery })
            })
            .detach_and_log_err(cx);
        });
}
