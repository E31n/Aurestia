//! A file selection starts inspection only. The engine checks the review id again at import.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use au_contracts::engine::{FileInput, HomeIntent, Intent};
use au_contracts::home::{Action, ArtRef, PackReview};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::widget::Permission;
use au_home::pack::EXTENSION;
use au_ui_kit::controls::{ButtonVariants as _, Sizable as _, button, switch_only};
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, FontWeight, Global, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, SharedString, StatefulInteractiveElement as _, Styled as _, Task, div, px, text,
};

use super::Lobbies;

/// A shared lobby that was opened from outside, until the page has taken it.
#[derive(Default)]
pub(super) struct Opened(Option<PathBuf>);

impl Global for Opened {}

/// Whether this is a shared lobby and not music.
pub fn is_lobby(path: &Path) -> bool {
    path.extension().is_some_and(|end| end.eq_ignore_ascii_case(EXTENSION))
}

/// Shows the review of a shared lobby, as if it had been picked on the page of the lobbies.
pub fn open_lobby(path: PathBuf, cx: &mut App) {
    let Some(ui) = UiCx::shared(cx).cloned() else { return };
    cx.set_global(Opened(Some(path)));
    if ui.nav.current(cx).kind != RouteKind::Customise {
        let route = Route {
            kind: RouteKind::Customise,
            id: None,
            text: None,
        };
        ui.nav.go(route, cx);
    }
}

#[derive(Default)]
pub(super) struct Import {
    _picker: Option<Task<()>>,
    waiting: bool,
    review: Option<String>,
    selected: BTreeSet<Access>,
    file: Option<PathBuf>,
    /// The name of a lobby that was confirmed and is not there yet.
    confirmed: Option<String>,
    /// The name of the lobby that was just installed. Its file is still there.
    installed: Option<String>,
}

/// What every lobby does when its tiles are pressed. Nobody has to read about it.
fn ordinary(action: &Action) -> bool {
    action.name == "app.open" || matches!(action.name.split_once('.'), Some(("playback" | "queue" | "sound", _)))
}

/// What is allowed before the user has looked. A lobby without widgets of its own and without unusual actions does only
/// what somebody presses, so its tiles may work at once.
fn suggested(pack: &PackReview) -> BTreeSet<Access> {
    let known = known_hosts();
    let hosts = pack
        .art_hosts
        .iter()
        .filter(|host| known.contains(&host.to_ascii_lowercase()));
    let mut access: BTreeSet<_> = hosts.cloned().map(Access::Media).collect();
    if pack.widgets.is_empty() && pack.actions.iter().all(ordinary) {
        let presses = pack.wants.iter().filter(|want| matches!(want, Permission::Do { .. }));
        access.extend(presses.cloned().map(Access::Grant));
    }
    access
}

