//! Telling ListenBrainz, Last.fm and servers what was played.

mod account;
mod lastfm;
mod listenbrainz;
mod play;
mod queue;
mod rule;

pub use self::account::Account;
pub use self::lastfm::{LastFm, LastFmApp, signature as lastfm_signature};
pub use self::listenbrainz::ListenBrainz;
pub use self::play::{Play, ServerPlay};
pub use self::queue::{
    LASTFM_BATCH, LASTFM_LANE, LISTENBRAINZ_BATCH, LISTENBRAINZ_LANE, Pending, Queue, SERVER_LANE,
};
pub use self::rule::{LONGEST_COUNT_MS, MIN_TRACK_MS, ScrobbleRule};
