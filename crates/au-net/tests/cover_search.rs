//! Finding covers in recorded answers of the three services, without the network.
#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::BoxFut;
use au_net::cover_search::{CoverSearch, CoverService, Wanted};
use au_net::http::{BodyStream, CertificateRules, Headers, Net, NetConfig, Transport, TransportRequest};
use au_testkit::FakeRuntime;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, RgbaImage};
use serde_json::{Value, json};
use url::Url;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn picture(width: u32, height: u32) -> Vec<u8> {
    let mut image = RgbaImage::new(width, height);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        *pixel = image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255]);
    }
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(image)
        .write_with_encoder(JpegEncoder::new_with_quality(&mut out, 80))
        .expect("test picture encodes");
    out
}

#[derive(Clone)]
struct Seen {
    url: Url,
    user_agent: Option<String>,
}

#[derive(Clone)]
struct Reply {
    status: u16,
    kind: &'static str,
    body: Vec<u8>,
}

impl Reply {
    fn json(value: Value) -> Self {
        Self {
            status: 200,
            kind: "application/json",
            body: value.to_string().into_bytes(),
        }
    }

    fn image(bytes: Vec<u8>) -> Self {
        Self {
            status: 200,
            kind: "image/jpeg",
            body: bytes,
        }
    }

    fn missing() -> Self {
        Self {
            status: 404,
            kind: "text/plain",
            body: Vec::new(),
        }
    }
}

#[derive(Default)]
struct Routes {
    replies: BTreeMap<String, Reply>,
    when: Vec<(String, String, Reply)>,
    seen: Vec<Seen>,
}

impl Routes {
    fn insert(&mut self, host: &str, path: &str, reply: Reply) {
        self.replies.insert(format!("{host}{path}"), reply);
    }

    fn insert_when(&mut self, host: &str, path: &str, needle: &str, reply: Reply) {
        self.when.push((format!("{host}{path}"), needle.to_owned(), reply));
    }
}

struct Fake {
    routes: Arc<Mutex<Routes>>,
}

impl Transport for Fake {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        let host = request.url.host_str().unwrap_or_default().to_owned();
        let key = format!("{host}{}", request.url.path());
        let seen = Seen {
            user_agent: request.headers.get("user-agent").map(str::to_owned),
            url: request.url.clone(),
        };
        let query = request.url.query().unwrap_or("");
        let decoded = url::form_urlencoded::parse(query.as_bytes())
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("&");
        let reply = {
            let mut routes = lock(&self.routes);
            routes.seen.push(seen);
            let conditional = routes
                .when
                .iter()
                .find(|(route, needle, _)| route == &key && decoded.contains(needle.as_str()))
                .map(|(_, _, reply)| reply.clone());
            conditional
                .or_else(|| routes.replies.get(&key).cloned())
                .unwrap_or_else(Reply::missing)
        };
        let url = request.url;
        Box::pin(async move {
            let mut headers = Headers::new();
            headers.insert("content-type", reply.kind);
            let stream = futures_util::stream::iter(vec![Ok::<Vec<u8>, CoreError>(reply.body)]);
            Ok(BodyStream::from_stream(reply.status, url, headers, stream))
        })
    }
}

fn setup(build: impl FnOnce(&mut Routes)) -> (Arc<FakeRuntime>, Arc<Mutex<Routes>>, CoverSearch) {
    let rt = FakeRuntime::new();
    let mut routes = Routes::default();
    build(&mut routes);
    let routes = Arc::new(Mutex::new(routes));
    let fake = Fake { routes: routes.clone() };
    let transport: Arc<dyn Transport> = Arc::new(fake);
    let net = Net::new(
        NetConfig {
            certificates: Arc::new(CertificateRules::new()),
            transport: Some(transport),
        },
        rt.clone(),
    );
    (rt.clone(), routes, CoverSearch::new(net))
}

