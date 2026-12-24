# Writing a screen

The screens are written with GPUI 0.3 through `gpui-kit` 1.1, and with `au-ui-kit`, which holds what they share. Its source in `~/.cargo/registry/src/*/gpui-kit-1.1.0`, `gpui-component-1.1.0` and `gpui-base-1.1.0` is the reference. `cargo run -p au-ui-kit --example gallery` shows every control in every state, and its [view](au-ui-kit/examples/gallery/view.rs) is a good first thing to read.

## A new screen

Each module has its folder and an empty `register`. Fill only that folder.

```rust
//! The queue.

use au_contracts::nav::RouteKind;
use au_ui_kit::{Registry, Tokens, UiCx, follow, t};
use gpui_kit::{App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div};

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Queue, |_route, ui, _window, cx| Queue::new(ui, cx).into());
}

struct Queue { ui: UiCx }

impl Queue {
    fn new(ui: UiCx, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            // Draw again when the queue changes. `render` reads the newest one itself.
            follow(&ui.engine.slices().queue, cx, |_: &mut Self, _, _| {});
            Self { ui }
        })
    }
}

impl Render for Queue {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let queue = self.ui.engine.slices().queue.borrow().clone();
        div().size_full().text_color(Tokens::get(cx).ink).child(/* … */)
    }
}
```

- **Colours** only from `Tokens::get(cx)`, asked for each time the view draws. Nothing else is needed for a new theme.
- **Texts** only through `t!("queue.empty")`, from `i18n/en/queue.ftl` of the same crate. One file per module.
- **To the engine** with `ui.engine.dispatch(Intent::…)`. It never answers. What it did comes back in a slice.
- **To another page** with `ui.nav.go(route, cx)`. Things that belong to a visit, like where a list is scrolled to, come from `ui.nav.keep("list", cx)` and are there again on the way back.
- **Motion** only with `motion::spring(id, target, Preset::…, window, cx)`. It respects "less motion" by itself.
- **Covers and pictures** with `picture(path)`.
- **Seek bars** show the time of a `Playhead`, else the time jumps back after a seek.

## What to know about GPUI

- **Plain text is invisible to a screen reader.** The name of a control covers the text in it. Text that stands alone has to be `text!(…)` or a `Label`.
- **Ids are unique within their parent.** Two equal ones panic in a debug build as soon as a screen reader is there, and are left out in a release build. `text!` takes its id from its place in the source, so in a loop or in a function that is used twice it needs an element with its own id around it.
- **A slider belongs to its `SliderState`.** The same state in two sliders gives the same id twice.
- **State lives in entities.** What is made in `render` is gone after the frame. Keep a `SliderState`, an `InputState` or a `ScrollHandle` in the view, and the `Subscription` to it as well: dropping it ends it.
- **A family of letters that is not installed panics.** Use the family that is there. Ours comes with the kit and is set for everything.
- **Sheets, dialogs, menus and notices** are drawn by the root of the window. `gpui_kit::open_window` adds it. A test that opens a window by itself wraps its view in `Root::new(view, window, cx)`.
- **Icons** are `IconName` of the kit, which is all of Lucide. The app registers `gpui_kit::assets::AllAssets`. In the browser they are fetched from our own server.
- **In the browser** futures need not be `Send`, except in an `Asset`. There, wait for the engine in `cx.spawn` and hand over the result.

## Tests

`#[gpui_kit::test]` with `au_testkit::FakeEngine`: push a slice, look at what is shown, act, look at `engine.intents()`. [tests/kit.rs](au-ui-kit/tests/kit.rs) has an example of each of these.

- Import GPUI's names one by one. `gpui_kit::*` also brings a `test` that hides Rust's own.
- The file begins with `#![cfg(test)]`, so that helpers may use `expect` too, and `#![cfg(not(target_family = "wasm"))]`, because there is no test harness for the browser.
- **Time stands still.** `cx.executor().advance_clock(…)` moves it, and then a frame has to be drawn.
- **Keys:** `window.press("enter", cx)` from `gpui_kit::test::TestWindowExt`. A button answers when the key goes up, and `simulate_keystrokes` only presses it.
- **What a screen reader finds:** `cx.simulate_accessibility_activation()`, a frame, then `window.debug_a11y_tree_json()`.
- **Pictures:** `testing::shot("queue-dark", DESKTOP, ThemeMode::Dark, |window, cx| …)`. `UPDATE_SHOTS=1` keeps what the test draws. Look at the picture before you commit it. After a failure, `<name>.new.png` and `<name>.diff.png` lie next to it. They hold Latin, Greek and Cyrillic letters so far.
