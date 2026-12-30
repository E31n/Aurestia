//! Only Browse, Enter and repository shortcuts request a release. The engine owns installation.

mod entry;

use au_contracts::engine::{Intent, PluginCatalog, Query, QueryResult, SettingKey, SettingsIntent, SourcesSlice};
use au_contracts::error::ErrorCode;
use au_ui_kit::controls::{ButtonVariants as _, Disableable as _, button, card, field, field_state, icon_button};
use au_ui_kit::{IconName, Tokens, t, type_size};
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    Context, Div, Entity, FontWeight, ParentElement as _, SharedString, Styled as _, Subscription, Window, div, px,
    text,
};
use serde_json::json;

use super::PluginsView;

const REPOSITORIES: &str = "plugins.repositories";
const OFFICIAL: &str = "E31n/Aurestia-Plugins";

pub(super) struct Browser {
    input: Entity<InputState>,
    _events: Subscription,
    generation: u64,
    page: Page,
}

enum Page {
    Idle,
    Loading,
    Failed(SharedString),
    Ready(PluginCatalog),
}

impl Browser {
    pub(super) fn new(window: &mut Window, cx: &mut Context<PluginsView>) -> Self {
        let input = field_state(t!("settings.plugins.placeholder"), window, cx);
        let events = cx.subscribe_in(&input, window, |view, _, event: &InputEvent, _, cx| match event {
            InputEvent::Change => view.browser.clear(cx),
            InputEvent::PressEnter { .. } => view.browse(cx),
            _ => {}
        });
        Self {
            input,
            _events: events,
            generation: 0,
            page: Page::Idle,
        }
    }

    pub(super) fn clear(&mut self, cx: &mut Context<PluginsView>) {
        self.generation += 1;
        self.page = Page::Idle;
        cx.notify();
    }
}

// Keep URLs, credentials and arbitrary paths out of the list of local shortcuts.
fn repository(value: &str) -> Option<&str> {
    let value = value.trim().trim_end_matches('/');
    let path = match value.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") => {
            let (host, path) = rest.split_once('/')?;
            if !host.eq_ignore_ascii_case("github.com") {
                return None;
            }
            path
        }
        Some(_) => return None,
        None => value,
    };
    let path = path
        .strip_suffix("/releases/latest")
        .or_else(|| path.strip_suffix("/releases"))
        .unwrap_or(path);
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    let valid = |c: u8| c.is_ascii_alphanumeric() || c == b'-';
    ((1..=39).contains(&owner.len())
        && !owner.starts_with('-')
        && !owner.ends_with('-')
        && owner.bytes().all(valid)
        && (1..=100).contains(&name.len())
        && !matches!(name, "." | "..")
        && name.bytes().all(|c| valid(c) || matches!(c, b'.' | b'_')))
    .then_some(path)
}

impl PluginsView {
    fn repositories(&self) -> Vec<String> {
        let settings = self.ui.engine.slices().settings.borrow();
        let mut saved = settings.ui::<Vec<String>>(REPOSITORIES).unwrap_or_default();
        saved.retain(|s| repository(s) == Some(s.as_str()));
        saved
    }