fn wanted(artist: &str, album: &str) -> Wanted {
    Wanted {
        artist: artist.into(),
        album: album.into(),
        title: String::new(),
        year: Some(2016),
        mbid: None,
        duration_ms: None,
    }
}

fn urls(routes: &Arc<Mutex<Routes>>) -> Vec<String> {
    lock(routes).seen.iter().map(|seen| seen.url.to_string()).collect()
}

#[test]
fn takes_the_right_album() {
    let art = picture(600, 600);

    // iTunes: the wrong artist, a karaoke copy, a tribute copy and a year two off are refused. Accents fold.
    let (rt, routes, search) = setup(|routes| {
        routes.insert(
            "musicbrainz.org",
            "/ws/2/release-group/",
            Reply::json(json!({"release-groups": []})),
        );
        routes.insert(
            "itunes.apple.com",
            "/search",
            Reply::json(json!({
                "resultCount": 5,
                "results": [
                    {
                        "artistName": "Somebody Else",
                        "collectionName": "Cafe Tacvba",
                        "artworkUrl100": "https://img.example/wrong/100x100bb.jpg",
                        "releaseDate": "2016-01-01T00:00:00Z"
                    },
                    {
                        "artistName": "Beyonce",
                        "collectionName": "Cafe Tacvba (Karaoke Version)",
                        "artworkUrl100": "https://img.example/karaoke/100x100bb.jpg",
                        "releaseDate": "2016-01-01T00:00:00Z"
                    },
                    {
                        "artistName": "Beyonce Tribute Band",
                        "collectionName": "Cafe Tacvba",
                        "artworkUrl100": "https://img.example/tribute/100x100bb.jpg",
                        "releaseDate": "2016-01-01T00:00:00Z"
                    },
                    {
                        "artistName": "Beyonce",
                        "collectionName": "Cafe Tacvba",
                        "artworkUrl100": "https://img.example/old/100x100bb.jpg",
                        "releaseDate": "2014-01-01T00:00:00Z"
                    },
                    {
                        "artistName": "Beyonce",
                        "collectionName": "Cafe Tacvba",
                        "artworkUrl100": "https://img.example/right/100x100bb.jpg",
                        "releaseDate": "2015-01-01T00:00:00Z"
                    }
                ]
            })),
        );
        routes.insert("img.example", "/right/1200x1200bb.jpg", Reply::image(art.clone()));
    });
    let found = rt
        .block_on(search.find(&wanted("Beyoncé", "Café Tacvba")))
        .unwrap()
        .expect("a cover");
    assert_eq!(found.url, "https://img.example/right/1200x1200bb.jpg");
    assert_eq!(found.service, CoverService::ITunes);
    assert!(
        urls(&routes)
            .iter()
            .all(|url| !url.contains("wrong") && !url.contains("karaoke")),
        "refused results are never loaded"
    );

    // Japanese half-width katakana folds to the full-width name.
    let (rt, _routes, search) = setup(|routes| {
        routes.insert(
            "musicbrainz.org",
            "/ws/2/release-group/",
            Reply::json(json!({"release-groups": []})),
        );
        routes.insert(
            "itunes.apple.com",
            "/search",
            Reply::json(json!({
                "resultCount": 1,
                "results": [{
                    "artistName": "ﾖﾙｼｶ",
                    "collectionName": "盗作",
                    "artworkUrl100": "https://img.example/jp/100x100bb.jpg",
                    "releaseDate": "2020-07-29T00:00:00Z"
                }]
            })),
        );
        routes.insert("img.example", "/jp/1200x1200bb.jpg", Reply::image(picture(500, 500)));
    });
    let found = rt
        .block_on(search.find(&Wanted {
            artist: "ヨルシカ".into(),
            album: "盗作".into(),
            title: String::new(),
            year: Some(2020),
            mbid: None,
            duration_ms: None,
        }))
        .unwrap()
        .expect("a cover");
    assert_eq!(found.url, "https://img.example/jp/1200x1200bb.jpg");

    // Deezer has the same refusals as iTunes.
    let (rt, _routes, search) = setup(|routes| {
        routes.insert(
            "musicbrainz.org",
            "/ws/2/release-group/",
            Reply::json(json!({"release-groups": []})),
        );
        routes.insert("itunes.apple.com", "/search", Reply::json(json!({"results": []})));
        routes.insert(
            "api.deezer.com",
            "/search/album",
            Reply::json(json!({
                "data": [
                    {"title": "Album", "artist": {"name": "Other Artist"}, "cover_xl": "http://img.example/no.jpg"},
                    {"title": "Album (Karaoke)", "artist": {"name": "Artist"}, "cover_xl": "http://img.example/no.jpg"},
                    {
                        "title": "Album",
                        "artist": {"name": "Artist"},
                        "release_date": "2010-01-01",
                        "cover_xl": "https://img.example/old.jpg"
                    },
                    {
                        "title": "Album",
                        "artist": {"name": "Artist"},
                        "release_date": "2017-05-05",
                        "cover_xl": "https://img.example/real.jpg"
                    }
                ]
            })),
        );
        routes.insert("img.example", "/real.jpg", Reply::image(picture(1000, 1000)));
    });
    let found = rt
        .block_on(search.find(&wanted("Artist", "Album")))
        .unwrap()
        .expect("a cover");
    assert_eq!(found.url, "https://img.example/real.jpg");
    assert_eq!(found.service, CoverService::Deezer);

    // MusicBrainz search refuses the same copies before asking the Cover Art Archive.
    let (rt, _routes, search) = setup(|routes| {
        routes.insert(
            "musicbrainz.org",
            "/ws/2/release-group/",
            Reply::json(json!({
                "release-groups": [
                    {
                        "id": "wrong",
                        "title": "Album",
                        "first-release-date": "2016",
                        "artist-credit": [{"name": "Other Artist"}]
                    },
                    {
                        "id": "tribute",
                        "title": "Album",
                        "first-release-date": "2016",
                        "artist-credit": [{"name": "Artist Tribute Band"}]
                    },
                    {
                        "id": "old",
                        "title": "Album",
                        "first-release-date": "2012",
                        "artist-credit": [{"name": "Artist"}]
                    },
                    {
                        "id": "mbid-1",
                        "title": "Album",
                        "first-release-date": "2015",
                        "artist-credit": [{"name": "Artist"}]
                    }
                ]
            })),
        );
        routes.insert(
            "coverartarchive.org",
            "/release-group/mbid-1/front-1200",
            Reply::image(picture(800, 800)),
        );
    });
    let found = rt
        .block_on(search.find(&wanted("Artist", "Album")))
        .unwrap()
        .expect("a cover");
    assert_eq!(found.url, "https://coverartarchive.org/release-group/mbid-1/front-1200");
    assert_eq!(found.service, CoverService::CoverArtArchive);
}

