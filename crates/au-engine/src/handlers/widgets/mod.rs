//! Keep package I/O on the intent side. One listener owns all mounted widgets and their pending work.

mod data;
mod driver;
mod packages;
mod packs;
mod pictures;
mod sounds;

use std::sync::{Arc, OnceLock};

use au_contracts::engine::{NoticeLevel, Query, QueryResult, WidgetIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::HomeDoc;
use au_contracts::rt::TaskHandle;
use au_contracts::widget::{WidgetInfo, WidgetReview};
use au_widgets::catalog::{self, Resolved};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use self::data::Data;
use crate::spine::{EngineCx, notice, unfilled};

enum Change {
    Intent(WidgetIntent),
    First(Arc<HomeDoc>),
    Review(Option<Box<WidgetReview>>),
    Register(Box<WidgetInfo>, Value),
    Remove(String),
}

struct Command {
    change: Change,
    reply: oneshot::Sender<Result<(), CoreError>>,
}

#[derive(Default)]
struct Inbox(OnceLock<mpsc::UnboundedSender<Command>>);

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let (tx, rx) = mpsc::unbounded_channel();
    cx.state::<Inbox>().0.set(tx).ok()?;
    let own = cx.clone();
    let hold = cx.hold();
    Some(cx.spawn(async move {
        driver::run(own, rx, hold).await;
    }))
}

impl EngineCx {
    async fn change_widgets(&self, change: Change) -> Result<(), CoreError> {
        let inbox = self.state::<Inbox>();
        let Some(tx) = inbox.0.get() else { return unfilled() };
        let (reply, done) = oneshot::channel();
        let stopped = || CoreError::new(ErrorCode::Cancelled, "widget host stopped");
        tx.send(Command { change, reply }).map_err(|_| stopped())?;
        done.await.map_err(|_| stopped())?
    }

    pub(crate) async fn first_frames(&self, doc: &HomeDoc) {
        // Home can also be used on its own, and must survive a failed widget host.
        if self.state::<Inbox>().0.get().is_some() {
            let _ = self.change_widgets(Change::First(Arc::new(doc.clone()))).await;
        }
    }

    pub(crate) fn widget_effect(&self, effect: Resolved) {
        match effect {
            Resolved::Intent(intent) => self.dispatch(intent),
            Resolved::Screen(request) => self.request(request),
        }
    }

    pub(crate) fn review_replaced(&self) {
        self.notice(notice(NoticeLevel::Info, "widgets.review-replaced"));
    }

    pub(crate) fn widget_data(&self) -> Arc<dyn catalog::AppData> {
        Data::shared(self)
    }
}

pub(crate) async fn handle(cx: &EngineCx, intent: WidgetIntent) -> Result<(), CoreError> {
    match intent {
        WidgetIntent::Mount { .. }
        | WidgetIntent::Unmount { .. }
        | WidgetIntent::Press { .. }
        | WidgetIntent::Preview { .. } => cx.change_widgets(Change::Intent(intent)).await,
        _ => packages::change(cx, intent).await,
    }
}

pub(crate) async fn answer(cx: &EngineCx, query: Query) -> Result<QueryResult, CoreError> {
    match query {
        Query::WidgetCatalog => Ok(QueryResult::WidgetCatalog(catalog::catalog(cx.widget_data().as_ref()))),
        Query::WidgetManifest { id } => Ok(QueryResult::WidgetManifest(packages::manifest(cx, &id.0).await?)),
        _ => unfilled(),
    }
}
