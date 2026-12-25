//! NetworkManager over the system bus on Linux.

use std::pin::Pin;
use std::sync::Arc;
use std::task::Poll;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::{BoxFut, Runtime};
use tokio::sync::OnceCell;
use zbus::Connection;
use zbus::Proxy;
use zbus::export::futures_core::Stream;
use zbus::proxy::PropertyStream;

use super::{Notifier, Status, Subscription, System};

const SERVICE: &str = "org.freedesktop.NetworkManager";
const PATH: &str = "/org/freedesktop/NetworkManager";
const IFACE: &str = "org.freedesktop.NetworkManager";

/// NetworkManager states for connected-local and above have a route.
const CONNECTED_LOCAL: u32 = 50;
const STATE_UNKNOWN: u32 = 0;

const METERED_YES: u32 = 1;
const METERED_NO: u32 = 2;
const METERED_GUESS_YES: u32 = 3;
const METERED_GUESS_NO: u32 = 4;

pub(super) struct Native {
    runtime: Arc<dyn Runtime>,
    connection: OnceCell<Connection>,
}

impl Native {
    pub(super) fn new(runtime: Arc<dyn Runtime>) -> Self {
        Self {
            runtime,
            connection: OnceCell::new(),
        }
    }

    async fn connection(&self) -> Option<Connection> {
        self.connection
            .get_or_try_init(|| async { Connection::system().await.map_err(|_| ()) })
            .await
            .ok()
            .cloned()
    }

    async fn query(&self) -> Status {
        let Some(connection) = self.connection().await else {
            return Status::Unknown;
        };
        let opened: Result<Proxy<'static>, _> = Proxy::new_owned(connection, SERVICE, PATH, IFACE).await;
        let Ok(proxy) = opened else {
            return Status::Unknown;
        };
        let Ok(state) = proxy.get_property::<u32>("State").await else {
            return Status::Unknown;
        };
        if state == STATE_UNKNOWN {
            return Status::Unknown;
        }
        if state < CONNECTED_LOCAL {
            return Status::Offline;
        }
        let Ok(metered) = proxy.get_property::<u32>("Metered").await else {
            return Status::Unknown;
        };
        match metered {
            METERED_YES | METERED_GUESS_YES => Status::Metered,
            METERED_NO | METERED_GUESS_NO => Status::Unmetered,
            _ => Status::Unknown,
        }
    }
}

impl System for Native {
    fn state(&self) -> BoxFut<'_, Status> {
        Box::pin(async move { self.query().await })
    }

    fn subscribe(&self, notify: Notifier) -> BoxFut<'_, Result<Subscription, CoreError>> {
        Box::pin(async move {
            let connection = self
                .connection()
                .await
                .ok_or_else(|| CoreError::new(ErrorCode::Internal, "the system bus is not reachable"))?;
            let proxy: Proxy<'static> = Proxy::new_owned(connection, SERVICE, PATH, IFACE)
                .await
                .map_err(|_| CoreError::new(ErrorCode::Internal, "cannot watch NetworkManager"))?;
            let mut state: PropertyStream<'static, u32> = proxy.receive_property_changed("State").await;
            let mut metered: PropertyStream<'static, u32> = proxy.receive_property_changed("Metered").await;
            let runtime = Arc::clone(&self.runtime);
            let task = runtime.spawn(
                "network-watch",
                Box::pin(async move {
                    let _proxy = proxy;
                    loop {
                        let alive = tokio::select! {
                            more = next_change(&mut state) => more,
                            more = next_change(&mut metered) => more,
                        };
                        if !alive {
                            break;
                        }
                        notify.notify();
                    }
                }),
            );
            Ok(Subscription::new(move || drop(task)))
        })
    }
}

async fn next_change<T: Unpin>(stream: &mut PropertyStream<'_, T>) -> bool {
    std::future::poll_fn(|cx| match Pin::new(&mut *stream).poll_next(cx) {
        Poll::Ready(Some(_)) => Poll::Ready(true),
        Poll::Ready(None) => Poll::Ready(false),
        Poll::Pending => Poll::Pending,
    })
    .await
}
