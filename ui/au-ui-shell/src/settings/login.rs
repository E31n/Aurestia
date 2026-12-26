//! ListenBrainz and Last.fm sign-in: the way in, its state, and the way out.

use au_contracts::engine::{Intent, LoginService, LoginState, SettingsIntent};
use au_contracts::nav::Route;
use au_contracts::platform::Secret;
use au_ui_kit::controls::{ButtonVariants, Disableable, Sizable as _, button, field};
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::input::{InputContentType, InputState};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Window, div, px, text,
};

pub(super) fn listenbrainz(_: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    LoginView::new(LoginService::ListenBrainz, ui, window, cx).into()
}

pub(super) fn lastfm(_: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    LoginView::new(LoginService::LastFm, ui, window, cx).into()
}

struct LoginView {
    ui: UiCx,
    service: LoginService,
    token: Option<Entity<InputState>>,
}

impl LoginView {
    fn new(service: LoginService, ui: UiCx, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let token = (service == LoginService::ListenBrainz).then(|| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .placeholder(t!("settings.login.token-placeholder"))
            })
        });
        cx.new(|cx| {
            follow(&ui.engine.slices().settings, cx, |_: &mut LoginView, _, cx| cx.notify());
            Self { ui, service, token }
        })
    }

    fn suffix(&self) -> &'static str {
        match self.service {
            LoginService::ListenBrainz => "listenbrainz",
            LoginService::LastFm => "lastfm",
            _ => "login",
        }
    }

    fn signed_in(&self, name: String, tokens: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let suffix = self.suffix();
        let logout = button(format!("{suffix}-logout"), t!("settings.login.logout"))
            .ghost()
            .on_click(cx.listener(|view: &mut LoginView, _: &ClickEvent, _, _| {
                view.ui
                    .engine
                    .dispatch(Intent::Settings(SettingsIntent::Logout { service: view.service }));
            }));
        div()
            .id(format!("{suffix}-state"))
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(tokens.positive)
                    .child(text!(t!("settings.login.on", name = name))),
            )
            .child(logout)
            .into_any_element()
    }

    fn login_form(&self, error: Option<String>, blocked: bool, tokens: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let suffix = self.suffix();
        let mut form = div().min_w_0().flex().flex_wrap().items_center().gap_3();
        if let Some(message) = error {
            form = form.child(
                div()
                    .text_size(px(14.0))
                    .text_color(tokens.danger)
                    .child(text!(t!("settings.login.failed", error = message))),
            );
        }
        match self.service {
            LoginService::ListenBrainz => {
                if let Some(token) = self.token.clone() {
                    let input = field(&token, t!("settings.login.token-label"))
                        .id(format!("{suffix}-token"))
                        .content_type(InputContentType::Password)
                        .w(px(300.))
                        .max_w_full()
                        .large()
                        .disabled(blocked);
                    let connect = button(format!("{suffix}-connect"), t!("settings.login.connect"))
                        .primary()
                        .large()
                        .disabled(blocked)
                        .on_click(cx.listener(|view: &mut LoginView, _: &ClickEvent, window, cx| {
                            if let Some(token) = view.token.clone() {
                                let text = token.read(cx).value().trim().to_owned();
                                if text.is_empty() {
                                    return;
                                }
                                view.ui.engine.dispatch(Intent::Settings(SettingsIntent::Login {
                                    service: LoginService::ListenBrainz,
                                    secret: Some(Secret::new(text)),
                                }));
                                token.update(cx, |state, cx| state.set_value("", window, cx));
                            }
                        }));
                    form = form.child(input).child(connect);
                }
            }
            LoginService::LastFm => {
                let login = button(format!("{suffix}-login"), t!("settings.login.lastfm"))
                    .primary()
                    .large()
                    .disabled(blocked)
                    .on_click(cx.listener(|view: &mut LoginView, _: &ClickEvent, _, _| {
                        view.ui.engine.dispatch(Intent::Settings(SettingsIntent::Login {
                            service: LoginService::LastFm,
                            secret: None,
                        }));
                    }));
                form = form.child(login);
            }
            _ => {
                form = form.child(
                    div()
                        .text_size(px(14.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(t!("settings.login.unsupported"))),
                );
            }
        }
        form.into_any_element()
    }
}

impl Render for LoginView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let settings = self.ui.engine.slices().settings.borrow().clone();
        let state = settings
            .logins
            .iter()
            .find(|login| login.service == self.service)
            .map(|login| login.state.clone());
        let blocked = settings.privacy_offline_only();
        let suffix = self.suffix();
        match state {
            Some(LoginState::On { name }) => self.signed_in(name, tokens, cx),
            Some(LoginState::Waiting { .. }) => div()
                .id(format!("{suffix}-waiting"))
                .text_size(px(14.0))
                .text_color(tokens.ink_muted)
                .child(text!(t!("settings.login.waiting")))
                .into_any_element(),
            Some(LoginState::Failed { error }) => self.login_form(Some(error.message), blocked, tokens, cx),
            Some(LoginState::Off) | None => self.login_form(None, blocked, tokens, cx),
            _ => div()
                .text_size(px(14.0))
                .text_color(tokens.ink_muted)
                .child(text!(t!("settings.login.unsupported")))
                .into_any_element(),
        }
    }
}
