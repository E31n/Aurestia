//! Portable settings and sources use the engine API. Only the desktop host can copy the database.

use std::io::ErrorKind;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::engine::{EngineApi, Intent, Query, QueryResult, SettingsIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::nav::Route;
use au_contracts::platform::Private;
use au_contracts::rt::BoxFut;
use au_ui_kit::controls::{ButtonVariants as _, Disableable as _, button};
use au_ui_kit::{Tokens, UiCx, t, type_size};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyView, App, AppContext as _, AsyncApp, Context, Div, Global, IntoElement, ParentElement as _, PathPromptOptions,
    Render, SharedString, Styled as _, Window, div, px, text, uniform_list,
};

mod files;

type CopyDatabase = dyn Fn(PathBuf) -> BoxFut<'static, Result<(), CoreError>>;

struct Database(Rc<CopyDatabase>);
impl Global for Database {}

pub fn init(copy: impl Fn(PathBuf) -> BoxFut<'static, Result<(), CoreError>> + 'static, cx: &mut App) {
    cx.set_global(Database(Rc::new(copy)));
}

pub(super) fn database_available(cx: &App) -> bool {
    cx.try_global::<Database>().is_some()
}

pub(super) fn database(_: Route, _: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    let copy = cx.global::<Database>().0.clone();
    cx.new(|_| Backup {
        kind: Kind::Database(copy),
        state: State::Idle,
    })
    .into()
}

pub(super) fn preferences(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| Backup {
        kind: Kind::Preferences(ui.engine),
        state: State::Idle,
    })
    .into()
}

#[derive(Clone)]
enum Kind {
    Preferences(Arc<dyn EngineApi>),
    Database(Rc<CopyDatabase>),
}

struct Backup {
    kind: Kind,
    state: State,
}

enum State {
    Idle,
    Busy,
    Saved(SharedString),
    Failed(SharedString),
    Review {
        data: Private,
        settings: u32,
        sources: Vec<String>,
        skipped: u32,
    },
}

impl Kind {
    async fn save(self, cx: &mut AsyncApp) -> State {
        let suggested = match &self {
            Self::Preferences(_) => "aurestia-settings.json",
            Self::Database(_) => "aurestia-database.sqlite",
        };
        let directory = cx
            .background_executor()
            .spawn(async { std::env::home_dir().unwrap_or_else(|| PathBuf::from(".")) })
            .await;
        let picker = cx.update(|cx| cx.prompt_for_new_path(&directory, Some(suggested)));
        let path = match picker.await {
            Ok(Ok(Some(path))) => path,
            Ok(Ok(None)) => return State::Idle,
            _ => return State::Failed(t!("settings.backup-picker-error")),
        };
        match self {
            Self::Database(copy) => match copy(path).await {
                Ok(()) => State::Saved(t!("settings.database-saved")),
                Err(error) if error.code == ErrorCode::Cancelled => State::Idle,
                Err(error) if error.code == ErrorCode::Conflict => State::Failed(t!("settings.backup-exists")),
                Err(_) => State::Failed(t!("settings.database-error")),
            },
            Self::Preferences(engine) => {
                let data = match engine.query(Query::ExportPreferences).await {
                    Ok(QueryResult::PreferencesBackup(data)) => data,
                    Err(error) if error.code == ErrorCode::Cancelled => return State::Idle,
                    _ => return State::Failed(t!("settings.backup-export-error")),
                };
                let write = cx
                    .background_executor()
                    .spawn(async move { files::write(&path, &data) });
                match write.await {
                    Ok(()) => State::Saved(t!("settings.backup-saved")),
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                        State::Failed(t!("settings.backup-exists"))
                    }
                    Err(error) if error.kind() == ErrorKind::InvalidData => {
                        State::Failed(t!("settings.backup-too-large"))
                    }
                    Err(_) => State::Failed(t!("settings.backup-write-error")),
                }
            }
        }
    }
}