#[test]
fn services_in_order() {
    let art = picture(600, 600);
    let both = |routes: &mut Routes| {
        routes.insert(
            "itunes.apple.com",
            "/search",
            Reply::json(json!({
                "results": [{
                    "artistName": "Artist",
                    "collectionName": "Album",
                    "artworkUrl100": "https://img.example/it/100x100bb.jpg",
                    "releaseDate": "2016-01-01T00:00:00Z"
                }]
            })),
        );
        routes.insert(
            "api.deezer.com",
            "/search/album",
            Reply::json(json!({
                "data": [{
                    "title": "Album",
                    "artist": {"name": "Artist"},
                    "release_date": "2016-01-01",
                    "cover_xl": "https://img.example/dz.jpg"
                }]
            })),
        );
        routes.insert("img.example", "/it/1200x1200bb.jpg", Reply::image(art.clone()));
        routes.insert("img.example", "/dz.jpg", Reply::image(art.clone()));
    };

    // A MusicBrainz id goes straight to the Cover Art Archive and stops there.
    let (rt, routes, search) = setup(|routes| {
        both(routes);
        routes.insert(
            "coverartarchive.org",
            "/release-group/mbid-1/front-1200",
            Reply::image(art.clone()),
        );
    });
    let mut ask = wanted("Artist", "Album");
    ask.mbid = Some("mbid-1".into());
    let found = rt.block_on(search.find(&ask)).unwrap().expect("a cover");
    assert_eq!(found.service, CoverService::CoverArtArchive);
    let seen = urls(&routes);
    assert_eq!(seen.len(), 1, "no other service is asked: {seen:?}");
    assert_eq!(seen[0], "https://coverartarchive.org/release-group/mbid-1/front-1200");
    let agent = lock(&routes).seen[0].user_agent.clone().expect("a user agent");
    assert_eq!(agent, format!("Aurestia/{}", env!("CARGO_PKG_VERSION")));
    assert!(!agent.contains('@'));

    // Without an id, MusicBrainz finds the release group, then the archive answers.
    let (rt, routes, search) = setup(|routes| {
        both(routes);
        routes.insert(
            "musicbrainz.org",
            "/ws/2/release-group/",
            Reply::json(json!({
                "release-groups": [{
                    "id": "mbid-1",
                    "title": "Album",
                    "first-release-date": "2016",
                    "artist-credit": [{"name": "Artist"}]
                }]
            })),
        );
        routes.insert(
            "coverartarchive.org",
            "/release-group/mbid-1/front-1200",
            Reply::image(art.clone()),
        );
    });
    let found = rt
        .block_on(search.find(&wanted("Artist", "Album")))
        .unwrap()
        .expect("a cover");
    assert_eq!(found.service, CoverService::CoverArtArchive);
    assert!(
        urls(&routes)
            .iter()
            .all(|url| !url.contains("itunes") && !url.contains("deezer")),
        "the first good answer ends the search"
    );

    // A missing picture moves on to iTunes and does not ask Deezer.
    let (rt, routes, search) = setup(|routes| {
        both(routes);
        routes.insert(
            "coverartarchive.org",
            "/release-group/mbid-1/front-1200",
            Reply::missing(),
        );
    });
    let mut ask = wanted("Artist", "Album");
    ask.mbid = Some("mbid-1".into());
    let found = rt.block_on(search.find(&ask)).unwrap().expect("a cover");
    assert_eq!(found.service, CoverService::ITunes);
    let seen = urls(&routes);
    assert!(seen.iter().any(|url| url.contains("coverartarchive")));
    assert!(seen.iter().any(|url| url.contains("itunes.apple.com")));
    assert!(seen.iter().all(|url| !url.contains("deezer")), "{seen:?}");

    // With the archive and iTunes empty, Deezer is last.
    let (rt, routes, search) = setup(|routes| {
        both(routes);
        routes.insert("itunes.apple.com", "/search", Reply::json(json!({"results": []})));
        routes.insert(
            "coverartarchive.org",
            "/release-group/mbid-1/front-1200",
            Reply::missing(),
        );
    });
    let found = rt.block_on(search.find(&ask)).unwrap().expect("a cover");
    assert_eq!(found.service, CoverService::Deezer);
    let seen = urls(&routes);
    let deezer = seen
        .iter()
        .position(|url| url.contains("api.deezer.com"))
        .expect("deezer asked");
    let itunes = seen
        .iter()
        .position(|url| url.contains("itunes.apple.com"))
        .expect("itunes asked");
    assert!(itunes < deezer, "{seen:?}");
}

