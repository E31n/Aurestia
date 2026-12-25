//! Form for adding or editing a music source (local folders, Navidrome / Subsonic, Jellyfin, or plugin).

use std::time::Duration;

use au_contracts::engine::{Intent, Query, QueryResult, SourceIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::platform::Secret;
use au_contracts::provider::{Health, SourceConfig, SourceKind};
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, IconSized as _, Sizable as _, field, field_state, icon_button,
};
use au_ui_kit::{IconName, Tokens, UiCx, t};
use gpui_kit::component::Icon;
use gpui_kit::component::input::{InputContentType, InputEvent, InputState};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::PathPromptOptions;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Task, Window, div, px, text,
};

use super::model::{
    LocalRoot, UrlProblem, build_server_options, capability_labels, error_guidance, folder_display_name, kind_icon,
    kind_label, normalize_url, parse_roots, roots_options,
};
#[cfg(not(target_family = "wasm"))]
use super::model::next_root_id;

/// How long to wait after the last edit before running `Query::TestSource`.
pub(crate) const PROBE_DEBOUNCE: Duration = Duration::from_millis(600);

/// Events emitted by [`SourceForm`] to its parent page.
pub(crate) enum FormEvent {
    Saved { kind: SourceKind, name: String },
    Cancelled,
    SwitchToServer,
}

impl EventEmitter<FormEvent> for SourceForm {}

enum FormMode {
    Create,
    Edit(SourceConfig),
}

enum ProbeState {
    Idle,
    Testing,
    Ready(Health),
    Failed(CoreError),
}

pub(crate) struct SourceForm {
    ui: UiCx,
    kind: SourceKind,
    mode: FormMode,
    name: Entity<InputState>,
    address: Option<Entity<InputState>>,
    username: Option<Entity<InputState>>,
    password: Option<Entity<InputState>>,
    roots: Vec<LocalRoot>,
    local_error: Option<SharedString>,
    web_local: bool,
    trusted_cert: Option<String>,
    last_address: String,
    probe: ProbeState,
    probe_gen: u64,
    probe_task: Option<Task<()>>,
    submitting: bool,
    show_cancel: bool,
    _subs: Vec<Subscription>,
}

impl SourceForm {
    pub(crate) fn new_create(
        ui: UiCx,
        kind: SourceKind,
        show_cancel: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        Self::build(ui, kind, FormMode::Create, show_cancel, cfg!(target_family = "wasm"), window, cx)
    }

    pub(crate) fn new_edit(ui: UiCx, existing: SourceConfig, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let kind = existing.kind;
        Self::build(
            ui,
            kind,
            FormMode::Edit(existing),
            true,
            cfg!(target_family = "wasm"),
            window,
            cx,
        )
    }

    fn build(
        ui: UiCx,
        kind: SourceKind,
        mode: FormMode,
        show_cancel: bool,
        web_local: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let existing = match &mode {
            FormMode::Create => None,
            FormMode::Edit(cfg) => Some(cfg),
        };
        let name = field_state(t!("sources.form-name-placeholder"), window, cx);
        if let Some(cfg) = existing
            && !cfg.name.is_empty()
        {
            let value = cfg.name.clone();
            name.update(cx, |state, cx| state.set_value(value, window, cx));
        }

        let roots = existing.map(|cfg| parse_roots(&cfg.options)).unwrap_or_default();
        let trusted_cert = existing
            .and_then(|cfg| cfg.options.get("certificateSha256"))
            .and_then(serde_json::Value::as_str)
            .filter(|pin| !pin.is_empty())
            .map(str::to_owned);

        let is_server = kind != SourceKind::Local;
        let is_plugin = kind == SourceKind::HttpPlugin;
        let address = is_server.then(|| {
            let placeholder = if is_plugin {
                t!("sources.form-plugin-address-placeholder")
            } else {
                t!("sources.form-address-placeholder")
            };
            let state = field_state(placeholder, window, cx);
            if let Some(url) = existing.and_then(|cfg| cfg.base_url.clone()) {
                state.update(cx, |s, cx| s.set_value(url, window, cx));
            }
            state
        });
        let username = (is_server && !is_plugin).then(|| {
            let state = field_state(t!("sources.form-username-placeholder"), window, cx);
            if let Some(user) = existing.and_then(|cfg| cfg.username.clone()) {
                state.update(cx, |s, cx| s.set_value(user, window, cx));
            }
            state
        });
        let password = is_server.then(|| {
            let placeholder = if is_plugin {
                t!("sources.form-token-placeholder")
            } else if existing.is_some() {
                t!("sources.form-password-keep")
            } else {
                t!("sources.form-password-placeholder")
            };
            cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(placeholder))
        });

