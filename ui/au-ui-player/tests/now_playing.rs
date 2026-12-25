//! The Now Playing page and stats for nerds.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::audio::{OutputDevice, OutputKind, Span};
use au_contracts::engine::{
    Bookmark, CoverData, Intent, LibraryIntent, PlayStatus, PlaybackSlice, Query, QueryResult, SettingKey,
    SettingsIntent, SettingsSlice, ThemeSlice,
};
use au_contracts::ids::{ArtistId, BookmarkId, CoverId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    ArtistRef, AudioFormat, Availability, Codec, ReplayGain, Track, TrackState, TrackVersion, Trim,
};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::controls::{field, field_state};
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme};
use au_ui_player::nerds::{self, Facts};
use gpui_kit::component::Root;
use gpui_kit::component::input::InputState;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyView, App, AppContext, Bounds, Context, ElementId, Entity, IntoElement, ParentElement, Pixels, Render, Size,
    Styled, TestAppContext, VisualTestContext, Window, div, px, text,
};
use serde_json::Value;

fn route(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn flac() -> AudioFormat {
    AudioFormat {
        codec: Codec::Flac,
        sample_rate_hz: Some(96_000),
        bit_depth: Some(24),
        channels: Some(2),
        bitrate_kbps: Some(2914),
    }
}

fn covered_track(title: &str) -> Track {
    Track {
        id: TrackId(7),
        title: title.to_owned(),
        artists: vec![
            ArtistRef {
                id: ArtistId(1),
                name: "The Testers".into(),
            },
            ArtistRef {
                id: ArtistId(2),
                name: "Morning Choir".into(),
            },
        ],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 240_000,
        cover: Some(CoverId(41)),
        versions: vec![TrackVersion {
            id: VersionId(5),
            source: SourceId(1),
            item: "first-light/02.flac".into(),
            title: title.to_owned(),
            album: None,
            format: flac(),
            size_bytes: Some(88_000_000),
            availability: Availability::Local,
            gain: ReplayGain::default(),
        }],
        state: TrackState {
            liked: true,
            ..TrackState::default()
        },
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn slice_with(track: Option<Track>) -> PlaybackSlice {
    PlaybackSlice {
        status: PlayStatus::Paused,
        play: 4,
        version: track.as_ref().map(|_| VersionId(5)),
        format: track.as_ref().map(|_| flac()),
        track,
        position_ms: 62_000,
        at_mono_ms: 0,
        duration_ms: 240_000,
        output: Some(OutputDevice {
            key: "speakers".into(),
            name: "Speakers".into(),
            kind: OutputKind::Speakers,
            is_default: true,
            sample_rate_hz: Some(96_000),
        }),
        ..PlaybackSlice::default()
    }
}

/// A cover with a few coloured shapes, as PNG bytes. Flat blocks keep it small.
fn cover_png() -> Vec<u8> {
    const SIDE: u32 = 1024;
    let mut canvas = image::RgbaImage::from_pixel(SIDE, SIDE, image::Rgba([24, 32, 58, 255]));
    for y in 0..SIDE {
        for x in 0..SIDE {
            let dx = x as i32 - (SIDE / 2) as i32;
            let dy = y as i32 - (SIDE * 3 / 10) as i32;
            let radius = (SIDE / 6) as i32;
            if dx * dx + dy * dy <= radius * radius {
                canvas.put_pixel(x, y, image::Rgba([233, 180, 76, 255]));
            }
            let horizon = SIDE * 62 / 100;
            if y >= horizon && y < horizon + SIDE / 12 {
                canvas.put_pixel(x, y, image::Rgba([217, 119, 95, 255]));
            }
            if y >= SIDE * 3 / 4 && ((x as usize + y as usize / 8) % 64) < 32 {
                canvas.put_pixel(x, y, image::Rgba([127, 166, 232, 255]));
            }
        }
    }
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(canvas)
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("the cover PNG is written");
    bytes
}

fn prepare(engine: &FakeEngine) {
    let bytes = cover_png();
    for px in [64_u32, 128, 256, 512, 1024] {
        engine.answer(
            Query::Cover { id: CoverId(41), px },
            QueryResult::Cover(CoverData::Bytes(bytes.clone())),
        );
    }
}

fn with_settings(engine: &FakeEngine, layout: &str, hidden: &[&str]) {
    let mut values = BTreeMap::new();
    values.insert(
        SettingKey::Ui("now-playing".into()),
        serde_json::json!({ "layout": layout, "hidden": hidden }),
    );
    engine.set_settings(SettingsSlice {
        values: Arc::new(values),
        ..SettingsSlice::default()
    });
}

fn open(
    cx: &mut TestAppContext,
    engine: Arc<FakeEngine>,
    reduce_motion: bool,
    configure: impl FnOnce(&mut Registry),
) -> (UiCx, &mut VisualTestContext) {
    cx.update(|cx| {
        if !cx.has_global::<Registry>() {
            au_ui_kit::init(cx);
        }
        set_theme(
            &ThemeSlice {
                reduce_motion,
                ..theme(ThemeMode::Dark)
            },
            cx,
        );
    });
    let mut reg = Registry::default();
    // Each test controls whether the optional routes are present.
    au_ui_player::now_playing::register(&mut reg);
    configure(&mut reg);
    cx.update(|cx| reg.install(cx));
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine,
            nav: Nav::new(route(RouteKind::Player), cx),
        };
        ui.share(cx);
        ui
    });
    let page_ui = ui.clone();
    let (_, view) = cx.add_window_view(|window, cx| {
        let page = Registry::open(route(RouteKind::Player), &page_ui, window, cx);
        Root::new(page, window, cx)
    });
    view.simulate_resize(DESKTOP);
    frame(view);
    frame(view);
    (ui, view)
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn bounds_of(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Bounds<Pixels> {
    cx.update(|window, _| window.find(id).bounds())
}

fn tree(cx: &mut VisualTestContext) -> Value {
    cx.simulate_accessibility_activation();
    frame(cx);
    let json = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility gives a tree");
    serde_json::from_str(&json).expect("the tree is JSON")
}

fn tree_nodes(cx: &mut VisualTestContext) -> Vec<Value> {
    let tree = tree(cx);
    tree["nodes"]
        .as_object()
        .expect("it has nodes")
        .values()
        .cloned()
        .collect()
}

fn labelled(found: &[Value], expected: &str) -> bool {
    found
        .iter()
        .any(|node| node["aria"]["role"].as_str() == Some("Label") && node["aria"]["value"].as_str() == Some(expected))
}

fn button(found: &[Value], name: &str) -> Option<Value> {
    found
        .iter()
        .find(|node| node["aria"]["role"].as_str() == Some("Button") && node["aria"]["label"].as_str() == Some(name))
        .cloned()
}

fn format(codec: Codec, depth: Option<u8>, rate: Option<u32>, bitrate: Option<u32>) -> Option<AudioFormat> {
    Some(AudioFormat {
        codec,
        sample_rate_hz: rate,
        bit_depth: depth,
        channels: None,
        bitrate_kbps: bitrate,
    })
}

#[gpui_kit::test]
fn layout_switch_keys(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    prepare(&engine);
    let saved = {
        let (_, view) = open(cx, engine.clone(), true, |_| {});
        assert!(present(view, "now-playing-focus"), "Focus is the first layout");
        for (key, layout) in [
            ("2", "lyrics"),
            ("3", "queue"),
            ("4", "stage"),
            ("5", "poster"),
            ("1", "focus"),
            ("5", "poster"),
        ] {
            view.simulate_keystrokes(key);
            frame(view);
            assert!(
                present(view, format!("now-playing-{layout}")),
                "key {key} opens {layout}"
            );
            let last = engine.intents().last().cloned().expect("the layout is remembered");
            let Intent::Settings(SettingsIntent::Set { key: setting, value }) = last else {
                panic!("expected a setting to be saved");
            };
            assert_eq!(setting, SettingKey::Ui("now-playing".into()));
            assert_eq!(value["layout"], serde_json::json!(layout));
            assert_eq!(value["hidden"], serde_json::json!([]));
        }
        let last = engine.intents().last().cloned().expect("the layout is remembered");
        let Intent::Settings(SettingsIntent::Set { value, .. }) = last else {
            panic!("expected a setting to be saved");
        };
        value
    };
    engine.set_settings(SettingsSlice {
        values: Arc::new(BTreeMap::from([(SettingKey::Ui("now-playing".into()), saved)])),
        ..SettingsSlice::default()
    });
    let (_, view) = open(cx, engine, true, |_| {});
    assert!(
        present(view, "now-playing-poster"),
        "the chosen layout comes back after a restart"
    );
}

#[gpui_kit::test]
fn hidden_elements_stay_hidden(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    prepare(&engine);
    let saved = {
        let (_, view) = open(cx, engine.clone(), true, |_| {});
        assert!(present(view, "now-playing-title"), "the title is there at first");
        assert!(present(view, "now-playing-nerds"));
        view.update(|window, cx| window.click("now-playing-more", cx));
        frame(view);
        frame(view);
        let opened = tree_nodes(view);
        assert!(
            opened
                .iter()
                .any(|node| node["aria"]["label"].as_str() == Some("Hide title")),
            "the menu offers to hide the title: {opened:#?}"
        );
        view.simulate_keystrokes("down down");
        frame(view);
        view.simulate_keystrokes("enter");
        frame(view);
        assert!(
            !present(view, "now-playing-title"),
            "hiding the title takes it away at once"
        );
        assert!(present(view, "now-playing-nerds"), "the rest stays");
        let last = engine.intents().last().cloned().expect("a setting is saved");
        let Intent::Settings(SettingsIntent::Set { key, value }) = last else {
            panic!("expected a setting to be saved");
        };
        assert_eq!(key, SettingKey::Ui("now-playing".into()));
        assert_eq!(value["hidden"], serde_json::json!(["title"]));
        value
    };
    engine.set_settings(SettingsSlice {
        values: Arc::new(BTreeMap::from([(SettingKey::Ui("now-playing".into()), saved)])),
        ..SettingsSlice::default()
    });
    let (_, view) = open(cx, engine, true, |_| {});
    assert!(
        !present(view, "now-playing-title"),
        "a hidden element stays hidden after a restart"
    );
    assert!(
        !labelled(&tree_nodes(view), "Morning Rain"),
        "and is not read out either"
    );
    assert!(present(view, "now-playing-nerds"), "the rest is still there");
}

#[test]
fn nerd_line() {
    let sample = Facts {
        format: Some(flac()),
        output_rate_hz: Some(96_000),
        local: Some(true),
        transcoded: false,
        buffer_ms: None,
    };
    assert_eq!(
        nerds::line(&sample),
        "FLAC / 24 bit / 96 kHz / 2\u{2009}914 kbps / Local"
    );

    let resampled = Facts {
        format: Some(flac()),
        output_rate_hz: Some(48_000),
        local: Some(true),
        transcoded: false,
        buffer_ms: None,
    };
    assert_eq!(
        nerds::line(&resampled),
        "FLAC / 24 bit / 96 kHz / 2\u{2009}914 kbps / Local / Resampled to 48 kHz"
    );

    let sparse = Facts {
        format: format(Codec::Mp3, None, None, Some(320)),
        ..Facts::default()
    };
    assert_eq!(nerds::line(&sparse), "MP3 / 320 kbps");

    let zeros = Facts {
        format: format(Codec::Opus, Some(0), Some(0), Some(0)),
        output_rate_hz: Some(0),
        local: None,
        transcoded: false,
        buffer_ms: Some(0),
    };
    assert_eq!(
        nerds::line(&zeros),
        "Opus",
        "unknown values are left out, not shown as 0"
    );

    let transcoded = Facts {
        format: format(Codec::Opus, None, Some(48_000), Some(160)),
        output_rate_hz: Some(48_000),
        local: Some(false),
        transcoded: true,
        buffer_ms: None,
    };
    assert_eq!(
        nerds::line(&transcoded),
        "Opus / 48 kHz / 160 kbps / Stream / Transcoded"
    );

    let alac = Facts {
        format: format(Codec::Alac, Some(16), Some(44_100), Some(1000)),
        ..Facts::default()
    };
    assert_eq!(nerds::line(&alac), "ALAC / 16 bit / 44.1 kHz / 1\u{2009}000 kbps");

    let unknown_rate = Facts {
        format: format(Codec::Wav, Some(16), None, None),
        output_rate_hz: Some(44_100),
        local: Some(true),
        transcoded: false,
        buffer_ms: None,
    };
    assert_eq!(nerds::line(&unknown_rate), "WAV / 16 bit / Local / Output 44.1 kHz");

    let matching_rate = Facts {
        format: format(Codec::Aac, None, Some(44_100), Some(256)),
        output_rate_hz: Some(44_100),
        local: Some(false),
        transcoded: false,
        buffer_ms: None,
    };
    assert_eq!(
        nerds::line(&matching_rate),
        "AAC / 44.1 kHz / 256 kbps / Stream",
        "the output rate is only named when it differs"
    );

    let buffered = Facts {
        format: format(Codec::Flac, Some(16), Some(44_100), Some(900)),
        output_rate_hz: Some(44_100),
        local: Some(true),
        transcoded: false,
        buffer_ms: Some(2_500),
    };
    assert_eq!(
        nerds::line(&buffered),
        "FLAC / 16 bit / 44.1 kHz / 900 kbps / Local / Buffer 2.5 s"
    );

    assert_eq!(nerds::line(&Facts::default()), "");

    // The facts are gathered from the playing version and the output device.
    let track = covered_track("Morning Rain");
    let mut online = track.clone();
    online.versions[0].availability = Availability::Online;
    let mut playback = slice_with(Some(track));
    let output = playback.output.take().expect("there is an output");
    playback.output = Some(OutputDevice {
        sample_rate_hz: Some(48_000),
        ..output
    });
    playback.transcoded = true;
    playback.buffered = vec![Span {
        start_ms: 0,
        end_ms: 72_000,
    }];
    let gathered = Facts::of(&playback, &online, 62_000);
    assert_eq!(
        nerds::line(&gathered),
        "FLAC / 24 bit / 96 kHz / 2\u{2009}914 kbps / Stream / Transcoded / Resampled to 48 kHz / Buffer 10 s"
    );
}

#[gpui_kit::test]
fn bookmarks_show_on_the_seek_bar(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    prepare(&engine);
    engine.answer(
        Query::Bookmarks {
            track: Some(TrackId(7)),
        },
        QueryResult::Bookmarks(vec![
            Bookmark {
                id: BookmarkId(1),
                track: TrackId(7),
                start_ms: 60_000,
                end_ms: None,
                label: "1:00".into(),
                note: String::new(),
                created_at: 0,
            },
            Bookmark {
                id: BookmarkId(2),
                track: TrackId(7),
                start_ms: 180_000,
                end_ms: Some(200_000),
                label: "3:00".into(),
                note: "Chorus".into(),
                created_at: 0,
            },
        ]),
    );
    let (_, view) = open(cx, engine.clone(), true, |_| {});
    assert!(
        present(view, ("now-playing-bookmark", 0usize)),
        "the first mark is on the seek bar"
    );
    assert!(
        present(view, ("now-playing-bookmark", 1usize)),
        "the second mark is there too"
    );
    assert!(
        engine.asked().iter().any(|query| matches!(
            query,
            Query::Bookmarks {
                track: Some(TrackId(7))
            }
        )),
        "the marks come from Query::Bookmarks"
    );
    let bar = bounds_of(view, "now-playing-track");
    for (index, share) in [(0usize, 0.25_f32), (1, 0.75)] {
        let mark = bounds_of(view, ("now-playing-bookmark", index));
        let at = f32::from(mark.origin.x - bar.origin.x) / f32::from(bar.size.width);
        assert!((at - share).abs() < 0.02, "mark {index} sits at {at}, not {share}");
    }

    view.simulate_keystrokes("b");
    frame(view);
    let last = engine.intents().last().cloned().expect("B adds a bookmark");
    assert_eq!(
        last,
        Intent::Library(LibraryIntent::AddBookmark {
            track: TrackId(7),
            start_ms: 62_000,
            end_ms: None,
            label: "1:02".into(),
            note: String::new(),
        })
    );

    let mut second = covered_track("Second Song");
    second.id = TrackId(8);
    engine.answer(
        Query::Bookmarks {
            track: Some(TrackId(8)),
        },
        QueryResult::Bookmarks(Vec::new()),
    );
    engine.set_playback(slice_with(Some(second)));
    frame(view);
    frame(view);
    assert!(
        !present(view, ("now-playing-bookmark", 0usize)),
        "another song has none of the old marks"
    );
}

#[gpui_kit::test]
fn long_titles_scroll(cx: &mut TestAppContext) {
    let long = "A Very Long Song Title That Will Not Fit Inside The Column Of The Now Playing Page, Not Even Close";
    // Motion first: once reduced motion is turned on, "follow the system" keeps it in the test scheduler.
    {
        let engine = FakeEngine::new();
        let mut playing = slice_with(Some(covered_track("Morning Rain")));
        playing.status = PlayStatus::Playing;
        engine.set_playback(playing);
        prepare(&engine);
        let (_, view) = open(cx, engine, false, |_| {});
        assert!(
            !present(view, "now-playing-title-marquee"),
            "a title that fits does not scroll"
        );
        assert!(labelled(&tree_nodes(view), "Morning Rain"));
    }
    {
        let engine = FakeEngine::new();
        let mut playing = slice_with(Some(covered_track(long)));
        playing.status = PlayStatus::Playing;
        engine.set_playback(playing);
        prepare(&engine);
        let (_, view) = open(cx, engine, false, |_| {});
        assert!(
            present(view, "now-playing-title-marquee"),
            "a long title scrolls while the music plays"
        );
        assert!(labelled(&tree_nodes(view), long));
    }
    {
        let engine = FakeEngine::new();
        let mut playing = slice_with(Some(covered_track(long)));
        playing.status = PlayStatus::Playing;
        engine.set_playback(playing);
        prepare(&engine);
        let (_, view) = open(cx, engine, true, |_| {});
        assert!(
            !present(view, "now-playing-title-marquee"),
            "less motion keeps a long title still"
        );
        assert!(labelled(&tree_nodes(view), long), "and it is read out whole");
    }
}

struct TypingPage {
    input: Entity<InputState>,
}

impl Render for TypingPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p_4().child(field(&self.input, "Find"))
    }
}