#[test]
fn refuses_small_or_stretched_pictures() {
    let (rt, routes, search) = setup(|routes| {
        routes.insert(
            "musicbrainz.org",
            "/ws/2/release-group/",
            Reply::json(json!({"release-groups": []})),
        );
        routes.insert(
            "itunes.apple.com",
            "/search",
            Reply::json(json!({
                "results": [
                    {
                        "artistName": "Artist",
                        "collectionName": "Album",
                        "artworkUrl100": "https://img.example/small/100x100bb.jpg",
                        "releaseDate": "2016-01-01T00:00:00Z"
                    },
                    {
                        "artistName": "Artist",
                        "collectionName": "Album",
                        "artworkUrl100": "https://img.example/stretched/100x100bb.jpg",
                        "releaseDate": "2016-01-01T00:00:00Z"
                    },
                    {
                        "artistName": "Artist",
                        "collectionName": "Album",
                        "artworkUrl100": "https://img.example/good/100x100bb.jpg",
                        "releaseDate": "2016-01-01T00:00:00Z"
                    }
                ]
            })),
        );
        routes.insert("img.example", "/small/1200x1200bb.jpg", Reply::image(picture(400, 400)));
        routes.insert(
            "img.example",
            "/stretched/1200x1200bb.jpg",
            Reply::image(picture(600, 700)),
        );
        routes.insert("img.example", "/good/1200x1200bb.jpg", Reply::image(picture(600, 600)));
    });
    let found = rt
        .block_on(search.find(&wanted("Artist", "Album")))
        .unwrap()
        .expect("a cover");
    assert_eq!(found.url, "https://img.example/good/1200x1200bb.jpg");
    assert!(urls(&routes).iter().any(|url| url.contains("small")));
    assert!(urls(&routes).iter().any(|url| url.contains("stretched")));
}

