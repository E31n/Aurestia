//! Turns `PlayStarted` and `PlayEnded` into now-playing notices and outbox entries.

use std::pin::pin;
use std::sync::Arc;

use au_contracts::engine::LoginService;
use au_contracts::ids::{SourceId, TrackId, UnixMs, VersionId};
use au_contracts::model::Track;
use au_contracts::provider::{Capabilities, Providers};
use au_contracts::rt::BoxFut;
use au_scrobble::{LASTFM_LANE, LISTENBRAINZ_LANE, LastFm, ListenBrainz, Play, Queue, ScrobbleRule, ServerPlay};
use au_store::library::LibraryRepo;
use tokio::sync::mpsc;

use super::keys;
use super::login;
use super::state::State;
use crate::spine::{EngineCx, Event, Hold};

/// Now-playing goes out once the song has really gone on for this long.
pub const NOW_PLAYING_AFTER_MS: u64 = 5_000;

struct Song {
    play: Play,
    source: SourceId,
    item: String,
}

struct Announcement {
    listen: Play,
    delay: BoxFut<'static, ()>,
}

async fn due(next: &mut Option<Announcement>) {
    match next {
        Some(next) => next.delay.as_mut().await,
        None => std::future::pending().await,
    }
}

pub(super) async fn run(
    cx: EngineCx,
    state: Arc<State>,
    queue: Queue,
    mut events: mpsc::UnboundedReceiver<Event>,
    hold: Hold,
) {
    login::restore(&cx, &state).await;
    drop(hold);
    state.wake();
    let mut now_playing: Option<Announcement> = None;
    let mut last_ended: Option<u64> = None;
    let mut audience = None;
    let mut stopping = pin!(cx.stopping());
    loop {
        tokio::select! {
            biased;
            () = &mut stopping => break,
            event = events.recv() => {
                let Some(event) = event else { break };
                match event {
                    Event::PlayStarted { play, track, version, at } => {
                        audience = Some((play, Audience::capture(&state)));
                        now_playing = started(&cx, play, track, version, at).await;
                    }
                    event @ Event::PlayEnded { play, .. } => {
                        if now_playing.as_ref().is_some_and(|next| next.listen.play == play) {
                            now_playing = None;
                        }
                        if last_ended.is_some_and(|seen| play <= seen) {
                            continue;
                        }
                        last_ended = Some(play);
                        let recipients = audience.as_ref().filter(|(id, _)| *id == play)
                            .map(|(_, a)| a.clone()).unwrap_or_default();
                        if ended(&cx, &queue, event, recipients).await {
                            state.wake();
                        }
                    }
                    _ => {}
                }
            }
            () = due(&mut now_playing) => {
                if let Some(next) = now_playing.take()
                    && let Some((_, recipients)) = &audience
                {
                    now_playing_send(&cx, &state, next.listen, recipients.clone());
                }
            }
        }
    }
}

async fn started(cx: &EngineCx, play: u64, track: TrackId, version: VersionId, at: UnixMs) -> Option<Announcement> {
    let settings = cx.slices.settings.get();
    let lastfm = settings.scrobble_lastfm() && keys::of(cx).get().is_some();
    if settings.privacy_offline_only() || (!settings.scrobble_listenbrainz() && !lastfm) {
        return None;
    }
    let delay = cx.rt.sleep_ms(NOW_PLAYING_AFTER_MS);
    let song = load_song(cx, track, version, at, play).await?;
    Some(Announcement {
        listen: song.play,
        delay,
    })
}

#[derive(Default, Clone)]
struct Audience {
    lb: Option<String>,
    fm: Option<String>,
}
impl Audience {
    fn capture(state: &State) -> Self {
        let name = |service| {
            state
                .account(service)
                .filter(|_| !state.is_paused(service))
                .map(|a| a.name().to_owned())
        };
        Self {
            lb: name(LoginService::ListenBrainz),
            fm: name(LoginService::LastFm),
        }
    }
}