fn typing_page(_: Route, _: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let input = field_state("Find", window, cx);
    cx.new(|_| TypingPage { input }).into()
}

struct SlotPage {
    heading: &'static str,
}

impl Render for SlotPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p_4().child(text!(self.heading))
    }
}

fn slot_page(route: Route, _: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    let heading = match route.kind {
        RouteKind::Lyrics => "Lyrics slot",
        RouteKind::Queue => "Queue slot",
        _ => "Visualizer slot",
    };
    cx.new(|_| SlotPage { heading }).into()
}

#[gpui_kit::test]
fn shortcuts_wait_while_typing(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    prepare(&engine);
    with_settings(&engine, "lyrics", &[]);
    let (_, view) = open(cx, engine.clone(), true, |reg| {
        reg.view(RouteKind::Lyrics, typing_page);
    });
    let mut focused = false;
    for _ in 0..32 {
        view.update(|window, cx| window.focus_next(cx));
        frame(view);
        let shown = tree(view);
        let Some(active) = shown["gpui_focus"].as_str() else {
            continue;
        };
        let is_input = shown["nodes"]
            .as_object()
            .and_then(|all| all.get(active))
            .is_some_and(|node| node["aria"]["role"].as_str() == Some("TextInput"));
        if is_input {
            focused = true;
            break;
        }
    }
    assert!(focused, "a text field can be focused");
    let before = engine.intents().len();
    view.simulate_keystrokes("2");
    frame(view);
    view.simulate_keystrokes("b");
    frame(view);
    assert_eq!(
        engine.intents().len(),
        before,
        "the keys go into the text field, not to the page"
    );
    assert!(present(view, "now-playing-lyrics"), "the layout did not change");
}

