//! Aurestia for Windows, Linux and macOS.

#![cfg_attr(all(windows, not(debug_assertions), not(test)), windows_subsystem = "windows")]

#[cfg(test)]
mod cold_start;
mod logs;
mod options;
mod update;
mod window;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::Runtime;
use au_engine::compose::desktop::{Desktop, desktop, install_crypto_provider};
use au_platform::alert;
use au_platform::media_controls::ShellEvent;
use au_platform::runtime::TokioRuntime;
use au_platform::tray;
use au_ui_home::customise::{is_lobby, open_lobby};
use au_ui_kit::Assets;
use au_ui_shell::window::window_options;
use gpui_kit::{AnyWindowHandle, App, AsyncApp, QuitMode, application, open_window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tokio::sync::{mpsc, oneshot, watch};

use self::options::Options;

enum Request {
    Open(Vec<PathBuf>),
    System(ShellEvent),
    Closed,
}

fn main() -> Result<(), CoreError> {
    let started = Instant::now();
    let mut options = Options::parse(std::env::args_os().skip(1))?;
    let (send, receive) = mpsc::unbounded_channel();
    let forward = send.clone();
    let started_as = options.start("aurestia-desktop", move |files| {
        // An empty file list still raises the window, including from the tray.
        let _ = forward.send(Request::Open(files));
    });
    let Some((instance, profile)) = started_as.inspect_err(|error| {
        // Nobody sees the terminal of a desktop app, and there is no window yet.
        if error.code != ErrorCode::InvalidInput {
            alert::show(&error.message);
        }
    })?
    else {
        return Ok(());
    };
    let paths = profile.paths.clone();
    install_crypto_provider();
    if !options.files.is_empty() {
        let _ = send.send(Request::Open(std::mem::take(&mut options.files)));
    }

    // Keep the runtime alive on its owning thread until the last session write has finished.
    let rt = TokioRuntime::new()?;
    let worker = rt.clone();
    let (ready, opening) = oneshot::channel();
    let (stop, mut closing) = watch::channel(false);
    let (done, saved) = watch::channel(false);
    let raise = send.clone();
    let lifetime = run_on(rt.as_ref(), async move {
        logs::init(worker.as_ref(), &paths.logs, options.level);
        let mut app = desktop(paths, worker).await?;
        app.engine = tray::listening(app.engine, move || {
            let _ = raise.send(Request::System(ShellEvent::Raise));
        });
        let app = Arc::new(app);
        if ready.send(app.clone()).is_ok() {
            let _ = closing.wait_for(|stop| *stop).await;
        }
        app.shutdown().await;
        done.send_replace(true);
        Ok::<_, CoreError>(())
    });

    let quit = stop.clone();
    let pending = update::Pending::default();
    let updater = pending.clone();
    let again = Rc::new(Cell::new(false));
    let restart = again.clone();
    application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            shutdown_hooks(cx, quit, saved);
            cx.spawn(async move |cx| {
                let Ok(app) = opening.await else {
                    cx.update(|cx| cx.quit());
                    return;
                };
                let opening = cx.update(|cx| {
                    let ui = window::init(app.clone(), cx);
                    updater.start(&app, cx);
                    window::location(profile, restart, cx);
                    let owner = app.clone();
                    open_window(window_options(&ui, cx), cx, move |window, cx| {
                        window::content(ui, owner, window, cx)
                    })
                });
                let Ok((handle, _)) = opening.await else {
                    tracing::error!("cannot open the desktop window");
                    cx.update(|cx| cx.quit());
                    return;
                };
                // GPUI has drawn and cleared the first scene before resolving the window task.
                first_frame(started);
                requests(handle, app, send, receive, cx).await;
            })
            .detach();
        });

    // GPUI gives OS quit observers only 200 ms. The engine owns its own two-second deadline.
    stop.send_replace(true);
    lifetime
        .blocking_recv()
        .map_err(|_| CoreError::new(ErrorCode::Internal, "desktop task stopped"))??;
    drop(instance);
    pending.finish(options.restart_args(), again.get());
    Ok(())
}

