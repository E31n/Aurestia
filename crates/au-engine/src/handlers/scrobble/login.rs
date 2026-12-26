//! Logging in and out of ListenBrainz and Last.fm.

use std::sync::Arc;

use au_contracts::engine::{LoginService, LoginState, LoginStatus, NoticeLevel, SettingsIntent, UiRequest};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Secret;
use au_scrobble::{Account, LASTFM_LANE, LISTENBRAINZ_LANE, LastFm, ListenBrainz, Queue};

use super::keys;
use super::state::State;
use crate::handlers::lyrics::TRANSLATE_KEY;
use crate::spine::{EngineCx, notice, unfilled};

const LISTENBRAINZ_KEY: &str = "login:listenbrainz";
const LASTFM_KEY: &str = "login:lastfm";
pub(super) const LOGIN_POLL_MS: u64 = 2_000;
const LOGIN_TIMEOUT_MS: i64 = 60 * 60 * 1000;

pub(super) async fn handle(cx: &EngineCx, intent: SettingsIntent) -> Result<(), CoreError> {
    match intent {
        SettingsIntent::Login { service, secret } => login(cx, service, secret).await,
        SettingsIntent::Logout { service } => logout(cx, service).await,
        _ => unfilled(),
    }
}

async fn login(cx: &EngineCx, service: LoginService, secret: Option<Secret>) -> Result<(), CoreError> {
    match service {
        LoginService::ListenBrainz => listenbrainz(cx, secret).await,
        LoginService::LastFm => lastfm(cx, secret).await,
        LoginService::Translate => {
            let secret = secret
                .filter(|value| !value.expose().trim().is_empty())
                .ok_or_else(|| CoreError::new(ErrorCode::InvalidInput, "a LibreTranslate key is needed"))?;
            cx.platform.secrets().set(TRANSLATE_KEY, &secret).await?;
            set_login(
                cx,
                service,
                LoginState::On {
                    name: "LibreTranslate".into(),
                },
            );
            Ok(())
        }
        _ => unfilled(),
    }
}

async fn logout(cx: &EngineCx, service: LoginService) -> Result<(), CoreError> {
    let lane = match service {
        LoginService::ListenBrainz => LISTENBRAINZ_LANE,
        LoginService::LastFm => LASTFM_LANE,
        LoginService::Translate => {
            cx.platform.secrets().delete(TRANSLATE_KEY).await?;
            set_login(cx, service, LoginState::Off);
            return Ok(());
        }
        _ => return unfilled(),
    };
    let state = super::state::of(cx);
    if service == LoginService::LastFm {
        state.cancel_poll();
    }
    let owner = state.account(service).map(|a| super::account_lane(lane, &a));
    state.pause(service);
    state.set_account(service, None);
    state.wake();
    let deleted = cx.platform.secrets().delete(key(service)?).await;
    // A saved login will come back on restart. Keep the sign-out button available for another try.
    match &deleted {
        Ok(()) => set_login(cx, service, LoginState::Off),
        Err(error) => {
            let signed_in = cx
                .slices
                .settings
                .get()
                .logins
                .iter()
                .any(|login| login.service == service && matches!(login.state, LoginState::On { .. }));
            if !signed_in {
                set_login(cx, service, LoginState::Failed { error: error.clone() });
            }
        }
    }
    // Discard queued plays even if the keychain is locked.
    let queue = Queue::new(cx.db()?.clone());
    if let Some(owner) = owner {
        queue.clear_lane(&owner).await?;
    }
    queue.clear_lane(lane).await?;
    deleted
}

