//! The same address and options go to the connection test, the store and the factory.

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::platform::{Secret, Service};
use au_contracts::provider::{MediaProvider, SourceConfig, SourceKind};
use au_net::http::is_public_ip;
use url::{Host, Url};

use crate::spine::EngineCx;

pub(super) const WARNING: &str = "sources.insecure";

pub(super) fn key(id: SourceId) -> String {
    format!("source:{}", id.0)
}

fn invalid() -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, "invalid source address or options")
}

/// No credentials embedded in an address or in provider options. Subsonic's apiKey is a
/// switch for how to use the secret, never the key itself.
pub(super) fn clean(config: &mut SourceConfig) -> Result<bool, CoreError> {
    if !config.options.is_null() {
        for (name, value) in config.options.as_object().ok_or_else(invalid)? {
            let valid = match name.as_str() {
                "roots" if config.kind == SourceKind::Local => value.as_array().is_some_and(|roots| {
                    roots.iter().all(|root| {
                        root.as_object().is_some_and(|fields| fields.len() == 2)
                            && root["id"].as_str().is_some_and(|id| !id.is_empty())
                            && root["path"].as_str().is_some_and(|path| !path.is_empty())
                    })
                }),
                "opened" if config.kind == SourceKind::Local => value.is_boolean(),
                "libraryIds" => config.library_ids().is_ok(),
                "plugin" if config.kind == SourceKind::HttpPlugin => value.is_string(),
                "apiKey" if config.kind == SourceKind::Subsonic => value.is_boolean(),
                "userId" if config.kind == SourceKind::Jellyfin => value.is_string(),
                "certificateSha256" if config.kind != SourceKind::Local => value.is_string(),
                _ => false,
            };
            if !valid {
                return Err(invalid());
            }
        }
    }
    if config.kind == SourceKind::Local {
        config.base_url = None;
        return Ok(false);
    }
    let raw = config.base_url.as_deref().ok_or_else(invalid)?.trim();
    let url = if raw.contains("://") {
        Url::parse(raw)
    } else {
        Url::parse(&format!("https://{raw}"))
    }
    .map_err(|_| invalid())?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    let home = match url.host().ok_or_else(invalid)? {
        Host::Domain(name) => {
            let name = name.trim_end_matches('.');
            name == "localhost"
                || name.ends_with(".localhost")
                || name.ends_with(".local")
                || name.ends_with(".home.arpa")
        }
        Host::Ipv4(ip) => !is_public_ip(ip.into()),
        Host::Ipv6(ip) => !is_public_ip(ip.into()),
    };
    let base = url.as_str().trim_end_matches('/');
    let path = url.path().trim_end_matches('/');
    let base = if path.ends_with("/rest") || path.ends_with("/web") {
        base.rsplit_once('/')
            .map_or(base, |(prefix, _)| prefix)
            .trim_end_matches('/')
    } else {
        base
    };
    config.base_url = Some(base.to_owned());
    Ok(url.scheme() == "http" && !home)
}

pub(super) fn build(
    cx: &EngineCx,
    config: &SourceConfig,
    secret: Option<Secret>,
) -> Result<Arc<dyn MediaProvider>, CoreError> {
    let factory = cx
        .factories
        .get(&config.kind)
        .ok_or_else(|| CoreError::new(ErrorCode::Unsupported, "no factory for this source"))?;
    let provider = factory.build(config.clone(), secret)?;
    if provider.source() != config.id {
        return Err(CoreError::new(
            ErrorCode::Internal,
            "provider belongs to another source",
        ));
    }
    Ok(provider)
}

fn pin(config: &SourceConfig) -> Option<(String, &str)> {
    let pin = config.options["certificateSha256"].as_str()?;
    let url = Url::parse(config.base_url.as_deref()?).ok()?;
    Some((url.host_str()?.to_owned(), pin))
}

/// A provider can register a pin while it is being built. On rollback or replacement, only
/// revoke a pin if the source that stays does not rely on it too.
pub(super) fn revoke(cx: &EngineCx, config: &SourceConfig, keep: Option<&SourceConfig>) {
    if let Ok(net) = cx.net()
        && let Some((host, fingerprint)) = pin(config)
        && keep
            .and_then(pin)
            .is_none_or(|(other, value)| other != host || value != fingerprint)
    {
        net.certificates()
            .revoke(&Service::Source(config.id), &host, fingerprint);
    }
}

/// Keep structured errors (including certificate fingerprints), never arbitrary diagnostic
/// strings from a provider or credential store.
pub(super) fn safe(mut error: CoreError) -> CoreError {
    error.message = "source operation failed".into();
    error
}

/// A keychain entry belongs to the saved endpoint and login. Never let an
/// edited address, account, plugin or certificate pin inherit that credential.
pub(super) fn check_identity(saved: &SourceConfig, next: &SourceConfig) -> Result<(), CoreError> {
    if saved.kind != next.kind
        || saved.base_url != next.base_url
        || saved.username != next.username
        || ["plugin", "userId", "apiKey", "certificateSha256"]
            .iter()
            .any(|key| saved.options[*key] != next.options[*key])
    {
        return Err(CoreError::new(
            ErrorCode::Unauthorized,
            "enter credentials for the new server or account",
        ));
    }
    Ok(())
}