#[gpui_kit::test]
fn empty_state_when_nothing_plays(cx: &mut TestAppContext) {
    for layout in ["focus", "lyrics", "queue", "stage", "poster"] {
        let engine = FakeEngine::new();
        with_settings(&engine, layout, &[]);
        let (ui, view) = open(cx, engine, true, |_| {});
        assert!(present(view, "now-playing-empty"), "{layout} shows the empty state");
        let shown = tree_nodes(view);
        assert!(labelled(&shown, "Nothing playing"), "{layout}: a calm sentence");
        assert!(
            labelled(&shown, "Choose something from your library to start the music."),
            "{layout}: and what to do"
        );
        assert!(!labelled(&shown, "0:00"), "{layout}: no zeros");
        assert!(
            shown.iter().all(|node| node["aria"]["role"].as_str() != Some("Slider")),
            "{layout}: no seek bar"
        );
        assert!(
            button(&shown, "Open library").is_some(),
            "{layout}: a button to the library"
        );
        if layout == "focus" {
            view.update(|window, cx| window.click("now-playing-library", cx));
            frame(view);
            let current = view.update(|_, cx| ui.nav.current(cx));
            assert_eq!(current.kind, RouteKind::Tracks, "the button opens the library");
        }
    }
}

#[gpui_kit::test]
fn slots_fill_from_the_registry(cx: &mut TestAppContext) {
    for (layout, kind, heading) in [
        ("lyrics", RouteKind::Lyrics, "Lyrics slot"),
        ("queue", RouteKind::Queue, "Queue slot"),
        ("stage", RouteKind::Visualizer, "Visualizer slot"),
    ] {
        {
            let engine = FakeEngine::new();
            engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
            prepare(&engine);
            with_settings(&engine, layout, &[]);
            let (_, view) = open(cx, engine, true, |_| {});
            let shown = tree_nodes(view);
            assert!(
                !labelled(&shown, "Not here yet"),
                "{layout}: an empty slot is no placeholder page"
            );
            assert!(present(view, format!("now-playing-{layout}")));
        }
        {
            let engine = FakeEngine::new();
            engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
            prepare(&engine);
            with_settings(&engine, layout, &[]);
            let (_, view) = open(cx, engine, true, move |reg| {
                reg.view(kind, slot_page);
            });
            assert!(
                labelled(&tree_nodes(view), heading),
                "{layout}: the registered view fills the slot"
            );
        }
    }
}

