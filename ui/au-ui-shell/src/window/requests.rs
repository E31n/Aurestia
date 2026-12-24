//! Things only a screen can do, one request after another.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::engine::{EngineApi, UiRequest};
use au_contracts::platform::Private;
use au_ui_kit::{Registry, t};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{AsyncWindowContext, Context, Task, WeakEntity, Window};
use tokio::sync::oneshot;

use super::shell::Shell;

pub(super) fn run(engine: Arc<dyn EngineApi>, window: &mut Window, cx: &mut Context<Shell>) -> Task<()> {
    cx.spawn_in(window, async move |shell, cx| {
        loop {
            let request = engine.next_request().await;
            let alive = match request {
                UiRequest::Open { route } => shell
                    .update_in(cx, |shell, _window, cx| shell.ui.nav.go(route, cx))
                    .is_ok(),
                UiRequest::Command { id, grants } => shell
                    .update_in(cx, |shell, window, cx| {
                        let outcome = Registry::run(&id, grants.as_deref(), &shell.ui, cx);
                        if let Err(refused) = outcome {
                            shell.refuse(refused, window, cx);
                        }
                    })
                    .is_ok(),
                UiRequest::Browse { url, ask } => browse(&shell, url, ask, cx).await,
                UiRequest::Raise => shell
                    .update_in(cx, |_, window, _| window.activate_window())
                    .is_ok(),
                _ => true,
            };
            if !alive {
                break;
            }
        }
    })
}

async fn browse(shell: &WeakEntity<Shell>, url: Private, ask: bool, cx: &mut AsyncWindowContext) -> bool {
    if !ask {
        return cx.update(|_, cx| cx.open_url(url.expose())).is_ok();
    }
    let (sender, answer) = oneshot::channel();
    let shown = shell.update_in(cx, |_, window, cx| {
        ask_browse(url.expose().to_owned(), sender, window, cx);
    });
    if shown.is_err() {
        return false;
    }
    if answer.await.unwrap_or(false) {
        cx.update(|_, cx| cx.open_url(url.expose())).is_ok()
    } else {
        true
    }
}

fn ask_browse(url: String, sender: oneshot::Sender<bool>, window: &mut Window, cx: &mut Context<Shell>) {
    let answer = Rc::new(RefCell::new(Some(sender)));
    window.open_alert_dialog(cx, move |alert, _, _| {
        let ok = Rc::clone(&answer);
        let cancel = Rc::clone(&answer);
        let close = Rc::clone(&answer);
        alert
            .title(t!("shell.browse-title"))
            .description(format!("{url}\n{}", t!("shell.browse-help")))
            .confirm()
            .ok_text(t!("shell.browse-open"))
            .cancel_text(t!("shell.browse-cancel"))
            .on_ok(move |_, _, _| {
                reply(&ok, true);
                true
            })
            .on_cancel(move |_, _, _| {
                reply(&cancel, false);
                true
            })
            .on_close(move |_, _, _| reply(&close, false))
    });
}

fn reply(answer: &Rc<RefCell<Option<oneshot::Sender<bool>>>>, open: bool) {
    let sender = answer.borrow_mut().take();
    if let Some(sender) = sender {
        let _ = sender.send(open);
    }
}
