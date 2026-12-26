//! The small server for the browser app, art and connected devices.

use std::{env, net::SocketAddr, process::ExitCode};

use aurestia_relay::{Config, router};
use tokio::{net::TcpListener, signal};

#[tokio::main]
async fn main() -> ExitCode {
    // Never let transport diagnostics print private URLs, even when RUST_LOG is set.
    tracing_subscriber::fmt().with_env_filter("aurestia_relay=info").init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            tracing::error!("{message}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), &'static str> {
    let config = Config::parse(env::args().skip(1), |name| env::var(name).ok())?;
    let addr = config.listen;
    let app = router(config)?;
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|_| "cannot bind the relay listener")?;
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown())
        .await
        .map_err(|_| "relay stopped unexpectedly")
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = terminate.recv() => {},
            }
            return;
        }
    }
    let _ = signal::ctrl_c().await;
}