fn picture(layout: &'static str, window: &mut Window, cx: &mut App) -> AnyView {
    let engine = FakeEngine::new();
    engine.set_playback(slice_with(Some(covered_track("Morning Rain"))));
    prepare(&engine);
    engine.answer(
        Query::Bookmarks {
            track: Some(TrackId(7)),
        },
        QueryResult::Bookmarks(vec![Bookmark {
            id: BookmarkId(1),
            track: TrackId(7),
            start_ms: 90_000,
            end_ms: None,
            label: "1:30".into(),
            note: String::new(),
            created_at: 0,
        }]),
    );
    with_settings(&engine, layout, &[]);
    let ui = UiCx {
        engine,
        nav: Nav::new(route(RouteKind::Player), cx),
    };
    ui.share(cx);
    let mut reg = Registry::default();
    au_ui_player::now_playing::register(&mut reg);
    // Capture the actual panel layouts, including in isolation from other cards.
    for kind in [RouteKind::Queue, RouteKind::Lyrics, RouteKind::Visualizer] {
        if !reg.has_view(kind) {
            reg.view(kind, slot_page);
        }
    }
    reg.install(cx);
    Registry::open(route(RouteKind::Player), &ui, window, cx)
}

const PHONE: Size<Pixels> = Size {
    width: px(420.0),
    height: px(800.0),
};

#[test]
fn pictures_of_every_layout() {
    for layout in ["focus", "lyrics", "queue", "stage", "poster"] {
        shot(
            &format!("now_playing/{layout}-dark"),
            DESKTOP,
            ThemeMode::Dark,
            move |window, cx| picture(layout, window, cx),
        );
    }
    for layout in ["focus", "poster"] {
        shot(
            &format!("now_playing/{layout}-light"),
            DESKTOP,
            ThemeMode::Light,
            move |window, cx| picture(layout, window, cx),
        );
    }
    for layout in ["focus", "lyrics", "queue", "stage", "poster"] {
        shot(
            &format!("now_playing/{layout}-phone-dark"),
            PHONE,
            ThemeMode::Dark,
            move |window, cx| picture(layout, window, cx),
        );
    }
}
