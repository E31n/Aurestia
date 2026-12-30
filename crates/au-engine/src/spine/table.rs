//! Who is responsible for what: the table "Inside `au-engine`" of `plan/contracts/04-engine.md` as code.

use std::sync::Arc;

use au_contracts::audio::MixPlan;
use au_contracts::engine::{
    ConnectIntent, Intent, LibraryIntent, MixKind, PlaybackIntent, PlaylistIntent, Query, QueryResult, QueueIntent,
    SettingsIntent, SmartRules, TrackFilter, TrackSort,
};
use au_contracts::error::CoreError;
use au_contracts::ids::{TrackId, VersionId};
use au_contracts::model::Track;
use au_contracts::provider::StreamSource;
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync, TaskHandle};

use super::ask::Library;
use super::cx::EngineCx;
use super::part::{Domain, Part};
use super::{system, unfilled};
use crate::handlers::{
    automix, connect, covers, discovery, downloads, home, library, lyrics, playback, playlists, practice, queue,
    queues, scrobble, settings, sound, sources, theme, together, widgets,
};
use crate::{policy, query, session};

/// Who carries out an intent, and in which domain. `None`: this app does not know it.
pub(super) fn owner(intent: &Intent) -> Option<(Domain, Part)> {
    Some(match intent {
        Intent::Playback(
            PlaybackIntent::SetLoop { .. } | PlaybackIntent::Sleep { .. } | PlaybackIntent::StopAfterCurrent { .. },
        )
        | Intent::Library(LibraryIntent::SetTrim { .. }) => (Domain::Player, Part::Practice),
        Intent::Playback(_) => (Domain::Player, Part::Playback),
        Intent::Queue(
            QueueIntent::Switch { .. }
            | QueueIntent::Create { .. }
            | QueueIntent::Rename { .. }
            | QueueIntent::Delete { .. },
        ) => (Domain::Player, Part::Queues),
        Intent::Queue(_) => (Domain::Player, Part::Queue),
        Intent::Library(_) => (Domain::Library, Part::Library),
        Intent::Playlist(PlaylistIntent::SaveSmart { .. }) => (Domain::Playlists, Part::Discovery),
        Intent::Playlist(_) => (Domain::Playlists, Part::Playlists),
        Intent::Source(_) => (Domain::Sources, Part::Sources),
        Intent::Lyrics(_) => (Domain::Lyrics, Part::Lyrics),
        Intent::Theme(_) => (Domain::Theme, Part::Theme),
        Intent::Home(_) => (Domain::Home, Part::Home),
        Intent::Widget(_) => (Domain::Widgets, Part::Widgets),
        Intent::Download(_) => (Domain::Downloads, Part::Downloads),
        Intent::Settings(SettingsIntent::Login { .. } | SettingsIntent::Logout { .. }) => {
            (Domain::Settings, Part::Scrobble)
        }
        Intent::Settings(_) => (Domain::Settings, Part::Settings),
        Intent::Sound(_) => (Domain::Sound, Part::Sound),
        Intent::Connect(
            ConnectIntent::CreateRoom { .. }
            | ConnectIntent::JoinRoom { .. }
            | ConnectIntent::LeaveRoom
            | ConnectIntent::SetRoom { .. },
        ) => (Domain::Connect, Part::Together),
        Intent::Connect(_) => (Domain::Connect, Part::Connect),
        _ => return None,
    })
}

/// Who answers a question.
pub(super) fn answerer(query: &Query) -> Part {
    match query {
        Query::ExportPreferences | Query::PreviewRestore { .. } => Part::Settings,
        Query::Queue { .. } => Part::Queue,
        Query::PluginCatalog { .. }
        | Query::TestSource { .. }
        | Query::SourceLibraries { .. }
        | Query::ArtistBio { .. }
        | Query::SearchSource { .. }
        | Query::RemoteCover { .. } => Part::Sources,
        Query::Mixes
        | Query::Waveform { .. }
        | Query::Tracks {
            filter: TrackFilter::Rules(_),
            ..
        } => Part::Discovery,
        Query::Headphones { .. } => Part::Sound,
        Query::ArtPreview { .. } | Query::Lobby { .. } | Query::ExportPack { .. } | Query::Blob { .. } => Part::Home,
        Query::WidgetCatalog | Query::WidgetManifest { .. } => Part::Widgets,
        Query::Canvas { .. } => Part::Canvas,
        _ => Part::Query,
    }
}