fn song(artist: &str, title: &str, duration_ms: u32) -> Wanted {
    Wanted {
        artist: artist.into(),
        album: String::new(),
        title: title.into(),
        year: None,
        mbid: None,
        duration_ms: Some(duration_ms),
    }
}

fn query_of(url: &Url) -> String {
    url::form_urlencoded::parse(url.query().unwrap_or("").as_bytes())
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("&")
}

#[test]
fn video_site_songs_use_artist_and_title() {
    let art = picture(600, 600);

    // A channel name only matches by length; noise brackets are dropped from the search words.
    let (rt, routes, search) = setup(|routes| {
        routes.insert(
            "itunes.apple.com",
            "/search",
            Reply::json(json!({
                "results": [
                    {
                        "trackName": "Another Song",
                        "artistName": "Real Singer",
                        "trackTimeMillis": 200_500,
                        "artworkUrl100": "https://img.example/song/100x100bb.jpg"
                    },
                    {
                        "trackName": "Song Name",
                        "artistName": "Real Singer",
                        "trackTimeMillis": 205_000,
                        "artworkUrl100": "https://img.example/song/100x100bb.jpg"
                    },
                    {
                        "trackName": "Song Name",
                        "artistName": "Real Singer",
                        "trackTimeMillis": 200_500,
                        "artworkUrl100": "https://img.example/song/100x100bb.jpg"
                    }
                ]
            })),
        );
        routes.insert("img.example", "/song/1200x1200bb.jpg", Reply::image(art.clone()));
    });
    let found = rt
        .block_on(search.find(&song("Some Label - Topic", "Song Name [Official Video]", 200_000)))
        .unwrap()
        .expect("a cover");
    assert_eq!(found.service, CoverService::ITunes);
    let query = query_of(&lock(&routes).seen[0].url);
    assert!(query.contains("entity=song"), "{query}");
    assert!(query.contains("Some Label"), "{query}");
    assert!(query.contains("Song Name"), "{query}");
    assert!(
        !query.contains("Official") && !query.contains("Video") && !query.contains("Topic"),
        "{query}"
    );

    // The artist is repeated in the title, an unknown bracket stays, and Deezer songs answer the rest.
    let (rt, routes, search) = setup(|routes| {
        routes.insert("itunes.apple.com", "/search", Reply::json(json!({"results": []})));
        routes.insert(
            "api.deezer.com",
            "/search",
            Reply::json(json!({
                "data": [
                    {
                        "title": "Song Name (for Some Game)",
                        "artist": {"name": "Somebody Else"},
                        "duration": 180,
                        "album": {"cover_xl": "https://img.example/dz.jpg"}
                    },
                    {
                        "title": "Song Name (for Some Game)",
                        "artist": {"name": "Artist"},
                        "duration": 181,
                        "album": {"cover_xl": "https://img.example/dz.jpg"}
                    }
                ]
            })),
        );
        routes.insert("img.example", "/dz.jpg", Reply::image(art.clone()));
    });
    let found = rt
        .block_on(search.find(&song(
            "Artist",
            "Artist - Song Name (for Some Game) [Official Music Video]",
            180_000,
        )))
        .unwrap()
        .expect("a cover");
    assert_eq!(found.service, CoverService::Deezer);
    let seen = lock(&routes).seen.clone();
    let deezer = seen
        .iter()
        .find(|seen| seen.url.host_str() == Some("api.deezer.com"))
        .expect("the song is asked from Deezer");
    assert_eq!(deezer.url.path(), "/search");
    let query = query_of(&deezer.url);
    assert!(query.contains("artist:\"Artist\""), "{query}");
    assert!(query.contains("track:\"Song Name for some game\""), "{query}");
    assert!(!query.contains("Official") && !query.contains("Music Video"), "{query}");

    // A name in two scripts is tried in each, and the result may match either script.
    let (rt, routes, search) = setup(|routes| {
        routes.insert_when(
            "itunes.apple.com",
            "/search",
            "YamadaTaro",
            Reply::json(json!({
                "results": [{
                    "trackName": "Song Name",
                    "artistName": "山田太郎",
                    "trackTimeMillis": 240_000,
                    "artworkUrl100": "https://img.example/script/100x100bb.jpg"
                }]
            })),
        );
        routes.insert("itunes.apple.com", "/search", Reply::json(json!({"results": []})));
        routes.insert("img.example", "/script/1200x1200bb.jpg", Reply::image(art.clone()));
    });
    let found = rt
        .block_on(search.find(&song("山田太郎 ⧸ YamadaTaro[abc]", "Song Name", 240_000)))
        .unwrap()
        .expect("a cover");
    assert_eq!(found.url, "https://img.example/script/1200x1200bb.jpg");
    let terms: Vec<String> = lock(&routes)
        .seen
        .iter()
        .filter(|seen| seen.url.host_str() == Some("itunes.apple.com"))
        .map(|seen| query_of(&seen.url))
        .collect();
    assert_eq!(terms.len(), 2, "{terms:?}");
    assert!(terms[0].contains("山田太郎"), "{terms:?}");
    assert!(terms[1].contains("YamadaTaro"), "{terms:?}");
    assert!(terms.iter().all(|term| !term.contains("⧸") && !term.contains("[abc]")));

    // A normal artist's name must match; the same title near the same length is not enough.
    let (rt, _routes, search) = setup(|routes| {
        routes.insert(
            "itunes.apple.com",
            "/search",
            Reply::json(json!({
                "results": [{
                    "trackName": "Song Name",
                    "artistName": "Other Artist",
                    "trackTimeMillis": 200_000,
                    "artworkUrl100": "https://img.example/wrong/100x100bb.jpg"
                }]
            })),
        );
        routes.insert(
            "api.deezer.com",
            "/search",
            Reply::json(json!({
                "data": [{
                    "title": "Song Name",
                    "artist": {"name": "Other Artist"},
                    "duration": 200,
                    "album": {"cover_xl": "https://img.example/wrong.jpg"}
                }]
            })),
        );
    });
    let found = rt
        .block_on(search.find(&song("Real Artist", "Song Name", 200_000)))
        .unwrap();
    assert_eq!(found, None, "a wrong artist is refused");

    // Lyrics and HD are noise like official video.
    let (rt, routes, search) = setup(|routes| {
        routes.insert(
            "itunes.apple.com",
            "/search",
            Reply::json(json!({
                "results": [{
                    "trackName": "Song Name",
                    "artistName": "Artist",
                    "trackTimeMillis": 180_000,
                    "artworkUrl100": "https://img.example/clean/100x100bb.jpg"
                }]
            })),
        );
        routes.insert("img.example", "/clean/1200x1200bb.jpg", Reply::image(art.clone()));
    });
    let found = rt
        .block_on(search.find(&song("Artist", "Song Name (Lyrics) [HD]", 180_000)))
        .unwrap()
        .expect("a cover");
    assert_eq!(found.url, "https://img.example/clean/1200x1200bb.jpg");
    let query = query_of(&lock(&routes).seen[0].url);
    assert!(!query.contains("Lyrics") && !query.contains("HD"), "{query}");
}