fn shutdown_hooks(cx: &App, stop: watch::Sender<bool>, saved: watch::Receiver<bool>) {
    let exiting = stop.clone();
    let finished = saved.clone();
    cx.on_window_closed(move |cx, _| {
        if cx.windows().is_empty() && !exiting.send_replace(true) {
            let mut finished = finished.clone();
            cx.spawn(async move |cx| {
                let _ = finished.wait_for(|done| *done).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
    })
    .detach();
    cx.on_app_quit(move |_| {
        stop.send_replace(true);
        let mut saved = saved.clone();
        async move {
            let _ = saved.wait_for(|done| *done).await;
        }
    })
    .detach();
}

async fn requests(
    handle: AnyWindowHandle,
    app: Arc<Desktop>,
    send: mpsc::UnboundedSender<Request>,
    mut receive: mpsc::UnboundedReceiver<Request>,
    cx: &mut AsyncApp,
) {
    let closed = send.clone();
    let _close = cx.update(|cx| {
        cx.on_window_closed(move |cx, id| {
            if id == handle.window_id() {
                if !cx.windows().is_empty() {
                    cx.quit(); // A floating player must not outlive the main window.
                }
                let _ = closed.send(Request::Closed);
            }
        })
    });
    // The task owns the extras until this request loop exits. Neither file opens nor media keys
    // need to wait for the system tray to become available.
    let host = app.clone();
    let _extras = cx.spawn(async move |cx| window::extras(handle, &host, cx).await);
    // The native player waits for its own thread to attach. Only the Win32 handle is needed there.
    let Ok(owner) = handle.update(cx, |_, window, _| {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(owner) => Some(owner),
            _ => None,
        }
    }) else {
        return;
    };
    let player = app.clone();
    let controls = run_on(app.runtime().as_ref(), async move {
        player.media_controls(owner.map(RawWindowHandle::Win32))
    })
    .await;
    let _controls = match controls {
        Ok(Ok(controls)) => {
            controls.on_shell_event(move |event| {
                let _ = send.send(Request::System(event));
            });
            Some(controls)
        }
        _ => {
            tracing::warn!("system media controls are unavailable");
            None
        }
    };
    while let Some(request) = receive.recv().await {
        if matches!(request, Request::Closed) {
            break;
        }
        if matches!(request, Request::System(ShellEvent::Quit)) {
            cx.update(|cx| cx.quit());
            break;
        }
        if handle
            .update(cx, |_, window, cx| {
                tray::visible(window, true);
                cx.activate(true);
                window.activate_window();
            })
            .is_err()
        {
            break;
        }
        if let Request::Open(paths) = request
            && !paths.is_empty()
        {
            let (lobbies, paths): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| is_lobby(path));
            if let Some(lobby) = lobbies.into_iter().next() {
                cx.update(|cx| open_lobby(lobby, cx));
            }
            if paths.is_empty() {
                continue;
            }
            let player = app.clone();
            app.runtime()
                .spawn("open files", Box::pin(async move { player.open_files(paths).await }))
                .detach();
        }
    }
}

fn first_frame(started: Instant) -> Duration {
    let elapsed = started.elapsed();
    tracing::info!(elapsed_ms = elapsed.as_millis() as u64, "first desktop frame painted");
    elapsed
}

/// Only a channel crosses into GPUI. Even construction of runtime timers happens on a worker.
fn run_on<T: Send + 'static>(
    rt: &dyn Runtime,
    future: impl Future<Output = T> + Send + 'static,
) -> oneshot::Receiver<T> {
    let (send, receive) = oneshot::channel();
    rt.spawn(
        "desktop",
        Box::pin(async move {
            let _ = send.send(future.await);
        }),
    )
    .detach();
    receive
}