/// How the engine reaches its modules, and how they reach each other. `cx` always belongs to the module that is called.
///
/// As it stands, every method calls what the modules have filled in. A test replaces the ones it needs and leaves the
/// rest to [`Filled`].
pub trait Modules: MaybeSend + MaybeSync + 'static {
    /// Once for every [`Part`], in their order.
    fn start(&self, cx: &EngineCx) -> Option<TaskHandle> {
        start(cx)
    }

    fn handle(&self, cx: EngineCx, intent: Intent) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin(handle(cx, intent))
    }

    fn answer(&self, cx: EngineCx, query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        Box::pin(answer(cx, query))
    }

    // The rest is behind the methods of `EngineCx` with the same names.

    fn library(&self, cx: &EngineCx) -> Arc<dyn Library> {
        library::songs(cx)
    }

    fn plan<'a>(&'a self, cx: &'a EngineCx, current: &'a Track, next: &'a Track) -> BoxFut<'a, Option<MixPlan>> {
        Box::pin(automix::plan(cx, current, next))
    }

    fn local<'a>(&'a self, cx: &'a EngineCx, version: VersionId) -> BoxFut<'a, Option<StreamSource>> {
        Box::pin(downloads::local(cx, version))
    }

    fn more<'a>(&'a self, cx: &'a EngineCx, heard: &'a [TrackId]) -> BoxFut<'a, Vec<TrackId>> {
        Box::pin(discovery::more(cx, heard))
    }

    fn mix<'a>(&'a self, cx: &'a EngineCx, kind: MixKind) -> BoxFut<'a, Result<Vec<TrackId>, CoreError>> {
        Box::pin(discovery::mix(cx, kind))
    }

    fn matching<'a>(
        &'a self,
        cx: &'a EngineCx,
        rules: &'a SmartRules,
        sort: TrackSort,
    ) -> BoxFut<'a, Result<Vec<TrackId>, CoreError>> {
        Box::pin(discovery::matching(cx, rules, sort))
    }
}

/// The modules as they are.
pub struct Filled;

impl Modules for Filled {}

fn start(cx: &EngineCx) -> Option<TaskHandle> {
    match cx.part() {
        Part::System => system::start(cx),
        Part::Settings => settings::start(cx),
        Part::Library => library::start(cx),
        Part::Query => query::start(cx),
        Part::Canvas => query::canvas::start(cx),
        Part::Policy => policy::start(cx),
        Part::Automix => automix::start(cx),
        Part::Discovery => discovery::start(cx),
        Part::Playlists => playlists::start(cx),
        Part::Downloads => downloads::start(cx),
        Part::Scrobble => scrobble::start(cx),
        Part::Lyrics => lyrics::start(cx),
        Part::Theme => theme::start(cx),
        Part::Covers => covers::start(cx),
        Part::Sound => sound::start(cx),
        Part::Session => session::start(cx),
        Part::Sources => sources::start(cx),
        Part::Queues => queues::start(cx),
        Part::Queue => queue::start(cx),
        Part::Playback => playback::start(cx),
        Part::Practice => practice::start(cx),
        Part::Connect => connect::start(cx),
        Part::Together => together::start(cx),
        Part::Widgets => widgets::start(cx),
        Part::Home => home::start(cx),
    }
}

async fn handle(cx: EngineCx, intent: Intent) -> Result<(), CoreError> {
    let cx = &cx;
    match (cx.part(), intent) {
        // These get more than one kind of intent.
        (Part::Practice, intent) => practice::handle(cx, intent).await,
        (Part::Connect, intent) => connect::handle(cx, intent).await,
        // These share a kind with another module.
        (Part::Queues, Intent::Queue(intent)) => queues::handle(cx, intent).await,
        (Part::Discovery, Intent::Playlist(intent)) => discovery::handle(cx, intent).await,
        (Part::Scrobble, Intent::Settings(intent)) => scrobble::handle(cx, intent).await,
        (Part::Together, Intent::Connect(intent)) => together::handle(cx, intent).await,
        (_, Intent::Playback(intent)) => playback::handle(cx, intent).await,
        (_, Intent::Queue(intent)) => queue::handle(cx, intent).await,
        (_, Intent::Library(intent)) => library::handle(cx, intent).await,
        (_, Intent::Playlist(intent)) => playlists::handle(cx, intent).await,
        (_, Intent::Source(intent)) => sources::handle(cx, intent).await,
        (_, Intent::Lyrics(intent)) => lyrics::handle(cx, intent).await,
        (_, Intent::Theme(intent)) => theme::handle(cx, intent).await,
        (_, Intent::Home(intent)) => home::handle(cx, intent).await,
        (_, Intent::Widget(intent)) => widgets::handle(cx, intent).await,
        (_, Intent::Download(intent)) => downloads::handle(cx, intent).await,
        (_, Intent::Settings(intent)) => settings::handle(cx, intent).await,
        (_, Intent::Sound(intent)) => sound::handle(cx, intent).await,
        _ => unfilled(),
    }
}

async fn answer(cx: EngineCx, query: Query) -> Result<QueryResult, CoreError> {
    let cx = &cx;
    match cx.part() {
        Part::Settings => sources::backup::answer(cx, query).await,
        Part::Queue => queue::answer(cx, query).await,
        Part::Sources => sources::answer(cx, query).await,
        Part::Discovery => discovery::answer(cx, query).await,
        Part::Sound => sound::answer(cx, query).await,
        Part::Home => home::answer(cx, query).await,
        Part::Widgets => widgets::answer(cx, query).await,
        Part::Connect => connect::answer(cx, query).await,
        Part::Canvas => query::canvas::answer(cx, query).await,
        Part::Query => query::answer(cx, query).await,
        _ => unfilled(),
    }
}