/// Reads the saved logins at start.
pub(super) async fn restore(cx: &EngineCx, state: &State) {
    let secrets = cx.platform.secrets();
    match secrets.get(TRANSLATE_KEY).await {
        Ok(Some(_)) => set_login(
            cx,
            LoginService::Translate,
            LoginState::On {
                name: "LibreTranslate".into(),
            },
        ),
        Ok(None) => set_login(cx, LoginService::Translate, LoginState::Off),
        Err(error) => set_login(cx, LoginService::Translate, LoginState::Failed { error }),
    }
    match secrets.get(LISTENBRAINZ_KEY).await {
        Ok(Some(stored)) => match Account::load(&stored) {
            Some(account) => {
                set_login(
                    cx,
                    LoginService::ListenBrainz,
                    LoginState::On {
                        name: account.name().to_owned(),
                    },
                );
                state.set_account(LoginService::ListenBrainz, Some(account));
            }
            None => {
                tracing::warn!("the saved ListenBrainz login cannot be read");
                set_login(cx, LoginService::ListenBrainz, LoginState::Off);
            }
        },
        Ok(None) => set_login(cx, LoginService::ListenBrainz, LoginState::Off),
        Err(error) => {
            tracing::warn!(code = ?error.code, "the saved ListenBrainz login could not be read");
            set_login(cx, LoginService::ListenBrainz, LoginState::Off);
        }
    }
    if keys::of(cx).get().is_none() {
        return;
    }
    match secrets.get(LASTFM_KEY).await {
        Ok(Some(stored)) => match Account::load(&stored) {
            Some(account) => {
                set_login(
                    cx,
                    LoginService::LastFm,
                    LoginState::On {
                        name: account.name().to_owned(),
                    },
                );
                state.set_account(LoginService::LastFm, Some(account));
            }
            None => {
                tracing::warn!("the saved Last.fm login cannot be read");
                set_login(cx, LoginService::LastFm, LoginState::Off);
            }
        },
        Ok(None) => set_login(cx, LoginService::LastFm, LoginState::Off),
        Err(error) => {
            tracing::warn!(code = ?error.code, "the saved Last.fm login could not be read");
            set_login(cx, LoginService::LastFm, LoginState::Off);
        }
    }
}

async fn listenbrainz(cx: &EngineCx, secret: Option<Secret>) -> Result<(), CoreError> {
    let state = super::state::of(cx);
    let Some(secret) = secret else {
        let error = CoreError::new(ErrorCode::InvalidInput, "a ListenBrainz user token is needed");
        fail_login(cx, &state, LoginService::ListenBrainz, error.clone()).await;
        return Err(error);
    };
    let net = match cx.net() {
        Ok(net) => net.clone(),
        Err(error) => {
            fail_login(cx, &state, LoginService::ListenBrainz, error.clone()).await;
            return Err(error);
        }
    };
    let client = ListenBrainz::new(net);
    match client.validate_token(&secret).await {
        Ok(name) => {
            let account = Account::new(name, secret);
            finish(cx, &state, LoginService::ListenBrainz, account).await
        }
        Err(error) => {
            fail_login(cx, &state, LoginService::ListenBrainz, error.clone()).await;
            Err(error)
        }
    }
}

async fn lastfm(cx: &EngineCx, secret: Option<Secret>) -> Result<(), CoreError> {
    let state = super::state::of(cx);
    let Some(app) = keys::of(cx).get() else {
        return Err(CoreError::new(
            ErrorCode::Unsupported,
            "Last.fm is not configured in this build",
        ));
    };
    let net = match cx.net() {
        Ok(net) => net.clone(),
        Err(error) => {
            fail_login(cx, &state, LoginService::LastFm, error.clone()).await;
            return Err(error);
        }
    };
    let client = LastFm::new(app, net);
    match secret {
        Some(token) => {
            let token = token.expose().to_owned();
            match client.session(&token).await {
                Ok(Some(account)) => finish(cx, &state, LoginService::LastFm, account).await,
                Ok(None) => start_waiting(cx, &state, client, token),
                Err(error) => {
                    fail_login(cx, &state, LoginService::LastFm, error.clone()).await;
                    Err(error)
                }
            }
        }
        None => {
            state.cancel_poll();
            match client.request_token().await {
                Ok(token) => start_waiting(cx, &state, client, token),
                Err(error) => {
                    fail_login(cx, &state, LoginService::LastFm, error.clone()).await;
                    Err(error)
                }
            }
        }
    }
}

async fn finish(cx: &EngineCx, state: &State, service: LoginService, account: Account) -> Result<(), CoreError> {
    match store_account(cx, service, &account).await {
        Ok(()) => {
            state.set_account(service, Some(account.clone()));
            state.resume(service);
            set_login(
                cx,
                service,
                LoginState::On {
                    name: account.name().to_owned(),
                },
            );
            state.wake();
            Ok(())
        }
        Err(error) => {
            fail_login(cx, state, service, error.clone()).await;
            Err(error)
        }
    }
}

