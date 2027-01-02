//! The lobby owns its document, history and subscriptions in one listener. A command
//! finishes after publication so the engine drains pending edits before shutdown.

mod actions;
mod documents;
mod pictures;
mod skins;

use std::future::pending;
use std::pin::pin;
use std::sync::{Arc, OnceLock};

use au_contracts::engine::{HomeIntent, HomeSlice, Query, QueryResult, SettingsSlice};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{ArtProblem, EditOp, LobbyPreview, Skin, SkinRef};
use au_contracts::ids::PresetId;
use au_contracts::rt::TaskHandle;
use au_store::settings::SettingsRepo;
use tokio::sync::{mpsc, oneshot};

use self::documents::Documents;
use self::pictures::{Choices, Loader, Pictures};
use crate::spine::{EngineCx, Hold, unfilled};

struct Command {
    intent: HomeIntent,
    reply: oneshot::Sender<Result<(), CoreError>>,
}

#[derive(Default)]
struct Inbox(OnceLock<mpsc::UnboundedSender<Command>>);

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    cx.db().ok()?;
    let (tx, rx) = mpsc::unbounded_channel();
    cx.state::<Inbox>().0.set(tx).ok()?;
    let own = cx.clone();
    let hold = cx.hold();
    Some(cx.spawn(async move {
        if let Err(error) = run(&own, rx, hold).await {
            own.report(&error);
        }
    }))
}

pub(crate) async fn handle(cx: &EngineCx, intent: HomeIntent) -> Result<(), CoreError> {
    match intent {
        HomeIntent::Act { action } => {
            actions::act(cx, action);
            return Ok(());
        }
        HomeIntent::Sound { sound } => {
            cx.lobby_sound(sound);
            return Ok(());
        }
        _ => {}
    }
    let inbox = cx.state::<Inbox>();
    let Some(tx) = inbox.0.get() else { return unfilled() };
    let (reply, result) = oneshot::channel();
    let stopped = || CoreError::new(ErrorCode::Cancelled, "the lobby has stopped");
    tx.send(Command { intent, reply }).map_err(|_| stopped())?;
    result.await.map_err(|_| stopped())?
}

pub(crate) async fn answer(cx: &EngineCx, query: Query) -> Result<QueryResult, CoreError> {
    match query {
        // Files enforces the platform's directory boundary, including symlinks on disk.
        Query::Blob { path } => Ok(QueryResult::Bytes(cx.files.read(&path).await?)),
        Query::ExportPack { preset } => Ok(QueryResult::Bytes(cx.export_pack(preset).await?)),
        Query::ArtPreview { link } => {
            let loader = cx.state::<Loader>().0.borrow().clone();
            let result = match loader {
                Some(loader) => loader.preview(&link).await,
                None => Err(ArtProblem::Offline),
            };
            Ok(QueryResult::ArtPreview(result))
        }
        Query::Lobby { preset } => Ok(QueryResult::Lobby(Box::new(lobby(cx, preset).await?))),
        _ => unfilled(),
    }
}

async fn lobby(cx: &EngineCx, preset: PresetId) -> Result<LobbyPreview, CoreError> {
    let home = cx.slices.home.get();
    if home.presets.iter().any(|row| row.id == preset && row.active) {
        return Ok(LobbyPreview {
            doc: (*home.doc).clone(),
            scene: home.scene.clone(),
            hero: home.hero.clone(),
        });
    }
    let doc = SettingsRepo::new(cx.db()?.clone()).preset(preset).await?;
    let hero = doc.hero.as_ref().map(|hero| &hero.art);
    let scene = pictures::small(cx, Some(&doc.scene.art)).await;
    let hero = pictures::small(cx, hero).await;
    Ok(LobbyPreview { doc, scene, hero })
}

impl EngineCx {
    pub(crate) fn art_loader(&self) -> Option<au_net::art::ArtLoader> {
        self.state::<Loader>().0.borrow().clone()
    }

    pub(crate) async fn widget_cover(
        &self,
        id: au_contracts::ids::CoverId,
    ) -> Result<au_contracts::home::ArtState, ArtProblem> {
        pictures::cover_state(self, id).await
    }
}

struct Lobby {
    docs: Documents,
    skins: Arc<Vec<Skin>>,
    pictures: Pictures,
    pending: Option<(au_contracts::home::PackReview, Vec<u8>)>,
}

impl Lobby {
    fn publish(&self, cx: &EngineCx) {
        let mut next = HomeSlice {
            skins: self.skins.clone(),
            pending_import: self.pending.as_ref().map(|(review, _)| review.clone()),
            ..HomeSlice::default()
        };
        self.docs.show(&mut next);
        let old = cx.slices.home.get();
        next.skin = if Arc::ptr_eq(&old.skins, &self.skins) && old.doc.skin.id == next.doc.skin.id {
            old.skin.clone()
        } else {
            skins::selected(&self.skins, &next.doc.skin.id)
        };
        self.pictures.show(&mut next);
        cx.slices.home.set(next);
    }

