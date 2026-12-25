//! Logging in once and keeping only the token.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::platform::{Secret, Service};
use au_net::http::{Body, Method, Net, Request, Retry};

use crate::JellyfinProvider;
use crate::client::{MAX_JSON_BYTES, attach, endpoint};
use crate::config::Config;
use crate::dto::{AuthenticationResult, LoginRequest, UserDto};
use crate::invalid;

#[derive(Clone)]
pub struct Login {
    pub token: Secret,
    pub user_id: String,
}

pub(crate) struct AuthInfo {
    pub(crate) token: Secret,
    pub(crate) user_id: String,
}

impl JellyfinProvider {
    pub(crate) async fn auth_info(&self) -> Result<AuthInfo, CoreError> {
        let mut state = self.auth.lock().await;
        if let Some(token) = state.token.clone() {
            let user_id = match state.user_id.clone() {
                Some(user_id) => user_id,
                None => {
                    let user_id = self.current_user_id(&token).await?;
                    state.user_id = Some(user_id.clone());
                    user_id
                }
            };
            return Ok(AuthInfo { token, user_id });
        }
        let password = state.password.clone().ok_or_else(|| {
            CoreError::new(ErrorCode::Unauthorized, "this Jellyfin source has no password or token")
                .from_source(self.id)
        })?;
        let login = perform_login(&self.config, self.id, &password, self.net.as_ref()).await?;
        state.password = None;
        state.token = Some(login.token.clone());
        state.user_id = Some(login.user_id.clone());
        Ok(AuthInfo {
            token: login.token,
            user_id: login.user_id,
        })
    }

    pub(crate) async fn current_user_id(&self, token: &Secret) -> Result<String, CoreError> {
        let url = self.url_for(&["Users", "Me"])?;
        let user: UserDto = self.get_json(url, Some(token)).await?;
        user.id
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
            .ok_or_else(|| invalid(self.id, "Jellyfin did not return the user"))
    }
}

pub(crate) async fn perform_login(
    config: &Config,
    id: SourceId,
    password: &Secret,
    net: &Net,
) -> Result<Login, CoreError> {
    let username = config
        .username
        .as_deref()
        .ok_or_else(|| invalid(id, "a Jellyfin login needs a user name"))?;
    let url = endpoint(&config.base, id, &["Users", "AuthenticateByName"])?;
    let body = LoginRequest {
        username,
        pw: password.expose(),
    };
    let bytes = serde_json::to_vec(&body)
        .map_err(|_| CoreError::new(ErrorCode::Internal, "could not encode the Jellyfin login").from_source(id))?;
    let mut request = Request::new(Method::Post, url, Service::Source(id));
    request.headers.insert("content-type", "application/json");
    request.headers.insert("authorization", config.authorization(None));
    request.body = Body::bytes(bytes);
    request.retry = Retry::NONE;
    request.max_bytes = Some(MAX_JSON_BYTES);
    let response = net.send(request).await.map_err(|error| attach(error, id))?;
    let result: AuthenticationResult = response
        .json()
        .map_err(|_| invalid(id, "the server did not answer like Jellyfin"))?;
    let token = result
        .access_token
        .map(|token| token.trim().to_owned())
        .filter(|token| !token.is_empty())
        .ok_or_else(|| invalid(id, "Jellyfin did not return a token"))?;
    let user_id = result
        .user
        .and_then(|user| user.id)
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty())
        .ok_or_else(|| invalid(id, "Jellyfin did not return the user"))?;
    Ok(Login {
        token: Secret::new(token),
        user_id,
    })
}
