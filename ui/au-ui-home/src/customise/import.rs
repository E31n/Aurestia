//! A file selection starts inspection only. The engine checks the review id again at import.
use std::collections::BTreeSet;

use au_contracts::engine::{FileInput, HomeIntent, Intent};
use au_contracts::home::PackReview;
use au_contracts::widget::Permission;
use au_ui_kit::controls::{ButtonVariants as _, button};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{h_flex, switch::Switch, v_flex};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions,
    SharedString, StatefulInteractiveElement as _, Styled as _, Task, div, px, text,
};

use super::Lobbies;

#[derive(Default)]
pub(super) struct Import {
    _picker: Option<Task<()>>,
    waiting: bool,
    review: Option<String>,
    selected: BTreeSet<Access>,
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
            Self::Grant(Permission::Do { area }) => t!("customise.control", area = area.as_str()),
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
            self.selected.clear();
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
                let Some(path) = paths.first().and_then(|path| path.to_str()) else {
                    return page.set_notice(t!("customise.picker-failed"), cx);
                };
                page.notice = None;
                page.import.waiting = true;
                page.ui.engine.dispatch(Intent::Home(HomeIntent::ImportPack {
                    file: FileInput::Path(path.to_owned()),
                }));
            });
        }));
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
                    .child(text!(format!("{}  {}", pack.author, pack.license))),
            );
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
        for action in &pack.actions {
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
                    .child(
                        div().debug_selector(move || format!("pack-option-{index}")).child(
                            Switch::new(("pack-access", index))
                                .checked(checked)
                                .accessibility_label(label.clone())
                                .on_change(cx.listener(move |page, on: &bool, _, cx| {
                                    if *on {
                                        page.import.selected.insert(access.clone());
                                    } else {
                                        page.import.selected.remove(&access);
                                    }
                                    cx.notify();
                                })),
                        ),
                    )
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