impl Backup {
    fn set(&mut self, state: State, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let kind = self.kind.clone();
        self.set(State::Busy, cx);
        cx.spawn(async move |view, cx| {
            let state = kind.save(cx).await;
            let _ = view.update(cx, |view, cx| view.set(state, cx));
        })
        .detach();
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        let Kind::Preferences(engine) = &self.kind else {
            return;
        };
        let engine = engine.clone();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("settings.backup-open")),
        });
        self.set(State::Busy, cx);
        cx.spawn(async move |view, cx| {
            let state = match picker.await {
                Ok(Ok(Some(paths))) if paths.len() == 1 => {
                    let read = cx.background_executor().spawn(async move { files::read(&paths[0]) });
                    match read.await {
                        Ok(data) => Self::preview(engine, data).await,
                        Err(error) if error.kind() == ErrorKind::InvalidData => {
                            State::Failed(t!("settings.backup-invalid"))
                        }
                        Err(_) => State::Failed(t!("settings.backup-read-error")),
                    }
                }
                Ok(Ok(None)) => State::Idle,
                _ => State::Failed(t!("settings.backup-picker-error")),
            };
            let _ = view.update(cx, |view, cx| view.set(state, cx));
        })
        .detach();
    }

    async fn preview(engine: Arc<dyn EngineApi>, data: Private) -> State {
        match engine.query(Query::PreviewRestore { data: data.clone() }).await {
            Ok(QueryResult::RestorePreview(preview)) => State::Review {
                data,
                settings: preview.settings,
                sources: preview.sources,
                skipped: preview.skipped,
            },
            Err(error) if error.code == ErrorCode::Cancelled => State::Idle,
            _ => State::Failed(t!("settings.backup-invalid")),
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        // Consume the reviewed bytes exactly once. The selected file may have changed since preview.
        let Kind::Preferences(engine) = &self.kind else {
            return;
        };
        if let State::Review { data, .. } = std::mem::replace(&mut self.state, State::Idle) {
            engine.dispatch(Intent::Settings(SettingsIntent::RestorePreferences { data }));
            cx.notify();
        }
    }

    fn review(&self, settings: u32, count: usize, skipped: u32, cx: &mut Context<Self>) -> Div {
        let tokens = *Tokens::get(cx);
        let mut body = v_flex()
            .w_full()
            .gap_2()
            .rounded_lg()
            .p_3()
            .bg(tokens.surface_raised)
            .child(text!(t!(
                "settings.backup-review",
                settings = settings,
                sources = count.to_string(),
                skipped = skipped
            )));
        if count > 0 {
            let list = uniform_list(
                "backup-new-sources",
                count,
                cx.processor(|view, range: Range<usize>, _, _| {
                    let State::Review { sources, .. } = &view.state else {
                        return Vec::new();
                    };
                    sources[range]
                        .iter()
                        .map(|name| div().h(px(24.)).truncate().child(text!(name.clone())))
                        .collect()
                }),
            )
            .w_full()
            .h(px(24. * count.min(6) as f32));
            body = body.child(list).child(text!(t!("settings.backup-disabled")));
        }
        if settings > 0 {
            body = body.child(text!(t!("settings.backup-overwrite")));
        }
        let mut actions = h_flex().flex_wrap().gap_2().child(
            button("backup-cancel", t!("settings.backup-cancel"))
                .on_click(cx.listener(|view, _, _, cx| view.set(State::Idle, cx))),
        );
        if settings > 0 || count > 0 {
            actions = actions.child(
                button("backup-confirm", t!("settings.backup-confirm"))
                    .primary()
                    .on_click(cx.listener(|view, _, _, cx| view.confirm(cx))),
            );
        } else {
            body = body.child(text!(t!("settings.backup-empty")));
        }
        body.child(actions)
    }
}

impl Render for Backup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let busy = matches!(self.state, State::Busy);
        let mut body = v_flex()
            .w_full()
            .gap_2()
            .text_size(type_size(13.))
            .text_color(tokens.ink);
        if let State::Review {
            settings,
            sources,
            skipped,
            ..
        } = &self.state
        {
            return body.child(self.review(*settings, sources.len(), *skipped, cx));
        }
        let mut actions = h_flex().flex_wrap().gap_2();
        match &self.kind {
            Kind::Preferences(_) => {
                actions = actions
                    .child(
                        button("backup-export", t!("settings.backup-export"))
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, _, cx| view.save(cx))),
                    )
                    .child(
                        button("backup-restore", t!("settings.backup-restore"))
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, _, cx| view.open(cx))),
                    );
            }
            Kind::Database(_) => {
                actions = actions.child(
                    button("backup-database", t!("settings.database-save"))
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, _, cx| view.save(cx))),
                );
            }
        }
        body = body.child(actions);
        match &self.state {
            State::Busy => body.child(
                div()
                    .text_color(tokens.ink_muted)
                    .child(text!(t!("settings.backup-working"))),
            ),
            State::Saved(message) => body.child(div().text_color(tokens.positive).child(text!(message.clone()))),
            State::Failed(message) => body.child(div().text_color(tokens.danger).child(text!(message.clone()))),
            _ => body,
        }
    }
}