/// Hosts that the lobbies of the app load their pictures from anyway.
fn known_hosts() -> BTreeSet<String> {
    let docs = au_home::presets::builtin_presets().unwrap_or_default();
    docs.iter()
        .flat_map(|doc| [Some(&doc.scene.art), doc.hero.as_ref().map(|hero| &hero.art)])
        .filter_map(|art| match art? {
            ArtRef::Link { url, .. } => Some(url.split('/').nth(2)?.to_ascii_lowercase()),
            _ => None,
        })
        .collect()
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Access {
    Grant(Permission),
    Media(String),
}

impl Access {
    fn label(&self) -> SharedString {
        match self {
            Self::Grant(Permission::See { topic }) => t!("customise.read", topic = topic.as_str()),
            Self::Grant(Permission::Do { area }) => match area.as_str() {
                "app" => t!("customise.control-app"),
                "playback" => t!("customise.control-playback"),
                "queue" => t!("customise.control-queue"),
                "library" => t!("customise.control-library"),
                "sound" => t!("customise.control-sound"),
                other => t!("customise.control", area = other),
            },
            Self::Grant(Permission::Net { host }) => t!("customise.network", host = host.as_str()),
            Self::Grant(Permission::Storage) => t!("customise.storage"),
            Self::Grant(other) => String::from(other.clone()).into(),
            Self::Media(host) => t!("customise.media", host = host.as_str()),
        }
    }
}

impl Import {
    pub(super) fn receive(&mut self, pending: Option<&PackReview>) {
        if let Some(pack) = pending
            && self.waiting
        {
            self.review = Some(pack.id.clone());
            self.waiting = false;
            self.selected = suggested(pack);
        }
        // The engine lets go of a review only when its lobby is there.
        if pending.is_none()
            && let Some(name) = self.confirmed.take()
            && self
                .file
                .as_deref()
                .is_some_and(|file| is_lobby(file) && file.is_file())
        {
            self.installed = Some(name);
        }
        if self.review.as_deref() != pending.map(|pack| pack.id.as_str()) {
            self.review = None;
            self.selected.clear();
        }
    }
}

impl Lobbies {
    pub(super) fn choose_pack(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("customise.install")),
        });
        self.import._picker = Some(cx.spawn(async move |view, cx| {
            let result = picker.await;
            let _ = view.update(cx, |page, cx| {
                let paths = match result {
                    Ok(Ok(Some(paths))) => paths,
                    Ok(Ok(None)) => return,
                    _ => return page.set_notice(t!("customise.picker-failed"), cx),
                };
                match paths.into_iter().next() {
                    Some(path) => page.read_pack(path, cx),
                    None => page.set_notice(t!("customise.picker-failed"), cx),
                }
            });
        }));
    }

    fn read_pack(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(text) = path.to_str() else {
            return self.set_notice(t!("customise.picker-failed"), cx);
        };
        let file = FileInput::Path(text.to_owned());
        self.notice = None;
        self.import = Import {
            _picker: self.import._picker.take(),
            waiting: true,
            file: Some(path),
            ..Import::default()
        };
        self.ui.engine.dispatch(Intent::Home(HomeIntent::ImportPack { file }));
        cx.notify();
    }

    /// Takes a file that was opened from outside.
    pub(super) fn take_opened(&mut self, cx: &mut Context<Self>) {
        // Changing it calls this again, so only touch it when there is something to take.
        if cx.try_global::<Opened>().is_some_and(|opened| opened.0.is_some())
            && let Some(path) = cx.global_mut::<Opened>().0.take()
        {
            self.read_pack(path, cx);
        }
    }

    fn delete_file(&mut self, cx: &mut Context<Self>) {
        self.import.installed = None;
        let Some(path) = self.import.file.take() else { return };
        let delete = cx
            .background_executor()
            .spawn(async move { std::fs::remove_file(path) });
        self.import._picker = Some(cx.spawn(async move |view, cx| {
            if delete.await.is_err() {
                let _ = view.update(cx, |page, cx| page.set_notice(t!("customise.file-stays"), cx));
            }
        }));
        cx.notify();
    }

    /// What happens to the file of a lobby that was just installed.
    pub(super) fn leftover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let name = self.import.installed.as_ref()?;
        let file = self.import.file.as_ref()?.file_name()?.to_string_lossy();
        let tokens = *Tokens::get(cx);
        let choice = |id: &'static str, label| {
            let button = button(id, label).ghost().small().rounded(px(12.));
            (div().flex_shrink_0().debug_selector(move || id.to_owned()), button)
        };
        let (keep, keep_button) = choice("lobby-file-keep", t!("customise.keep-file"));
        let (delete, delete_button) = choice("lobby-file-delete", t!("customise.delete-file"));
        Some(
            h_flex()
                .id("lobby-file")
                .items_center()
                .gap_3()
                .px(px(16.))
                .py(px(8.))
                .rounded(px(12.))
                .bg(tokens.sheet_strong)
                .child(div().min_w_0().text_size(px(13.)).text_color(tokens.ink).child(text!(
                    id = "lobby-file-text",
                    t!("customise.installed", name = name.as_str(), file = file.as_ref())
                )))
                .child(keep.child(keep_button.on_click(cx.listener(|page, _, _, cx| {
                    page.import = Import::default();
                    cx.notify();
                }))))
                .child(delete.child(delete_button.on_click(cx.listener(|page, _, _, cx| page.delete_file(cx)))))
                .into_any_element(),
        )
    }

    fn confirm(&mut self, shown: &str, cx: &mut Context<Self>) {
        if self.import.review.as_deref() != Some(shown) {
            return;
        }
        let mut grants = Vec::new();
        let mut allow_hosts = Vec::new();
        for choice in std::mem::take(&mut self.import.selected) {
            match choice {
                Access::Grant(permission) => grants.push(permission),
                Access::Media(host) => allow_hosts.push(host),
            }
        }
        self.import.review = None;
        let home = self.ui.engine.slices().home.borrow().clone();
        self.import.confirmed = home.pending_import.as_ref().map(|pack| pack.name.clone());
        self.ui.engine.dispatch(Intent::Home(HomeIntent::ConfirmImport {
            review: shown.to_owned(),
            grants,
            allow_hosts,
        }));
        cx.notify();
    }

    pub(super) fn review(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = self.import.review.as_ref()?;
        let home = self.ui.engine.slices().home.borrow().clone();
        let pack = home.pending_import.as_ref().filter(|pack| &pack.id == shown)?;
        let tokens = *Tokens::get(cx);
        let mut body = v_flex()
            .w_full()
            .gap_3()
            .flex_shrink_0()
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(pack.name.clone())),
            )
            .child(
                div()
                    .text_color(tokens.ink_muted)
                    .child(text!(t!("customise.review-help"))),
            );
        let by = [pack.author.as_str(), pack.license.as_str()]
            .into_iter()
            .filter(|word| !word.is_empty());
        let by = by.collect::<Vec<_>>().join(" · ");
        if !by.is_empty() {
            body = body.child(div().text_color(tokens.ink_muted).child(text!(id = "pack-by", by)));
        }
        if pack.has_skin {
            body = body.child(text!(t!("customise.skin")));
        }
        let mut choices: BTreeSet<_> = pack.wants.iter().cloned().map(Access::Grant).collect();
        choices.extend(pack.art_hosts.iter().cloned().map(Access::Media));
        // Every line that is made in a loop needs a name of its own for screen readers.
        let mut line = 0_usize;
        let mut name = || {
            line += 1;
            ("pack-line", line)
        };
        for widget in &pack.widgets {
            body = body.child(text!(
                id = name(),
                t!("customise.widget", name = widget.info.name.as_str())
            ));
            for permission in &widget.wants {
                let access = Access::Grant(permission.clone());
                body = body.child(
                    div()
                        .pl_4()
                        .text_color(tokens.ink_muted)
                        .child(text!(id = name(), access.label())),
                );
                choices.insert(access);
            }
        }
        for action in pack.actions.iter().filter(|action| !ordinary(action)) {
            body = body.child(text!(id = name(), t!("customise.action", name = action.name.as_str())));
            if !action.args.as_object().is_some_and(|args| args.is_empty()) {
                body = body.child(
                    div()
                        .pl_4()
                        .text_color(tokens.ink_muted)
                        .child(text!(id = name(), action.args.to_string())),
                );
            }
        }
        for warning in &pack.warnings {
            body = body.child(
                div()
                    .text_color(tokens.warning)
                    .child(text!(id = name(), warning.clone())),
            );
        }
        if !choices.is_empty() {
            body = body.child(
                div()
                    .mt_3()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(t!("customise.permissions"))),
            );
        }
        for (index, access) in choices.into_iter().enumerate() {
            let label = access.label();
            let checked = self.import.selected.contains(&access);
            body = body.child(
                h_flex()
                    .gap_3()
                    .child(div().debug_selector(move || format!("pack-option-{index}")).child(
                        switch_only(("pack-access", index), label.clone(), checked).on_change(cx.listener(
                            move |page, on: &bool, _, cx| {
                                if *on {
                                    page.import.selected.insert(access.clone());
                                } else {
                                    page.import.selected.remove(&access);
                                }
                                cx.notify();
                            },
                        )),
                    ))
                    .child(div().flex_1().min_w_0().child(text!(id = name(), label))),
            );
        }
        let id = shown.clone();
        let actions = h_flex()
            .gap_3()
            .flex_shrink_0()
            .child(
                button("cancel-import", t!("customise.cancel"))
                    .ghost()
                    .on_click(cx.listener(|page, _, _, cx| {
                        page.import = Import::default();
                        cx.notify();
                    })),
            )
            .child(
                div().debug_selector(|| "pack-confirm".into()).child(
                    button("confirm-import", t!("customise.install"))
                        .primary()
                        .on_click(cx.listener(move |page, _, _, cx| page.confirm(&id, cx))),
                ),
            );
        Some(
            v_flex()
                .size_full()
                .p_6()
                .gap_6()
                .bg(tokens.background)
                .text_color(tokens.ink)
                .child(
                    div()
                        .text_size(px(28.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text!(t!("customise.review"))),
                )
                .child(
                    div()
                        .id("review-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .child(body),
                )
                .child(actions)
                .into_any_element(),
        )
    }
}