        let last_address = address
            .as_ref()
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default();

        cx.new(|cx| {
            let mut subs = Vec::new();
            for input in [address.as_ref(), username.as_ref(), password.as_ref()]
                .into_iter()
                .flatten()
            {
                let watch_address = address.as_ref().is_some_and(|addr| addr.entity_id() == input.entity_id());
                subs.push(cx.subscribe_in(
                    input,
                    window,
                    move |form: &mut SourceForm, input, event: &InputEvent, window, cx| match event {
                        InputEvent::Change => {
                            if watch_address {
                                let now = input.read(cx).value().to_string();
                                if now != form.last_address {
                                    form.last_address = now;
                                    // Do not reuse a certificate pin when the user changes the address.
                                    form.trusted_cert = None;
                                }
                            }
                            form.schedule_probe(cx);
                        }
                        InputEvent::PressEnter {
                            secondary: false,
                            shift: false,
                        } => {
                            form.submit(window, cx);
                        }
                        _ => {}
                    },
                ));
            }
            subs.push(cx.subscribe_in(
                &name,
                window,
                |form: &mut SourceForm, _, event: &InputEvent, window, cx| {
                    if matches!(
                        event,
                        InputEvent::PressEnter {
                            secondary: false,
                            shift: false,
                        }
                    ) {
                        form.submit(window, cx);
                    }
                },
            ));
            let mut form = Self {
                ui,
                kind,
                mode,
                name,
                address,
                username,
                password,
                roots,
                local_error: None,
                web_local,
                trusted_cert,
                last_address,
                probe: ProbeState::Idle,
                probe_gen: 0,
                probe_task: None,
                submitting: false,
                show_cancel,
                _subs: subs,
            };
            if is_server && !form.last_address.trim().is_empty() {
                form.schedule_probe(cx);
            }
            form
        })
    }

    fn is_editing(&self) -> bool {
        matches!(self.mode, FormMode::Edit(_))
    }

    fn existing_config(&self) -> Option<&SourceConfig> {
        match &self.mode {
            FormMode::Create => None,
            FormMode::Edit(cfg) => Some(cfg),
        }
    }

    fn current_address_raw(&self, cx: &App) -> String {
        self.address
            .as_ref()
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default()
    }

    fn build_server_config(&self, normalized_url: String, fallback_name: Option<&str>, cx: &App) -> SourceConfig {
        let name_text = self.name.read(cx).value().trim().to_owned();
        let name = if !name_text.is_empty() {
            name_text
        } else if let Some(fallback) = fallback_name.map(str::trim).filter(|s| !s.is_empty()) {
            fallback.to_owned()
        } else {
            String::new()
        };
        let username = self
            .username
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_owned())
            .filter(|s| !s.is_empty());
        let (id, enabled, priority, existing_opts) = match &self.mode {
            FormMode::Create => (SourceId(0), true, 0, &serde_json::Value::Null),
            FormMode::Edit(cfg) => (cfg.id, cfg.enabled, cfg.priority, &cfg.options),
        };
        SourceConfig {
            id,
            kind: self.kind,
            name,
            enabled,
            priority,
            base_url: Some(normalized_url),
            username,
            options: build_server_options(self.kind, existing_opts, self.trusted_cert.as_deref()),
        }
    }

    fn read_secret(&self, cx: &App) -> Option<Secret> {
        let text = self.password.as_ref()?.read(cx).value();
        (!text.is_empty()).then(|| Secret::new(text.to_string()))
    }

    fn clear_password(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(password) = &self.password {
            password.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    fn schedule_probe(&mut self, cx: &mut Context<Self>) {
        if self.kind == SourceKind::Local || self.submitting {
            return;
        }
        self.probe_gen += 1;
        let gen = self.probe_gen;
        self.probe_task = None;

        let raw = self.current_address_raw(cx);
        let Ok(normalized) = normalize_url(&raw) else {
            self.probe = ProbeState::Idle;
            cx.notify();
            return;
        };
        self.probe = ProbeState::Idle;
        let config = self.build_server_config(normalized.url, None, cx);
        let secret = self.read_secret(cx);
        let engine = self.ui.engine.clone();
        self.probe_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PROBE_DEBOUNCE).await;
            let alive = this
                .update(cx, |form, cx| {
                    if form.probe_gen != gen {
                        return false;
                    }
                    form.probe = ProbeState::Testing;
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !alive {
                return;
            }
            let result = engine.query(Query::TestSource { config, secret }).await;
            let _ = this.update(cx, |form, cx| {
                if form.probe_gen != gen {
                    return;
                }
                match result {
                    Ok(QueryResult::SourceHealth(health)) => {
                        form.probe = ProbeState::Ready(health);
                    }
                    Ok(_) => {
                        form.probe = ProbeState::Failed(CoreError::new(
                            ErrorCode::Corrupt,
                            "unexpected test response",
                        ));
                    }
                    Err(error) if error.code == ErrorCode::Cancelled => {
                        form.probe = ProbeState::Idle;
                    }
                    Err(error) => {
                        form.probe = ProbeState::Failed(error);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn run_probe_now(&mut self, cx: &mut Context<Self>) {
        if self.kind == SourceKind::Local || self.submitting {
            return;
        }
        let raw = self.current_address_raw(cx);
        let Ok(normalized) = normalize_url(&raw) else {
            return;
        };
        self.probe_gen += 1;
        let gen = self.probe_gen;
        self.probe = ProbeState::Testing;
        let config = self.build_server_config(normalized.url, None, cx);
        let secret = self.read_secret(cx);
        let engine = self.ui.engine.clone();
        self.probe_task = Some(cx.spawn(async move |this, cx| {
            let result = engine.query(Query::TestSource { config, secret }).await;
            let _ = this.update(cx, |form, cx| {
                if form.probe_gen != gen {
                    return;
                }
                match result {
                    Ok(QueryResult::SourceHealth(health)) => {
                        form.probe = ProbeState::Ready(health);
                    }
                    Ok(_) => {
                        form.probe = ProbeState::Failed(CoreError::new(
                            ErrorCode::Corrupt,
                            "unexpected test response",
                        ));
                    }
                    Err(error) if error.code == ErrorCode::Cancelled => {
                        form.probe = ProbeState::Idle;
                    }
                    Err(error) => {
                        form.probe = ProbeState::Failed(error);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn trust_certificate(&mut self, sha256: String, cx: &mut Context<Self>) {
        self.trusted_cert = Some(sha256);
        self.run_probe_now(cx);
    }

    #[cfg(not(target_family = "wasm"))]
    fn pick_folders(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.web_local {
            return;
        }
        self.local_error = None;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(t!("sources.pick-folder-prompt")),
        });
        cx.spawn(async move |this, cx| {
            let outcome = picker.await;
            let _ = this.update(cx, |form, cx| {
                match outcome {
                    Ok(Ok(Some(paths))) => {
                        for path in paths {
                            let path_text = path.to_string_lossy().into_owned();
                            if !path_text.is_empty() && !form.roots.iter().any(|root| root.path == path_text) {
                                let id = next_root_id(&form.roots);
                                form.roots.push(LocalRoot { id, path: path_text });
                            }
                        }
                        if !form.roots.is_empty() {
                            form.local_error = None;
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        form.local_error = Some(t!("sources.pick-folder-failed"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_root(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.roots.len() {
            self.roots.remove(index);
            cx.notify();
        }
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.probe_gen += 1;
        self.probe_task = None;
        self.submitting = false;
        self.clear_password(window, cx);
        cx.emit(FormEvent::Cancelled);
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        if self.kind == SourceKind::Local {
            self.submit_local(cx);
            return;
        }
        let raw = self.current_address_raw(cx);
        let Ok(normalized) = normalize_url(&raw) else {
            return;
        };
        // Cancel any pending debounce and run the connection test once more before saving.
        self.probe_gen += 1;
        let gen = self.probe_gen;
        self.probe_task = None;
        self.submitting = true;
        self.probe = ProbeState::Testing;
        let probe_config = self.build_server_config(normalized.url.clone(), None, cx);
        let probe_secret = self.read_secret(cx);
        let engine = self.ui.engine.clone();
        self.probe_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = engine
                .query(Query::TestSource {
                    config: probe_config,
                    secret: probe_secret,
                })
                .await;
            let _ = this.update_in(cx, |form, window, cx| {
                if form.probe_gen != gen {
                    return;
                }
                form.submitting = false;
                match result {
                    Ok(QueryResult::SourceHealth(health)) => {
                        let fallback = if health.server_name.trim().is_empty() {
                            kind_label(form.kind).to_string()
                        } else {
                            health.server_name.clone()
                        };
                        let config = form.build_server_config(normalized.url, Some(&fallback), cx);
                        let saved_name = config.name.clone();
                        let saved_kind = config.kind;
                        let secret = form.read_secret(cx);
                        let intent = if form.is_editing() {
                            SourceIntent::Update { config, secret }
                        } else {
                            SourceIntent::Add { config, secret }
                        };
                        form.probe = ProbeState::Ready(health);
                        form.ui.engine.dispatch(Intent::Source(intent));
                        form.clear_password(window, cx);
                        cx.emit(FormEvent::Saved {
                            kind: saved_kind,
                            name: saved_name,
                        });
                    }
                    Ok(_) => {
                        form.probe = ProbeState::Failed(CoreError::new(
                            ErrorCode::Corrupt,
                            "unexpected test response",
                        ));
                    }
                    Err(error) if error.code == ErrorCode::Cancelled => {
                        form.probe = ProbeState::Idle;
                    }
                    Err(error) => {
                        form.probe = ProbeState::Failed(error);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn submit_local(&mut self, cx: &mut Context<Self>) {
        if self.web_local {
            return;
        }
        if self.roots.is_empty() {
            self.local_error = Some(t!("sources.folder-empty"));
            cx.notify();
            return;
        }
        let typed_name = self.name.read(cx).value().trim().to_owned();
        let name = if !typed_name.is_empty() {
            typed_name
        } else {
            self.roots
                .first()
                .map(|root| folder_display_name(&root.path))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| t!("sources.folder-name-default").to_string())
        };
        let (id, enabled, priority) = match &self.mode {
            FormMode::Create => (SourceId(0), true, 0),
            FormMode::Edit(cfg) => (cfg.id, cfg.enabled, cfg.priority),
        };
        let config = SourceConfig {
            id,
            kind: SourceKind::Local,
            name: name.clone(),
            enabled,
            priority,
            base_url: None,
            username: None,
            options: roots_options(&self.roots),
        };
        let intent = if self.is_editing() {
            SourceIntent::Update { config, secret: None }
        } else {
            SourceIntent::Add { config, secret: None }
        };
        self.ui.engine.dispatch(Intent::Source(intent));
        cx.emit(FormEvent::Saved {
            kind: SourceKind::Local,
            name,
        });
    }

    fn render_local(&self, tokens: Tokens, cx: &mut Context<Self>) -> AnyElement {
        if self.web_local {
            let on_switch = cx.listener(|_, _: &ClickEvent, _, cx| {
                cx.emit(FormEvent::SwitchToServer);
            });
            return web_local_notice(tokens, Some(Box::new(on_switch)));
        }

        let mut body = div().flex().flex_col().gap_3();
        body = body.child(labeled_field(
            "source-name-label",
            t!("sources.form-name-label"),
            field(&self.name, t!("sources.form-name-label"))
                .id("source-name")
                .w_full(),
            tokens,
        ));

        let mut list = div().flex().flex_col().gap_2();
        for (index, root) in self.roots.iter().enumerate() {
            let remove_label = t!("sources.folder-remove", path = root.path.clone());
            list = list.child(
                div()
                    .id(("source-form-root", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(8.0))
                    .bg(tokens.surface_raised)
                    .border_1()
                    .border_color(tokens.border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Folder).with_size(px(16.0)).text_color(tokens.ink_muted))
                            .child(
                                div()
                                    .id(("source-form-root-path", index))
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.0))
                                    .text_color(tokens.ink)
                                    .child(text!(SharedString::from(root.path.clone()))),
                            ),
                    )
                    .child(
                        icon_button(("source-form-root-remove", index), IconName::Close, remove_label)
                            .sized(px(28.0), px(16.0))
                            .on_click(cx.listener(move |form, _: &ClickEvent, _, cx| {
                                form.remove_root(index, cx);
                            })),
                    ),
            );
        }
        body = body.child(list);

        #[cfg(not(target_family = "wasm"))]
        {
            let choose_label = if self.roots.is_empty() {
                t!("sources.pick-folder-choose")
            } else {
                t!("sources.folder-add")
            };
            body = body.child(
                div().flex().child(
                    au_ui_kit::controls::button("source-pick-folders", choose_label)
                        .outline()
                        .icon(Icon::new(IconName::AddFolder))
                        .on_click(cx.listener(Self::pick_folders)),
                ),
            );
        }

        if let Some(error) = &self.local_error {
            body = body.child(
                div()
                    .id("source-local-error")
                    .text_size(px(12.0))
                    .text_color(tokens.danger)
                    .child(text!(error.clone())),
            );
        }
        body.into_any_element()
    }

    fn render_server(&self, tokens: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut body = div().flex().flex_col().gap_3();
        let raw_url = self.current_address_raw(cx);
        let url_check = if raw_url.trim().is_empty() {
            None
        } else {
            Some(normalize_url(&raw_url))
        };

        if let Some(address) = &self.address {
            body = body.child(labeled_field(
                "source-address-label",
                t!("sources.form-address-label"),
                field(address, t!("sources.form-address-label"))
                    .id("source-address")
                    .w_full()
                    .content_type(InputContentType::Url),
                tokens,
            ));
        }

        match &url_check {
            Some(Ok(normalized)) if normalized.assumed_https => {
                body = body.child(
                    div()
                        .id("source-url-assumed")
                        .text_size(px(12.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(t!("sources.url-assumed-https", url = normalized.url.clone()))),
                );
            }
            Some(Err(UrlProblem::BadScheme)) => {
                body = body.child(
                    div()
                        .id("source-url-error")
                        .text_size(px(12.0))
                        .text_color(tokens.danger)
                        .child(text!(t!("sources.url-invalid-scheme"))),
                );
            }
            Some(Err(UrlProblem::Invalid)) => {
                body = body.child(
                    div()
                        .id("source-url-error")
                        .text_size(px(12.0))
                        .text_color(tokens.danger)
                        .child(text!(t!("sources.url-invalid"))),
                );
            }
            _ => {}
        }

        let health_insecure = matches!(
            &self.probe,
            ProbeState::Ready(health) if health.warning.as_deref() == Some("sources.insecure")
        );
        let url_insecure = matches!(&url_check, Some(Ok(normalized)) if normalized.insecure_http);
        if url_insecure || health_insecure {
            body = body.child(warning_box("source-insecure-warning", t!("sources.insecure"), tokens));
        }

        if let Some(username) = &self.username {
            body = body.child(labeled_field(
                "source-username-label",
                t!("sources.form-username-label"),
                field(username, t!("sources.form-username-label"))
                    .id("source-username")
                    .w_full()
                    .content_type(InputContentType::Username),
                tokens,
            ));
        }

        if let Some(password) = &self.password {
            let label = if self.kind == SourceKind::HttpPlugin {
                t!("sources.form-token-label")
            } else {
                t!("sources.form-password-label")
            };
            body = body.child(labeled_field(
                "source-password-label",
                label.clone(),
                field(password, label)
                    .id("source-password")
                    .w_full()
                    .content_type(InputContentType::Password)
                    .mask_toggle(),
                tokens,
            ));
        }

        body = body.child(labeled_field(
            "source-name-label",
            t!("sources.form-name-label"),
            field(&self.name, t!("sources.form-name-label"))
                .id("source-name")
                .w_full(),
            tokens,
        ));

        body = body.child(self.render_probe(tokens, cx));
        body.into_any_element()
    }

    fn render_probe(&self, tokens: Tokens, cx: &mut Context<Self>) -> AnyElement {
        match &self.probe {
            ProbeState::Idle => div()
                .id("source-probe-idle")
                .text_size(px(12.0))
                .text_color(tokens.ink_subtle)
                .child(text!(t!("sources.form-test-hint")))
                .into_any_element(),
            ProbeState::Testing => div()
                .id("source-probe-testing")
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(px(8.0))
                .bg(tokens.surface_raised)
                .border_1()
                .border_color(tokens.border)
                .child(Icon::new(IconName::Refresh).with_size(px(16.0)).text_color(tokens.accent))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(t!("sources.form-testing"))),
                )
                .into_any_element(),
            ProbeState::Ready(health) => {
                let heading = match &health.server_version {
                    Some(version) if !version.trim().is_empty() => t!(
                        "sources.form-test-ready-version",
                        name = health.server_name.clone(),
                        version = version.clone(),
                        latency = health.latency_ms
                    ),
                    _ => t!(
                        "sources.form-test-ready",
                        name = health.server_name.clone(),
                        latency = health.latency_ms
                    ),
                };
                let caps = capability_labels(health.capabilities);
                let mut box_el = div()
                    .id("source-probe-ready")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_3()
                    .py_3()
                    .rounded(px(8.0))
                    .bg(tokens.surface_raised)
                    .border_1()
                    .border_color(tokens.positive)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::CheckCircle)
                                    .with_size(px(16.0))
                                    .text_color(tokens.positive),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.ink)
                                    .child(text!(heading)),
                            ),
                    );
                if !caps.is_empty() {
                    let mut chips = div().flex().flex_wrap().gap_1();
                    for (idx, cap) in caps.into_iter().enumerate() {
                        chips = chips.child(
                            div()
                                .id(("source-probe-cap", idx))
                                .px_2()
                                .py(px(2.0))
                                .rounded(px(999.0))
                                .bg(tokens.accent_soft)
                                .text_size(px(11.0))
                                .text_color(tokens.accent_soft_ink)
                                .child(text!(cap)),
                        );
                    }
                    box_el = box_el
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(tokens.ink_muted)
                                .child(text!(t!("sources.form-capabilities-title"))),
                        )
                        .child(chips);
                }
                if self.trusted_cert.is_some() {
                    box_el = box_el.child(
                        div()
                            .id("source-cert-trusted")
                            .text_size(px(12.0))
                            .text_color(tokens.positive)
                            .child(text!(t!("sources.cert-trusted"))),
                    );
                }
                box_el.into_any_element()
            }
            ProbeState::Failed(error) => {
                let Some(guidance) = error_guidance(&error.code) else {
                    return div().into_any_element();
                };
                let is_cert = guidance.certificate_sha256.is_some();
                let accent = if is_cert { tokens.warning } else { tokens.danger };
                let icon_name = if is_cert {
                    IconName::ShieldWarning
                } else {
                    IconName::DangerCircle
                };
                let mut box_el = div()
                    .id("source-probe-failed")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_3()
                    .py_3()
                    .rounded(px(8.0))
                    .bg(tokens.surface_raised)
                    .border_1()
                    .border_color(accent)
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(Icon::new(icon_name).with_size(px(16.0)).text_color(accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id("source-probe-error-message")
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens.ink)
                                            .child(text!(guidance.message)),
                                    )
                                    .child(
                                        div()
                                            .id("source-probe-error-next")
                                            .text_size(px(12.0))
                                            .text_color(tokens.ink_muted)
                                            .child(text!(guidance.next_step)),
                                    ),
                            ),
                    );
                if let Some(sha256) = guidance.certificate_sha256 {
                    let trust_sha = sha256.clone();
                    box_el = box_el
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .px_2()
                                .py_2()
                                .rounded(px(6.0))
                                .bg(tokens.background)
                                .border_1()
                                .border_color(tokens.border)
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(tokens.ink_muted)
                                        .child(text!(t!("sources.cert-fingerprint-label"))),
                                )
                                .child(
                                    div()
                                        .id("source-cert-fingerprint")
                                        .text_size(px(12.0))
                                        .text_color(tokens.ink)
                                        .child(text!(SharedString::from(sha256))),
                                ),
                        )
                        .child(
                            div().flex().flex_wrap().gap_2().child(
                                au_ui_kit::controls::button("source-trust-cert", t!("sources.cert-trust"))
                                    .primary()
                                    .on_click(cx.listener(move |form, _: &ClickEvent, _, cx| {
                                        form.trust_certificate(trust_sha.clone(), cx);
                                    })),
                            ),
                        );
                } else {
                    box_el = box_el.child(
                        div().flex().child(
                            au_ui_kit::controls::button("source-test-again", t!("sources.form-test-again"))
                                .outline()
                                .on_click(cx.listener(|form, _: &ClickEvent, _, cx| {
                                    form.run_probe_now(cx);
                                })),
                        ),
                    );
                }
                box_el.into_any_element()
            }
        }
    }
}

impl Render for SourceForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let title = match self.existing_config() {
            Some(cfg) => t!("sources.form-edit-title", name = cfg.name.clone()),
            None => kind_label(self.kind),
        };
        let can_submit = match self.kind {
            SourceKind::Local => !self.web_local && !self.roots.is_empty(),
            _ => !self.submitting && normalize_url(&self.current_address_raw(cx)).is_ok(),
        };
        let submit_label = if self.is_editing() {
            t!("sources.form-save")
        } else {
            t!("sources.form-add")
        };

        let mut actions = div().flex().flex_wrap().items_center().justify_end().gap_2().pt_2();
        if self.show_cancel {
            actions = actions.child(
                au_ui_kit::controls::button("source-form-cancel", t!("sources.form-cancel"))
                    .ghost()
                    .on_click(cx.listener(|form, _: &ClickEvent, window, cx| {
                        form.cancel(window, cx);
                    })),
            );
        }
        if !(self.kind == SourceKind::Local && self.web_local) {
            actions = actions.child(
                au_ui_kit::controls::button("source-form-submit", submit_label)
                    .primary()
                    .disabled(!can_submit)
                    .loading(self.submitting)
                    .on_click(cx.listener(|form, _: &ClickEvent, window, cx| {
                        form.submit(window, cx);
                    })),
            );
        }

        let content = if self.kind == SourceKind::Local {
            self.render_local(tokens, cx)
        } else {
            self.render_server(tokens, cx)
        };

        div()
            .id("source-form")
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .rounded(px(12.0))
            .bg(tokens.surface)
            .border_1()
            .border_color(tokens.border)
            .on_key_down(cx.listener(|form, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && form.show_cancel {
                    form.cancel(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(kind_icon(self.kind))
                            .with_size(px(18.0))
                            .text_color(tokens.accent),
                    )
                    .child(
                        div()
                            .id("source-form-title")
                            .flex_1()
                            .min_w_0()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink)
                            .child(text!(title)),
                    ),
            )
            .child(content)
            .child(actions)
    }
}

fn labeled_field(
    label_id: &'static str,
    label: SharedString,
    input: impl IntoElement,
    tokens: Tokens,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w_full()
        .child(
            div()
                .id(label_id)
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.ink_muted)
                .child(text!(label)),
        )
        .child(input)
        .into_any_element()
}

/// Explanation shown in the browser when the user chooses local folders.
pub fn web_local_notice(
    tokens: Tokens,
    on_switch: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
) -> AnyElement {
    let mut card = div()
        .id("source-web-local-notice")
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded(px(10.0))
        .bg(tokens.surface_raised)
        .border_1()
        .border_color(tokens.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Icon::new(IconName::InfoCircle).with_size(px(18.0)).text_color(tokens.accent))
                .child(
                    div()
                        .id("source-web-local-title")
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.ink)
                        .child(text!(t!("sources.web-local-title"))),
                ),
        )
        .child(
            div()
                .id("source-web-local-help")
                .text_size(px(13.0))
                .text_color(tokens.ink_muted)
                .child(text!(t!("sources.web-local-help"))),
        );
    if let Some(on_switch) = on_switch {
        card = card.child(
            div().flex().flex_wrap().gap_2().child(
                au_ui_kit::controls::button("source-web-switch-server", t!("sources.web-local-switch"))
                    .primary()
                    .on_click(move |event, window, cx| on_switch(event, window, cx)),
            ),
        );
    }
    card.into_any_element()
}

fn warning_box(id: &'static str, message: SharedString, tokens: Tokens) -> AnyElement {
    div()
        .id(id)
        .flex()
        .items_start()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(px(8.0))
        .bg(tokens.surface_raised)
        .border_1()
        .border_color(tokens.warning)
        .child(
            Icon::new(IconName::DangerTriangle)
                .with_size(px(16.0))
                .text_color(tokens.warning),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.0))
                .text_color(tokens.ink)
                .child(text!(message)),
        )
        .into_any_element()
}