/// Whether something waits to be sent now.
async fn ended(cx: &EngineCx, queue: &Queue, event: Event, recipients: Audience) -> bool {
    let Event::PlayEnded {
        play,
        track,
        version,
        started_at,
        heard_ms,
        ..
    } = event
    else {
        return false;
    };
    let Ok(db) = cx.db() else { return false };
    let full = match LibraryRepo::new(db.clone()).track(track).await {
        Ok(track) => track,
        Err(error) => {
            tracing::debug!(track = track.0, code = ?error.code, "a played song is no longer in the library");
            return false;
        }
    };
    if !ScrobbleRule::new(full.duration_ms).counts(heard_ms) {
        tracing::debug!(track = track.0, heard_ms, "a play did not count");
        return false;
    }
    let Some(song) = song_of(&full, version, started_at, play) else {
        return false;
    };
    let settings = cx.slices.settings.get();
    let offline = settings.privacy_offline_only();
    let now = cx.rt.unix_ms();
    let mut queued = false;
    let state = super::state::of(cx);
    if !offline
        && settings.scrobble_listenbrainz()
        && !state.is_paused(LoginService::ListenBrainz)
        && let Some(account) = state.account(LoginService::ListenBrainz)
        && recipients.lb.as_deref() == Some(account.name())
    {
        match queue
            .push_play(
                &super::account_lane(LISTENBRAINZ_LANE, &account),
                song.play.clone(),
                now,
            )
            .await
        {
            Ok(_) => queued = true,
            Err(error) => tracing::warn!(code = ?error.code, "a ListenBrainz listen could not be queued"),
        }
    }
    if !offline
        && settings.scrobble_lastfm()
        && keys::of(cx).get().is_some()
        && !state.is_paused(LoginService::LastFm)
        && let Some(account) = state.account(LoginService::LastFm)
        && recipients.fm.as_deref() == Some(account.name())
    {
        match queue
            .push_play(&super::account_lane(LASTFM_LANE, &account), song.play.clone(), now)
            .await
        {
            Ok(_) => queued = true,
            Err(error) => tracing::warn!(code = ?error.code, "a Last.fm scrobble could not be queued"),
        }
    }
    if let Some(provider) = cx.providers.get(song.source)
        && provider.capabilities().contains(Capabilities::REPORT)
    {
        let report = ServerPlay {
            play,
            source: song.source,
            item: song.item,
            started_at,
            heard_ms,
            duration_ms: full.duration_ms,
        };
        match queue.push_server(report, now).await {
            Ok(_) => queued = true,
            Err(error) => tracing::warn!(code = ?error.code, "a server scrobble could not be queued"),
        }
    }
    queued
}

async fn load_song(cx: &EngineCx, track: TrackId, version: VersionId, at: UnixMs, play: u64) -> Option<Song> {
    let db = cx.db().ok()?.clone();
    let full = LibraryRepo::new(db).track(track).await.ok()?;
    song_of(&full, version, at, play)
}

fn song_of(track: &Track, version: VersionId, started_at: UnixMs, play: u64) -> Option<Song> {
    let found = track.versions.iter().find(|candidate| candidate.id == version)?;
    let title = if found.title.is_empty() {
        track.title.clone()
    } else {
        found.title.clone()
    };
    let mut artist = track
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if artist.is_empty() {
        artist = "Unknown Artist".to_owned();
    }
    let album = found
        .album
        .as_ref()
        .or(track.album.as_ref())
        .map(|album| album.title.clone())
        .filter(|title| !title.is_empty());
    Some(Song {
        play: Play {
            play,
            title,
            artist,
            album,
            duration_ms: track.duration_ms,
            started_at,
        },
        source: found.source,
        item: found.item.clone(),
    })
}

fn now_playing_send(cx: &EngineCx, state: &Arc<State>, listen: Play, recipients: Audience) {
    let own = cx.clone();
    let watched = state.clone();
    cx.spawn(async move {
        let settings = own.slices.settings.get();
        if settings.privacy_offline_only() {
            return;
        }
        let Ok(net) = own.net() else {
            return;
        };
        let net = net.clone();
        if settings.scrobble_listenbrainz()
            && !watched.is_paused(LoginService::ListenBrainz)
            && let Some(account) = watched.account(LoginService::ListenBrainz)
            && recipients.lb.as_deref() == Some(account.name())
            && let Err(error) = ListenBrainz::new(net.clone())
                .playing_now(account.secret(), &listen)
                .await
        {
            tracing::debug!(code = ?error.code, "a ListenBrainz now playing notice failed");
        }
        if settings.scrobble_lastfm()
            && !watched.is_paused(LoginService::LastFm)
            && let Some(app) = keys::of(&own).get()
            && let Some(account) = watched.account(LoginService::LastFm)
            && recipients.fm.as_deref() == Some(account.name())
            && let Err(error) = LastFm::new(app, net.clone())
                .update_now_playing(account.secret(), &listen)
                .await
        {
            tracing::debug!(code = ?error.code, "a Last.fm now playing notice failed");
        }
    })
    .detach();
}
