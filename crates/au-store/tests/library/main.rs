//! Tests for the library repository.

#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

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

#[tokio::test]
async fn switching_dictionary_replaces_readings_in_every_version_and_warm_search() {
    use au_contracts::library::Readings;
    use au_store::search::SearchRepo;
    use std::sync::Arc;

    struct Reader(&'static str);
    impl Readings for Reader {
        fn for_search(&self, text: &str) -> String {
            if text == "彼方" { self.0.into() } else { String::new() }
        }
        fn annotate(&self, _: &mut au_contracts::lyrics::LyricsDoc) {}
    }
    let (db, repo) = harness::open().await;
    let local = harness::add_source(&db, "Local", "local").await;
    let remote = harness::add_source(&db, "Remote", "subsonic").await;
    let mut id = None;
    for source in [local, remote] {
        id = Some(
            harness::upsert(
                &db,
                &repo,
                source,
                song_args!(
                    "one",
                    "彼方",
                    "kanata|x",
                    220_000,
                    None,
                    None,
                    None,
                    &[("Fable", "fable")],
                    &["pop"],
                    None,
                    "flac",
                    "oldreading",
                    0
                ),
            )
            .await,
        );
    }
    let search = SearchRepo::new(db.clone());
    search.warm().await.unwrap();
    assert_eq!(search.search("oldreading", 10).await.unwrap().tracks.len(), 1);
    repo.refresh_readings(Arc::new(Reader("kanata")), &search)
        .await
        .unwrap();
    assert!(search.search("oldreading", 10).await.unwrap().tracks.is_empty());
    assert_eq!(search.search("kanata", 10).await.unwrap().tracks.len(), 1);
    harness::switch(&db, &repo, local, false).await;
    assert_eq!(harness::find(&db, "kanata").await, [id.unwrap()]);
    repo.refresh_readings(Arc::new(Reader("")), &search).await.unwrap();
    assert!(harness::find(&db, "kanata").await.is_empty());
    assert!(search.search("kanata", 10).await.unwrap().tracks.is_empty());
    assert_eq!(harness::find(&db, "fable").await.len(), 1);
}