/// Opens the browser for Last.fm and polls until the user agreed, or the token is gone.
fn start_waiting(cx: &EngineCx, state: &Arc<State>, client: LastFm, token: String) -> Result<(), CoreError> {
    let url = client.auth_url(&token)?;
    state.cancel_poll();
    let generation = state.generation();
    set_login(cx, LoginService::LastFm, LoginState::Waiting { url: url.clone() });
    cx.request(UiRequest::Browse { url, ask: false });
    let own = cx.clone();
    let watched = state.clone();
    let handle = cx.spawn(async move {
        let deadline = own.rt.unix_ms().saturating_add(LOGIN_TIMEOUT_MS);
        loop {
            tokio::select! {
                biased;
                () = own.stopping() => return,
                () = own.rt.sleep_ms(LOGIN_POLL_MS) => {}
            }
            if watched.generation() != generation {
                return;
            }
            match client.session(&token).await {
                Ok(Some(account)) => {
                    if watched.generation() != generation {
                        return;
                    }
                    match store_account(&own, LoginService::LastFm, &account).await {
                        Ok(()) => {
                            watched.set_account(LoginService::LastFm, Some(account.clone()));
                            watched.resume(LoginService::LastFm);
                            set_login(
                                &own,
                                LoginService::LastFm,
                                LoginState::On {
                                    name: account.name().to_owned(),
                                },
                            );
                        }
                        Err(error) => {
                            watched.pause(LoginService::LastFm);
                            set_login(&own, LoginService::LastFm, LoginState::Failed { error: error.clone() });
                            tracing::warn!(code = ?error.code, "the Last.fm login could not be saved");
                        }
                    }
                    watched.wake();
                    return;
                }
                Ok(None) => {
                    if own.rt.unix_ms() >= deadline {
                        if watched.generation() == generation {
                            let error =
                                CoreError::new(ErrorCode::Timeout, "the Last.fm login was not approved in time");
                            watched.pause(LoginService::LastFm);
                            set_login(&own, LoginService::LastFm, LoginState::Failed { error });
                            watched.wake();
                        }
                        return;
                    }
                }
                Err(error) => {
                    if watched.generation() != generation {
                        return;
                    }
                    watched.pause(LoginService::LastFm);
                    set_login(&own, LoginService::LastFm, LoginState::Failed { error: error.clone() });
                    tracing::warn!(code = ?error.code, "the Last.fm login failed");
                    watched.wake();
                    return;
                }
            }
        }
    });
    state.set_poll(Some(handle));
    Ok(())
}

async fn store_account(cx: &EngineCx, service: LoginService, account: &Account) -> Result<(), CoreError> {
    let stored = account.stored()?;
    let secrets = cx.platform.secrets();
    secrets.set(key(service)?, &stored).await
}

async fn fail_login(cx: &EngineCx, state: &State, service: LoginService, error: CoreError) {
    state.set_account(service, None);
    state.pause(service);
    let secrets = cx.platform.secrets();
    if let Ok(key) = key(service)
        && let Err(removal) = secrets.delete(key).await
    {
        tracing::warn!(code = ?removal.code, "a login could not be removed from the keychain");
    }
    set_login(cx, service, LoginState::Failed { error });
    state.wake();
}

/// The service refused the saved login while scrobbling: stop sending and ask the user to sign in again.
pub(super) async fn refused(cx: &EngineCx, state: &State, service: LoginService, error: CoreError) {
    state.set_account(service, None);
    state.pause(service);
    let secrets = cx.platform.secrets();
    if let Ok(key) = key(service)
        && let Err(removal) = secrets.delete(key).await
    {
        tracing::warn!(code = ?removal.code, "a refused login could not be removed from the keychain");
    }
    set_login(cx, service, LoginState::Failed { error });
    let mut alert = notice(NoticeLevel::Warning, "scrobble.login-again");
    alert.args.insert("service".to_owned(), label(service).to_owned());
    cx.notice(alert);
    state.wake();
    tracing::warn!(
        service = label(service),
        "scrobbling paused until the user signs in again"
    );
}

pub(super) fn set_login(cx: &EngineCx, service: LoginService, login_state: LoginState) {
    cx.slices.settings.update(|slice| {
        if let Some(entry) = slice.logins.iter_mut().find(|entry| entry.service == service) {
            entry.state = login_state;
        } else {
            slice.logins.push(LoginStatus {
                service,
                state: login_state,
            });
            slice.logins.sort_by_key(|entry| entry.service);
        }
    });
}

pub(super) fn label(service: LoginService) -> &'static str {
    match service {
        LoginService::ListenBrainz => "ListenBrainz",
        LoginService::LastFm => "Last.fm",
        _ => "service",
    }
}

fn key(service: LoginService) -> Result<&'static str, CoreError> {
    match service {
        LoginService::ListenBrainz => Ok(LISTENBRAINZ_KEY),
        LoginService::LastFm => Ok(LASTFM_KEY),
        _ => Err(CoreError::new(ErrorCode::Unsupported, "this service has no login here")),
    }
}
