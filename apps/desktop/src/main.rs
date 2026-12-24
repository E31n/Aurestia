//! Aurestia for Windows, Linux and macOS.

use gpui_kit::{prelude::*, *};

struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

fn main() {
    application().run(|cx: &mut App| {
        init(cx);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Aurestia".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        open_window(options, cx, |_, cx| cx.new(|_| Empty)).detach_and_log_err(cx);
    });
}