#[test]
fn names_abroad_and_shared_credits() {
    let itunes = |artist: &str, length: u32| {
        Reply::json(json!({
            "results": [{
                "trackName": "Song Name",
                "artistName": artist,
                "trackTimeMillis": length,
                "artworkUrl100": "https://img.example/a/100x100bb.jpg"
            }]
        }))
    };
    let run = |wanted: Wanted, routes: Vec<(&str, Reply)>| {
        let (rt, seen, search) = setup(|all| {
            for (needle, reply) in routes {
                all.insert_when("itunes.apple.com", "/search", needle, reply);
            }
            all.insert("img.example", "/a/1200x1200bb.jpg", Reply::image(picture(600, 600)));
        });
        let found = rt.block_on(search.find(&wanted)).unwrap_or(None).is_some();
        let asked: Vec<bool> = lock(&seen)
            .seen
            .iter()
            .filter(|seen| seen.url.host_str() == Some("itunes.apple.com"))
            .map(|seen| query_of(&seen.url).contains("country=JP"))
            .collect();
        (found, asked)
    };

    // The Japanese store writes the name like the tag, so it is asked first.
    let (found, asked) = run(
        song("バンド", "Song Name", 239_000),
        vec![("country=JP", itunes("バンド", 233_000))],
    );
    assert!(found);
    assert_eq!(asked, [true]);
    let (_, asked) = run(song("Band", "Song Name", 239_000), Vec::new());
    assert!(asked.iter().all(|japanese| !japanese));

    // A name in other letters cannot be compared: then title and length decide.
    for (length, expected) in [(206_500, true), (215_000, false)] {
        let (found, _) = run(
            song("歌手", "Song Name", 206_000),
            vec![("Song Name", itunes("Singer", length))],
        );
        assert_eq!(found, expected, "{length}");
    }

    // One of several credited names is enough, a part of a name is not.
    for (artist, expected) in [
        ("Label Records, First Person & Third", true),
        ("Label Records Band", false),
    ] {
        let (found, _) = run(
            song("Label Records", "Song Name", 200_000),
            vec![("Song Name", itunes(artist, 200_000))],
        );
        assert_eq!(found, expected, "{artist}");
    }
}

#[test]
fn errors_are_not_an_empty_answer() {
    let (rt, _routes, search) = setup(|routes| {
        routes.insert(
            "musicbrainz.org",
            "/ws/2/release-group/",
            Reply::json(json!({"release-groups": []})),
        );
        routes.insert("itunes.apple.com", "/search", Reply::json(json!({"results": []})));
        routes.insert("api.deezer.com", "/search/album", Reply::missing());
    });
    let found = rt.block_on(search.find(&wanted("Artist", "Album"))).unwrap();
    assert_eq!(found, None);

    // A service error is handed back, not turned into "nothing found".
    let (rt, _routes, search) = setup(|routes| {
        routes.insert(
            "itunes.apple.com",
            "/search",
            Reply {
                status: 500,
                kind: "text/plain",
                body: Vec::new(),
            },
        );
    });
    let error = rt.block_on(search.find(&wanted("Artist", "Album"))).unwrap_err();
    assert_eq!(error.code, ErrorCode::Internal);
}
