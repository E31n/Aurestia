//! Desktop-only release checks. No filesystem changes to the player until its engine has shut down.
mod install;
mod source;

use au_contracts::engine::SettingsSlice;
use au_engine::compose::desktop::Desktop;
use au_ui_shell::settings::updates::{AUTO, PRIVATE, Status, Updates};
use gpui_kit::App;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{mpsc, watch};

type Report = watch::Sender<Arc<Status>>;
#[derive(Default, Clone)]
pub struct Pending {
    stage: Arc<Mutex<Option<install::Staged>>>,
    restart: Arc<AtomicBool>,
}

impl Pending {
    pub fn start(&self, app: &Desktop, cx: &mut App) {
        let (report, status) = watch::channel(Arc::new(Status::Managed));
        let (check, commands) = mpsc::channel(1);
        cx.set_global(Updates {
            status,
            check,
            restart: self.restart.clone(),
        });
        let Some(platform) = install::platform() else { return };
        if !install::supported() {
            return;
        }
        let settings = app.engine.slices().settings.clone();
        let pending = self.clone();
        app.runtime()
            .spawn(
                "release checks",
                Box::pin(async move {
                    pending.run(platform, settings, commands, report).await;
                }),
            )
            .detach();
    }

    async fn run(
        &self,
        platform: &'static str,
        mut settings: watch::Receiver<Arc<SettingsSlice>>,
        mut commands: mpsc::Receiver<()>,
        report: Report,
    ) {
        let mut delay = Duration::from_secs(5);
        report.send_replace(Arc::new(Status::Idle));
        loop {
            let prefs = Prefs::from(settings.borrow_and_update().as_ref());
            let change = settings.wait_for(|s| Prefs::from(s.as_ref()) != prefs);
            tokio::pin!(change);
            {
                tokio::select! {
                    biased;
                    result=&mut change=>{if result.is_err(){break;} self.clear(&report); delay=Duration::from_secs(1);continue;},
                    next=commands.recv()=>{if next.is_none(){break;}},
                    _=tokio::time::sleep(delay),if prefs.auto && !prefs.offline=>{},
                }
            }

            if prefs.offline {
                continue;
            }
            report.send_replace(Arc::new(Status::Checking));
            let check = tokio::time::timeout(
                Duration::from_secs(600),
                source::fetch(platform, prefs.private, &report),
            );
            let result = tokio::select! {
                biased;
                value=&mut change=>{if value.is_err(){break;} self.clear(&report); delay=Duration::from_secs(1);continue;},
                value=check=>value.unwrap_or(Err(Status::Unavailable)),
            };
            let status = match result {
                Ok(staged) => {
                    let version = staged.version.clone();
                    if let Ok(mut slot) = self.stage.lock() {
                        *slot = Some(staged);
                    }
                    Status::Ready(version)
                }
                Err(status) => status,
            };
            let ready = matches!(status, Status::Ready(_));
            report.send_replace(Arc::new(status));
            if ready {
                if change.await.is_err() {
                    break;
                }
                self.clear(&report);
                delay = Duration::from_secs(1);
            } else {
                delay = Duration::from_secs(6 * 3600);
            }
        }
    }

    fn clear(&self, report: &Report) {
        if let Ok(mut slot) = self.stage.lock() {
            *slot = None;
        }
        report.send_replace(Arc::new(Status::Idle));
    }

    /// `again` starts the app once more even when there is nothing to update.
    pub fn finish(self, args: Vec<std::ffi::OsString>, again: bool) {
        let stage = self.stage.lock().ok().and_then(|mut slot| slot.take());
        if let Some(stage) = stage {
            let restart = again || self.restart.load(Ordering::Acquire);
            match stage.apply(restart, args.clone()) {
                Ok(()) => return,
                Err(err) => tracing::warn!(%err,"could not update Aurestia"),
            }
        }
        if again
            && let Err(err) = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(args).spawn())
        {
            tracing::warn!(%err, "could not start Aurestia again");
        }
    }
}

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
struct Prefs {
    auto: bool,
    private: bool,
    offline: bool,
}
impl From<&SettingsSlice> for Prefs {
    fn from(s: &SettingsSlice) -> Self {
        Self {
            auto: s.ui(AUTO).unwrap_or(true),
            private: s.ui(PRIVATE).unwrap_or(false),
            offline: s.privacy_offline_only(),
        }
    }
}
