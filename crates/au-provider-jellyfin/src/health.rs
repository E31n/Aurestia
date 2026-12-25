//! Whether the server is Jellyfin, new enough and lets this user in.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::platform::Service;
use au_contracts::provider::{Health, MediaProvider};
use au_net::http::Request;

use crate::JellyfinProvider;
use crate::dto::PublicSystemInfo;
use crate::invalid;

const MIN_VERSION: (u32, u32) = (10, 11);

pub(crate) async fn health(provider: &JellyfinProvider) -> Result<Health, CoreError> {
    let started = provider.rt.mono_ms();
    let url = provider.url_for(&["System", "Info", "Public"])?;
    let request = Request::get(url, Service::Source(provider.id));
    let response = match provider.get_response(request).await {
        Ok(response) => response,
        Err(error) if matches!(&error.code, ErrorCode::NotFound) => return Err(invalid_server(provider.id)),
        Err(error) => return Err(error),
    };
    let info: PublicSystemInfo = serde_json::from_slice(&response.body).map_err(|_| invalid_server(provider.id))?;
    let (server_name, version) = check_info(provider.id, &info)?;
    let auth = provider.auth_info().await?;
    let _ = provider.current_user_id(&auth.token).await?;
    let elapsed = provider.rt.mono_ms().saturating_sub(started);
    Ok(Health {
        latency_ms: u32::try_from(elapsed).unwrap_or(u32::MAX),
        server_name,
        server_version: Some(version),
        capabilities: provider.capabilities(),
        warning: None,
    })
}

fn check_info(id: SourceId, info: &PublicSystemInfo) -> Result<(String, String), CoreError> {
    let product = info
        .product_name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(product) = product
        && !product.to_ascii_lowercase().contains("jellyfin")
    {
        return Err(invalid_server(id));
    }
    let server_name = info
        .server_name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| invalid_server(id))?;
    let version = info
        .version
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| invalid_server(id))?;
    let parsed = parse_version(&version).ok_or_else(|| invalid(id, "could not read the Jellyfin server version"))?;
    if parsed < MIN_VERSION {
        let error = CoreError::new(
            ErrorCode::Unsupported,
            "this Jellyfin server is too old (10.11 or newer is needed)",
        );
        return Err(error.from_source(id));
    }
    Ok((server_name, version))
}

fn parse_version(text: &str) -> Option<(u32, u32)> {
    let core = text.trim().trim_start_matches('v').split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    Some((major, minor))
}

fn invalid_server(id: SourceId) -> CoreError {
    invalid(id, "the server did not answer like Jellyfin")
}
