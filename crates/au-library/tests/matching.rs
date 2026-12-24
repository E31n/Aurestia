//! Match keys and duplicate rules: the labelled pairs in `golden/matching.json` and the properties of normalising.

use std::collections::BTreeSet;

use au_contracts::ids::{AlbumId, ArtistId, SourceId, TrackId};
use au_contracts::library::Qualifier;
use au_contracts::model::{AlbumRef, ArtistRef, AudioFormat, Codec, MatchKey, ReplayGain, Track, TrackState, Trim};
use au_contracts::provider::RemoteTrack;
use au_library::matching::{key_track, match_key, normalize_title};
use au_testkit::FakeReadings;
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
struct Side {
    title: String,
    #[serde(default)]
    artists: Vec<String>,
    #[serde(default)]
    album: Option<String>,
    #[serde(default)]
    album_artist: Option<String>,
    #[serde(default = "one")]
    source: i64,
    #[serde(default = "default_item")]
    item: String,
    #[serde(default = "default_duration")]
    duration_ms: u32,
    #[serde(default)]
    disc_no: Option<u16>,
    #[serde(default)]
    track_no: Option<u16>,
    #[serde(default)]
    compilation: Option<bool>,
    #[serde(default)]
    codec: Option<String>,
    #[serde(default)]
    mbid_recording: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct Pair {
    label: String,
    same: bool,
    a: Side,
    b: Side,
}

#[derive(Clone, Debug, Deserialize)]
struct Golden {
    pairs: Vec<Pair>,
}

fn one() -> i64 {
    1
}

fn default_item() -> String {
    "root/Album/track.flac".to_owned()
}

fn default_duration() -> u32 {
    180_000
}

fn golden() -> Vec<Pair> {
    let file: Golden = serde_json::from_str(include_str!("golden/matching.json"))
        .unwrap_or_else(|error| panic!("golden/matching.json: {error}"));
    file.pairs
}

fn remote(side: &Side) -> RemoteTrack {
    let codec = match side.codec.as_deref().unwrap_or("flac") {
        "mp3" => Codec::Mp3,
        "opus" => Codec::Opus,
        "m4a" | "aac" => Codec::Aac,
        "wav" => Codec::Wav,
        _ => Codec::Flac,
    };
    let lossless = matches!(codec, Codec::Flac | Codec::Wav);
    RemoteTrack {
        item: side.item.clone(),
        title: side.title.clone(),
        artists: side.artists.clone(),
        album: side.album.clone(),
        album_artist: side.album_artist.clone(),
        disc_no: side.disc_no,
        track_no: side.track_no,
        year: None,
        genres: Vec::new(),
        duration_ms: side.duration_ms,
        format: AudioFormat {
            codec,
            sample_rate_hz: Some(44_100),
            bit_depth: lossless.then_some(16),
            channels: Some(2),
            bitrate_kbps: (!lossless).then_some(320),
        },
        size_bytes: None,
        path: None,
        cover_key: None,
        mbid_recording: side.mbid_recording.clone(),
        mbid_album: None,
        gain: ReplayGain::default(),
        liked: None,
        rating: None,
        play_count: None,
        last_played_at: None,
        added_at: None,
        modified_at: None,
        compilation: side.compilation,
    }
}

fn side(title: &str, artists: &[&str]) -> Side {
    Side {
        title: title.to_owned(),
        artists: artists.iter().map(|artist| (*artist).to_owned()).collect(),
        album: None,
        album_artist: None,
        source: 1,
        item: default_item(),
        duration_ms: default_duration(),
        disc_no: None,
        track_no: None,
        compilation: None,
        codec: None,
        mbid_recording: None,
    }
}

fn side_album(
    title: &str,
    artists: &[&str],
    album: &str,
    album_artist: Option<&str>,
    compilation: Option<bool>,
) -> Side {
    let mut side = side(title, artists);
    side.album = Some(album.to_owned());
    side.album_artist = album_artist.map(str::to_owned);
    side.compilation = compilation;
    side
}

fn key_of(side: &Side) -> String {
    key_track(SourceId(side.source), &remote(side), None).key
}

fn check_label(label: &str, expected_same: bool) {
    let pairs = golden();
    let selected: Vec<&Pair> = pairs.iter().filter(|pair| pair.label == label).collect();
    assert!(!selected.is_empty(), "no pairs labelled {label}");
    for pair in selected {
        assert_eq!(pair.same, expected_same, "{label}: pair has same = {}", pair.same);
        let (left, right) = (key_of(&pair.a), key_of(&pair.b));
        assert_eq!(left == right, expected_same, "{label}: {left:?} vs {right:?}");
    }
}

#[test]
fn all_labelled_pairs_pass() {
    let pairs = golden();
    assert!(pairs.len() >= 80, "{} labelled pairs", pairs.len());
    for pair in &pairs {
        assert!(!pair.label.trim().is_empty());
        let (left, right) = (key_of(&pair.a), key_of(&pair.b));
        assert!(!left.is_empty() && !right.is_empty(), "{}", pair.label);
        assert!(!left.contains('#'), "{} left key has #: {left}", pair.label);
        assert!(!right.contains('#'), "{} right key has #: {right}", pair.label);
        assert_eq!(left == right, pair.same, "{}: {left:?} vs {right:?}", pair.label);
    }
}

#[test]
fn live_never_merges_with_studio() {
    check_label("live_never_merges_with_studio", false);
}

#[test]
fn cosmetic_suffixes_merge() {
    check_label("cosmetic_suffixes_merge", true);
}

#[test]
fn artist_spelling_merges() {
    check_label("artist_spelling_merges", true);
}

#[test]
fn wide_and_narrow_text() {
    check_label("wide_and_narrow_text", true);
}

#[test]
fn title_that_is_only_a_qualifier() {
    let pairs = golden();
    let selected: Vec<&Pair> = pairs
        .iter()
        .filter(|pair| pair.label == "title_that_is_only_a_qualifier")
        .collect();
    assert!(!selected.is_empty());
    for pair in selected {
        let (left, right) = (key_of(&pair.a), key_of(&pair.b));
        assert_eq!(left == right, pair.same, "{}: {left:?} vs {right:?}", pair.label);
    }
    let live = normalize_title("Live");
    assert_eq!(live.base, "live");
    assert!(live.qualifiers.is_empty());
    let remix = normalize_title("(Remix)");
    assert_eq!(remix.base, "remix");
    assert!(remix.qualifiers.is_empty());
    let acoustic = normalize_title("(Acoustic)");
    assert_eq!(acoustic.base, "acoustic");
    assert!(acoustic.qualifiers.is_empty());
}

#[test]
fn a_key_has_no_hash() {
    check_label("a_key_has_no_hash", false);
    let hash = normalize_title("C#");
    let plain = normalize_title("C");
    assert_ne!(hash.base, plain.base);
    assert!(!hash.base.contains('#'));
    let key = key_of(&side("Song #1", &["AC/DC"]));
    assert!(!key.contains('#'), "{key}");
}

#[test]
fn unlabelled_discs_stay_apart() {
    let pairs = golden();
    let selected: Vec<&Pair> = pairs
        .iter()
        .filter(|pair| pair.label == "unlabelled_discs_stay_apart")
        .collect();
    assert!(!selected.is_empty());
    for pair in selected {
        assert_eq!(
            key_of(&pair.a) == key_of(&pair.b),
            pair.same,
            "{}: {:?}",
            pair.label,
            pair
        );
    }
}

#[test]
fn featured_artist_moves_to_artists() {
    check_label("featured_artist_moves_to_artists", true);
    let merged = key_track(SourceId(1), &remote(&side("Song", &["A feat. B"])), None);
    let split = key_track(SourceId(1), &remote(&side("Song", &["A", "B"])), None);
    assert_eq!(merged.key, split.key);
    assert_eq!(merged.artists, split.artists);
    assert_eq!(
        merged
            .artists
            .iter()
            .map(|artist| artist.key.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    let in_title = key_track(SourceId(1), &remote(&side("Song (feat. B)", &["A"])), None);
    assert_eq!(in_title.key, split.key);
    assert_eq!(in_title.artists, split.artists);
}

#[test]
fn qualifiers_are_sorted_and_kept() {
    let title = normalize_title("Song (Tiesto Remix) (Live at Wembley) [Acoustic]");
    assert_eq!(title.base, "song");
    let expected: BTreeSet<Qualifier> = [
        Qualifier::Live,
        Qualifier::Remix("tiesto".to_owned()),
        Qualifier::Acoustic,
        Qualifier::Version("at wembley".to_owned()),
    ]
    .into_iter()
    .collect();
    assert_eq!(title.qualifiers, expected);
    let key = key_of(&side("Song (Tiesto Remix) (Live at Wembley) [Acoustic]", &["A"]));
    assert_eq!(key, "song|live|remix:tiesto|acoustic|version:at wembley|a");
}

#[test]
fn unknown_brackets_become_version() {
    let title = normalize_title("Song (Deluxe Edition)");
    assert_eq!(title.base, "song");
    let expected: BTreeSet<Qualifier> = [Qualifier::Version("deluxe edition".to_owned())].into_iter().collect();
    assert_eq!(title.qualifiers, expected);
}

#[test]
fn sort_title_ignores_leading_articles() {
    let sort = |title: &str| key_track(SourceId(1), &remote(&side(title, &["A"])), None).sort_title;
    assert_eq!(sort("The Song"), "song");
    assert_eq!(sort("A Day"), "day");
    assert_eq!(sort("An Apple"), "apple");
    assert_eq!(sort("The"), "the");
}

#[test]
fn reading_comes_from_readings() {
    let track = remote(&side("夜に駆ける", &["YOASOBI"]));
    let none = key_track(SourceId(1), &track, None);
    assert!(none.reading.is_empty());
    let fake = FakeReadings::of([("夜に駆ける", "yoru ni kakeru"), ("YOASOBI", "yoasobi")]);
    let readings: &dyn au_contracts::library::Readings = &fake;
    let keyed = key_track(SourceId(1), &track, Some(readings));
    assert_eq!(keyed.reading, "yoru ni kakeru yoasobi");
}

#[test]
fn albums_group_compilations_and_keep_editions_apart() {
    let first = key_track(
        SourceId(1),
        &remote(&side_album(
            "Track 1",
            &["Artist One"],
            "Now",
            Some("Various Artists"),
            Some(true),
        )),
        None,
    );
    let second = key_track(
        SourceId(1),
        &remote(&side_album(
            "Track 2",
            &["Artist Two"],
            "Now",
            Some("Various Artists"),
            Some(true),
        )),
        None,
    );
    let first_album = first.album.unwrap();
    let second_album = second.album.unwrap();
    assert_eq!(first_album.key, second_album.key);
    assert!(first_album.compilation);
    assert_eq!(first_album.artist.as_ref().unwrap().key, "various artists");

    let studio = key_track(
        SourceId(1),
        &remote(&side_album(
            "Song",
            &["Artist One"],
            "Album",
            Some("Artist One"),
            Some(false),
        )),
        None,
    );
    let deluxe = key_track(
        SourceId(1),
        &remote(&side_album(
            "Song",
            &["Artist One"],
            "Album (Deluxe Edition)",
            Some("Artist One"),
            Some(false),
        )),
        None,
    );
    assert_ne!(studio.album.unwrap().key, deluxe.album.unwrap().key);
}

fn track(title: &str, artists: &[&str], album: Option<&str>, duration_ms: u32) -> Track {
    Track {
        id: TrackId(1),
        title: title.to_owned(),
        artists: artists
            .iter()
            .enumerate()
            .map(|(index, name)| ArtistRef {
                id: ArtistId(index as i64 + 1),
                name: (*name).to_owned(),
            })
            .collect(),
        album: album.map(|title| AlbumRef {
            id: AlbumId(1),
            title: title.to_owned(),
        }),
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms,
        cover: None,
        versions: Vec::new(),
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

#[test]
fn match_key_carries_normalized_parts() {
    let live = track("Song (Live)", &["The Beatles"], Some("Album (Deluxe Edition)"), 201_900);
    let key: MatchKey = match_key(&live);
    assert_eq!(key.mbid, None);
    assert_eq!(key.title, "song|live");
    assert_eq!(key.artist, "beatles");
    assert_eq!(key.album, Some("album deluxe edition".to_owned()));
    assert_eq!(key.duration_s, 201);

    let studio = track("Song", &["Beatles"], Some("Album (Deluxe Edition)"), 201_900);
    let studio_key = match_key(&studio);
    assert_eq!(studio_key.title, "song");
    assert_eq!(studio_key.artist, key.artist);
    assert_eq!(studio_key.album, key.album);
    assert_ne!(studio_key.title, key.title);
}

#[cfg(not(target_family = "wasm"))]
mod properties {
    use proptest::prelude::*;
    use proptest::test_runner::RngSeed;

    use super::*;

    fn title_strategy() -> impl Strategy<Value = String> {
        let pieces = prop_oneof![
            any::<char>().prop_map(|ch| ch.to_string()),
            prop::sample::select(vec![
                "(",
                ")",
                "[",
                "]",
                "{",
                "}",
                "【",
                "】",
                "「",
                "」",
                " - ",
                " – ",
                "feat. ",
                "ft. ",
                "featuring ",
                "Live",
                "Remix",
                "Acoustic",
                "Instrumental",
                "Demo",
                "Cover",
                "Karaoke",
                "Remastered 2011",
                "[Explicit]",
                "&",
                "#",
                "C#",
                "ＡＢＣ",
                "ｶﾀｶﾅ",
                "夜",
                "🎵",
            ])
            .prop_map(|piece| piece.to_owned()),
        ];
        prop::collection::vec(pieces, 0..10).prop_map(|parts| parts.concat())
    }

    fn config() -> ProptestConfig {
        ProptestConfig {
            cases: 256,
            rng_seed: RngSeed::Fixed(0x5EED_0008),
            failure_persistence: None,
            ..ProptestConfig::default()
        }
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        fn normalizing_twice_changes_nothing(title in title_strategy()) {
            let once = normalize_title(&title);
            let twice = normalize_title(&once.base);
            prop_assert_eq!(&twice.base, &once.base);
            prop_assert!(twice.qualifiers.is_empty());
            prop_assert!(!once.base.is_empty());
            prop_assert!(!once.base.contains('#'));
        }

        #[test]
        fn key_of_a_key_title_stays_same(title in title_strategy(), artist in title_strategy()) {
            let track = remote(&side(&title, &[artist.as_str()]));
            let keyed = key_track(SourceId(1), &track, None);
            prop_assert!(!keyed.key.contains('#'));
            let again = key_track(SourceId(1), &keyed.remote, None);
            prop_assert_eq!(&again.key, &keyed.key);

            let normalized = normalize_title(&track.title);
            let mut retitled = track.clone();
            retitled.title = normalized.base.clone();
            let rekeyed = key_track(SourceId(1), &retitled, None);
            if normalized.qualifiers.is_empty() {
                prop_assert_eq!(&rekeyed.key, &keyed.key);
            } else {
                let base = keyed.key.split('|').next().unwrap_or(keyed.key.as_str());
                prop_assert_eq!(base, normalized.base.as_str());
            }
        }

        #[test]
        fn match_key_of_key_title_stays_same(title in title_strategy()) {
            let input = track(&title, &["A"], Some("Album"), 180_000);
            let first = match_key(&input);
            let second = match_key(&track(&first.title, &["A"], Some("Album"), 180_000));
            prop_assert_eq!(&second, &first);
        }
    }
}