    fn choose_skin(&mut self, cx: &EngineCx, id: String) -> Result<(), CoreError> {
        let skin = SkinRef {
            id,
            ..self.docs.current().skin.clone()
        };
        self.docs.edit(cx, EditOp::SetSkin { skin })
    }

    async fn command(&mut self, cx: &EngineCx, intent: HomeIntent) -> Result<(), CoreError> {
        let mut retry = false;
        let mut refresh = true;
        match intent {
            HomeIntent::Edit { op } => {
                refresh = !matches!(
                    op,
                    EditOp::MoveTiles { .. } | EditOp::SetMotion { .. } | EditOp::SetSkin { .. }
                );
                self.docs.edit(cx, op)?;
            }
            HomeIntent::Undo => self.docs.step(cx, false),
            HomeIntent::Redo => self.docs.step(cx, true),
            HomeIntent::Apply { preset } => self.docs.select(cx, preset).await?,
            HomeIntent::SaveAs { name } => self.docs.save_as(cx, name).await?,
            HomeIntent::Rename { preset, name } => self.docs.rename(preset, name).await?,
            HomeIntent::Delete { preset } => {
                let doc = self.docs.delete(preset).await?;
                cx.forget_lobby_files(&doc).await?;
            }
            HomeIntent::SaveSkin { skin } => {
                let id = skins::save(cx, &mut self.skins, skin).await?;
                self.choose_skin(cx, id)?;
            }
            HomeIntent::DeleteSkin { id } => {
                skins::delete(cx, &mut self.skins, &id).await?;
                if self.docs.current().skin.id == id {
                    self.choose_skin(cx, SkinRef::default().id)?;
                }
            }
            HomeIntent::ImportPack { file } => {
                self.pending = None;
                self.pending = cx.review_pack(file).await?;
                return Ok(());
            }
            HomeIntent::ConfirmImport {
                review,
                grants,
                allow_hosts,
            } => {
                let Some(snapshot) = self.pending.as_ref().filter(|(current, _)| current.id == review) else {
                    cx.review_replaced();
                    return Ok(());
                };
                self.docs.flush(cx).await?;
                let (id, doc, skin) = cx.confirm_pack(snapshot, &grants, &allow_hosts).await?;
                if let Some(skin) = skin {
                    Arc::make_mut(&mut self.skins).push(skin);
                }
                self.docs.import(id, doc, &snapshot.0.warnings);
                self.pending = None;
            }
            HomeIntent::RetryArt => retry = true,
            _ => return unfilled(),
        }
        if refresh {
            self.pictures.sync(cx, self.docs.current(), retry, false);
        }
        Ok(())
    }
}

async fn run(cx: &EngineCx, mut commands: mpsc::UnboundedReceiver<Command>, hold: Hold) -> Result<(), CoreError> {
    let mut settings = cx.slices.settings.watch();
    let mut playback = cx.slices.playback.watch();
    // Settings has its own startup listener. Check saved privacy before starting any art request.
    let saved = SettingsSlice {
        values: Arc::new(SettingsRepo::new(cx.db()?.clone()).all().await?),
        ..SettingsSlice::default()
    };
    let (tx, mut results) = mpsc::unbounded_channel();
    let mut lobby = Lobby {
        docs: Documents::restore(cx).await?,
        pending: None,
        skins: skins::load(cx).await?,
        pictures: Pictures::new(cx, Choices::from(&saved), tx),
    };
    lobby.pictures.sync(cx, lobby.docs.current(), false, false);
    cx.first_frames(lobby.docs.current()).await;
    cx.show_skin(&lobby.docs.current().skin.id).await;
    lobby.publish(cx);
    drop(hold);

    let mut stopping = pin!(cx.stopping());
    loop {
        tokio::select! {
            biased;
            () = &mut stopping => return lobby.docs.flush(cx).await,
            () = due(cx, lobby.docs.deadline) => {
                if let Err(error) = lobby.docs.flush(cx).await {
                    cx.report(&error);
                }
            }
            Some(command) = commands.recv() => {
                let result = lobby.command(cx, command.intent).await;
                cx.show_skin(&lobby.docs.current().skin.id).await;
                lobby.publish(cx);
                let _ = command.reply.send(result);
                continue;
            }
            Some(message) = results.recv() => {
                if !lobby.pictures.receive(message) {
                    continue;
                }
            }
            Ok(()) = settings.changed() => {
                let choices = Choices::from(&settings.borrow_and_update());
                if !lobby.pictures.configure(cx, choices, lobby.docs.current()) {
                    continue;
                }
            }
            Ok(()) = playback.changed() => {
                if !lobby.pictures.playing(cx, lobby.docs.current()) {
                    continue;
                }
            }
        }
        lobby.publish(cx);
    }
}

async fn due(cx: &EngineCx, deadline: Option<u64>) {
    match deadline {
        Some(at) => cx.rt.sleep_ms(at.saturating_sub(cx.rt.mono_ms())).await,
        None => pending().await,
    }
}
