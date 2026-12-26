//! One origin for the page and the two limited proxies.

mod config;
mod host;
mod proxy;
mod rooms;

use axum::{Json, Router, middleware, routing::get};
pub use config::Config;

pub fn router(config: Config) -> Result<Router, &'static str> {
    au_net::http::install_crypto_provider();
    let policy = host::policy(&config)?;
    let proxies = proxy::routes(&config)?;
    let settings = config.settings;
    Ok(Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/aurestia.json", get(move || async move { Json(settings) }))
        .fallback(get(host::file))
        .with_state(host::files(config.web_dir))
        .merge(proxies)
        .layer(middleware::from_fn_with_state(policy, host::headers)))
}