    fn save_repositories(&self, saved: &[String]) {
        self.ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
            key: SettingKey::Ui(REPOSITORIES.into()),
            value: json!(saved),
        }));
    }

    fn forget(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut saved = self.repositories();
        saved.retain(|s| !s.eq_ignore_ascii_case(name));
        self.save_repositories(&saved);
        if repository(&self.browser.input.read(cx).value()).is_some_and(|s| s.eq_ignore_ascii_case(name)) {
            self.browser.clear(cx);
            self.browser
                .input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn offline(&self) -> bool {
        self.ui.engine.slices().settings.borrow().privacy_offline_only()
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        if self.offline() {
            return;
        }
        self.browsing = true;
        self.browser.clear(cx);
        let input = self.browser.input.read(cx).value();
        let Some(repository) = repository(&input).map(str::to_owned) else {
            self.browser.page = Page::Failed(t!("settings.plugins.invalid"));
            return;
        };
        self.browser.page = Page::Loading;
        let generation = self.browser.generation;
        let engine = self.ui.engine.clone();
        cx.spawn(async move |view, cx| {
            let query = Query::PluginCatalog {
                repository: repository.clone(),
            };
            let result = engine.query(query).await;
            let _ = view.update(cx, |view, cx| {
                // Editing, refreshing or forgetting supersedes even a request for the same repository.
                if generation != view.browser.generation {
                    return;
                }
                view.browser.page = match result {
                    Ok(QueryResult::PluginCatalog(catalog)) if catalog.repository.eq_ignore_ascii_case(&repository) => {
                        let mut saved = view.repositories();
                        if !saved.iter().any(|s| s.eq_ignore_ascii_case(&catalog.repository)) {
                            saved.push(catalog.repository.clone());
                            view.save_repositories(&saved);
                        }
                        Page::Ready(catalog)
                    }
                    Err(error) => match error.code {
                        ErrorCode::Cancelled => Page::Idle,
                        ErrorCode::Offline => Page::Failed(t!("settings.plugins.offline")),
                        ErrorCode::InvalidInput => Page::Failed(t!("settings.plugins.invalid-catalog")),
                        ErrorCode::RateLimited { .. } => Page::Failed(t!("settings.plugins.rate-limited")),
                        ErrorCode::NotFound => Page::Failed(t!("settings.plugins.missing")),
                        _ => Page::Failed(t!("settings.plugins.load-error")),
                    },
                    _ => Page::Failed(t!("settings.plugins.load-error")),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn catalog(&self, sources: &SourcesSlice, cx: &mut Context<Self>) -> Div {
        let tokens = *Tokens::get(cx);
        let offline = self.offline();
        let loading = matches!(self.browser.page, Page::Loading);
        let action = match self.browser.page {
            Page::Idle => t!("settings.plugins.browse"),
            Page::Loading => t!("settings.plugins.loading"),
            Page::Failed(_) => t!("settings.plugins.again"),
            Page::Ready(_) => t!("settings.plugins.refresh"),
        };
        let mut body = card(cx)
            .flex()
            .flex_col()
            .gap_2()
            .text_size(type_size(13.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(t!("settings.plugins.find"))),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div().flex_1().min_w(px(150.)).child(
                            field(&self.browser.input, t!("settings.plugins.repository"))
                                .id("plugins-repository")
                                .w_full(),
                        ),
                    )
                    .child(
                        button("plugins-browse", action)
                            .disabled(offline || loading)
                            .on_click(cx.listener(|view, _, _, cx| view.browse(cx))),
                    ),
            );
        body = body.child(self.shortcuts(offline, cx));
        if offline {
            body = body.child(
                div()
                    .text_color(tokens.warning)
                    .child(text!(t!("settings.plugins.offline"))),
            );
        }
        match &self.browser.page {
            Page::Idle | Page::Loading => body,
            Page::Failed(message) => body.child(div().text_color(tokens.danger).child(text!(message.clone()))),
            Page::Ready(catalog) => {
                body = body.child(text!(t!(
                    "settings.plugins.release",
                    repository = catalog.repository.clone(),
                    version = catalog.version.clone()
                )));
                if catalog.plugins.is_empty() {
                    body = body.child(text!(t!("settings.plugins.no-entries")));
                }
                for (index, plugin) in catalog.plugins.iter().enumerate() {
                    body = body.child(self.entry(index, plugin, catalog, sources, cx));
                }
                body
            }
        }
    }

    fn shortcuts(&self, offline: bool, cx: &mut Context<Self>) -> Div {
        let saved = self.repositories();
        let mut shortcuts = h_flex().flex_wrap().gap_2();
        let official_saved = saved.iter().any(|name| name.eq_ignore_ascii_case(OFFICIAL));
        let others = saved.into_iter().filter(|name| !name.eq_ignore_ascii_case(OFFICIAL));
        for (index, name) in std::iter::once(OFFICIAL.to_owned()).chain(others).enumerate() {
            let label = if index == 0 {
                t!("settings.plugins.official", repository = OFFICIAL)
            } else {
                SharedString::from(name.clone())
            };
            let target = name.clone();
            let mut shortcut = h_flex().max_w_full().child(
                button(("plugins-open", index), label)
                    .ghost()
                    .disabled(offline)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.browser
                            .input
                            .update(cx, |input, cx| input.set_value(target.clone(), window, cx));
                        view.browse(cx);
                    })),
            );
            if index != 0 || official_saved {
                shortcut = shortcut.child(
                    icon_button(
                        ("plugins-forget", index),
                        IconName::TrashBinMinimalistic,
                        t!("settings.plugins.forget-repo", repository = name.clone()),
                    )
                    .on_click(cx.listener(move |view, _, window, cx| view.forget(&name, window, cx))),
                );
            }
            shortcuts = shortcuts.child(shortcut);
        }
        shortcuts
    }

    pub(super) fn install_status(mut body: Div, sources: &SourcesSlice, tokens: &Tokens) -> Div {
        if let Some(install) = &sources.plugin_install {
            let status = if install.busy {
                Some((
                    tokens.ink_muted,
                    t!(
                        "settings.plugins.installing",
                        id = install.id.clone(),
                        repository = install.repository.clone()
                    ),
                ))
            } else if let Some(error) = &install.error {
                Some((
                    tokens.danger,
                    t!(
                        "settings.plugins.install-error",
                        id = install.id.clone(),
                        repository = install.repository.clone(),
                        message = error.clone()
                    ),
                ))
            } else if sources
                .plugins
                .iter()
                .any(|plugin| plugin.id.eq_ignore_ascii_case(&install.id))
            {
                Some((
                    tokens.positive,
                    t!(
                        "settings.plugins.success",
                        id = install.id.clone(),
                        repository = install.repository.clone()
                    ),
                ))
            } else {
                None
            };
            if let Some((ink, words)) = status {
                body = body.child(div().text_color(ink).child(text!(words)));
            }
        }
        body
    }
}
