//! Tests for the library repository.

#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

#[macro_export]
macro_rules! song_args {
    ($item:expr, $title:expr, $key:expr, $ms:expr, $album:expr, $disc:expr, $no:expr, $artists:expr, $genres:expr, $mbid:expr, $codec:expr, $reading:expr, $at:expr $(,)?) => {
        $crate::harness::Args {
            item: $item,
            title: $title,
            key: $key,
            ms: $ms,
            album: $album,
            disc: $disc,
            no: $no,
            artists: $artists,
            genres: $genres,
            mbid: $mbid,
            codec: $codec,
            reading: $reading,
            at: $at,
        }
    };
}

mod cases;
mod cases_join;
mod cases_lists;
mod cases_remove;
mod cases_sources;
mod harness;
mod perf;
mod random;
mod songs;
mod songs_a;
mod songs_a_more;
mod songs_a_orders;
mod songs_b;
mod songs_b_more;

#[tokio::test]
async fn same_song_from_two_sources_is_one_track() {
    cases::same_song_from_two_sources_is_one_track().await;
}

#[tokio::test]
async fn a_learned_length_stays() {
    cases::a_learned_length_stays().await;
}

#[tokio::test]
async fn different_length_stays_apart() {
    cases::different_length_stays_apart().await;
}

#[tokio::test]
async fn deluxe_and_original_both_complete() {
    cases::deluxe_and_original_both_complete().await;
}

#[tokio::test]
async fn every_case_of_songs_py() {
    songs::run().await;
}

#[tokio::test]
async fn join_and_split() {
    cases_join::join_and_split().await;
}

#[tokio::test]
async fn own_lyrics_follow_a_joined_song() {
    cases_join::own_lyrics_follow_a_joined_song().await;
}

#[tokio::test]
async fn disabled_source_hides_and_returns() {
    cases_sources::disabled_source_hides_and_returns().await;
}

#[tokio::test]
async fn next_source_speaks_for_itself() {
    cases_sources::next_source_speaks_for_itself().await;
}

#[tokio::test]
async fn removing_source_keeps_what_the_user_touched() {
    cases_remove::removing_source_keeps_what_the_user_touched().await;
}

#[tokio::test]
async fn known_lists_every_item() {
    cases_lists::known_lists_every_item().await;
}

#[tokio::test]
async fn compilation_is_one_album() {
    cases_lists::compilation_is_one_album().await;
}

#[tokio::test]
async fn folder_listing_matches_disk() {
    cases_lists::folder_listing_matches_disk().await;
}

#[tokio::test]
async fn paging_is_stable() {
    perf::paging_is_stable().await;
}

#[tokio::test]
async fn pages_meet_the_budget() {
    perf::pages_meet_the_budget().await;
}

#[tokio::test]
async fn main_lists_read_from_indexes() {
    perf::main_lists_read_from_indexes().await;
}

#[tokio::test]
async fn every_list_is_quick_at_once() {
    perf::every_list_is_quick_at_once().await;
}

#[tokio::test]
async fn trim_round_trip() {
    use au_contracts::error::ErrorCode;
    use au_contracts::ids::TrackId;
    use au_contracts::model::Trim;

    let (db, repo) = harness::open().await;
    let source = harness::add_source(&db, "Local", "local").await;
    let song = song_args!(
        "cut",
        "Cut",
        "cut|x",
        60_000,
        None,
        None,
        None,
        &[("X", "x")],
        &[],
        None,
        "flac",
        "cut",
        0
    );
    let id = harness::upsert(&db, &repo, source, song).await;
    let trim = Trim {
        start_ms: 2_000,
        end_ms: Some(40_000),
    };
    for value in [trim, Trim::default()] {
        repo.set_trim(id, value).await.unwrap();
        assert_eq!(repo.track(id).await.unwrap().trim, value);
    }
    let missing = repo.set_trim(TrackId(-1), trim).await.unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
}
