//! Smart playlists through the same fields, menus and engine calls as the app.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use au_contracts::audio::PcmTap;
use au_contracts::engine::{
    EngineApi, Intent, Notice, PlaylistIntent, Query, QueryResult, Rule, RuleField as F, RuleOp as Op, RuleValue as V,
    Slices, SmartRules, TrackFilter, TrackPage, TrackSort, TrackSortKey, UiRequest,
};
use au_contracts::error::CoreError;
use au_contracts::ids::{ArtistId, PlaylistId, TrackId};
use au_contracts::model::{ArtistRef, Playlist, PlaylistKind, SyncState, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::rt::BoxFut;
use au_contracts::theme::ThemeMode;
use au_contracts::widget::WidgetFrame;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme, t};
use au_ui_library::smart::smart_editor;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, ElementId, IntoElement, ParentElement as _, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, px, size,
};
use serde_json::Value;
use tokio::sync::{oneshot, watch};

fn rule(field: F, op: Op, value: V, negate: bool) -> Rule {
    Rule {
        field,
        op,
        value,
        negate,
    }
}

fn rules(rows: Vec<Rule>) -> SmartRules {
    SmartRules {
        match_all: true,
        rules: rows,
        sort: TrackSort {
            by: TrackSortKey::Added,
            descending: true,
        },
        limit: None,
    }
}

fn jazz() -> SmartRules {
    rules(vec![
        rule(F::Genre, Op::Is, V::Text("Jazz".into()), false),
        rule(F::LastPlayed, Op::WithinDays, V::Days(90), true),
    ])
}

fn playlist(rules: SmartRules) -> Playlist {
    Playlist {
        id: PlaylistId(27),
        name: "Sunday morning".into(),
        kind: PlaylistKind::Smart,
        track_count: 0,
        duration_ms: 0,
        cover: None,
        source: None,
        sync: SyncState::LocalOnly,
        updated_at: 0,
        rules: Some(rules),
    }
}

fn answer(title: &str) -> QueryResult {
    QueryResult::Tracks(TrackPage {
        total: 17,
        offset: 0,
        items: vec![Track {
            id: TrackId(1),
            title: title.into(),
            artists: vec![ArtistRef {
                id: ArtistId(4),
                name: "The Terraces".into(),
            }],
            album: None,
            disc_no: None,
            track_no: None,
            year: None,
            genres: vec![],
            duration_ms: 198_000,
            cover: None,
            versions: vec![],
            state: TrackState::default(),
            trim: Trim::default(),
            bpm: None,
            key: None,
        }],
    })
}

fn preview(rules: SmartRules) -> Query {
    Query::Tracks {
        sort: rules.sort,
        filter: TrackFilter::Rules(rules),
        offset: 0,
        limit: 10,
    }
}

fn build(engine: Arc<dyn EngineApi>, existing: Option<Playlist>, window: &mut Window, cx: &mut App) -> (UiCx, AnyView) {
    let ui = UiCx {
        engine,
        nav: Nav::new(
            Route {
                kind: RouteKind::Playlists,
                id: None,
                text: None,
            },
            cx,
        ),
    };
    ui.share(cx);
    let mut registry = Registry::default();
    au_ui_library::register(&mut registry);
    registry.install(cx);
    let view = if existing.is_some() {
        smart_editor(existing, ui.clone(), window, cx)
    } else {
        Registry::run("library.new-smart-playlist", None, &ui, cx).expect("the palette opens the editor");
        Registry::open(ui.nav.current(cx), &ui, window, cx)
    };
    (ui, view)
}

fn open(cx: &mut TestAppContext, engine: Arc<dyn EngineApi>, existing: Option<Playlist>) -> &mut VisualTestContext {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let (_, cx) = cx.add_window_view(move |window, cx| Root::new(build(engine, existing, window, cx).1, window, cx));
    cx.simulate_resize(DESKTOP);
    frame(cx);
    frame(cx);
    cx
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn wait(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    frame(cx);
}

fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    cx.update(|window, cx| window.click(id, cx));
    frame(cx);
}

fn key(cx: &mut VisualTestContext, stroke: &str) {
    cx.simulate_keystrokes(stroke);
    frame(cx);
}

fn shown(cx: &mut VisualTestContext, text: &str) -> bool {
    cx.simulate_accessibility_activation();
    frame(cx);
    let json = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility tree");
    let tree: Value = serde_json::from_str(&json).expect("JSON");
    tree["nodes"].as_object().expect("nodes").values().any(|node| {
        ["label", "value", "description"]
            .iter()
            .any(|&attr| node["aria"][attr].as_str().is_some_and(|value| value.contains(text)))
    })
}

#[gpui_kit::test]
fn sentence_rules(cx: &mut TestAppContext) {
    let cx = open(cx, FakeEngine::new(), Some(playlist(jazz())));
    for word in ["Genre", "Jazz", "Last played", "not in the last", "90", "days"] {
        assert!(shown(cx, word), "{word}");
    }
    click(cx, ("smart-op", 0usize));
    assert!(shown(cx, "contains"));
    assert!(shown(cx, "starts with"));
    assert!(!shown(cx, "between"));
    key(cx, "escape");
    click(cx, ("smart-op", 1usize));
    assert!(shown(cx, "in the last"));
    assert!(!shown(cx, "contains"));
    assert!(!shown(cx, "less than"));
}

#[gpui_kit::test]
fn edit_existing(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut saved = jazz();
    saved.match_all = false;
    saved.sort = TrackSort::default();
    saved.limit = Some(37);
    saved.rules.push(rule(
        F::DurationMs,
        Op::Between,
        V::Range {
            from: 63_000.,
            to: 208_500.,
        },
        false,
    ));
    let cx = open(cx, engine.clone(), Some(playlist(saved.clone())));
    for word in ["Sunday morning", "any", "37", "1:03", "3:28.5"] {
        assert!(shown(cx, word), "{word}");
    }
    click(cx, "smart-save");
    assert_eq!(
        engine.intents(),
        vec![Intent::Playlist(PlaylistIntent::SaveSmart {
            id: Some(PlaylistId(27)),
            name: "Sunday morning".into(),
            rules: saved
        })]
    );
}

#[gpui_kit::test]
fn save_sends_the_rules(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let cx = open(cx, engine.clone(), None);
    assert!(shown(cx, "Enter a playlist name"));
    click(cx, "smart-name");
    cx.simulate_input("  Still waiting  ");
    frame(cx);
    assert!(shown(cx, "Complete every rule"));
    click(cx, "smart-gems");
    click(cx, "smart-save");
    assert_eq!(
        engine.intents(),
        vec![Intent::Playlist(PlaylistIntent::SaveSmart {
            id: None,
            name: "Still waiting".into(),
            rules: rules(vec![
                rule(F::Rating, Op::GreaterThan, V::Number(3.), false),
                rule(F::LastPlayed, Op::WithinDays, V::Days(365), true),
            ]),
        })]
    );
}

#[gpui_kit::test]
fn keyboard_only(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let cx = open(cx, engine.clone(), Some(playlist(jazz())));
    // From the name past Cancel and Save to the quantifier.
    key(cx, "tab tab tab");
    key(cx, "enter");
    assert!(shown(cx, "any"));
    key(cx, "escape");
    assert!(!shown(cx, "any"));
    key(cx, "enter");
    key(cx, "down down enter");
    assert!(shown(cx, "any"));
    key(cx, "escape");
    assert!(shown(cx, "Discard changes?"));
    assert!(engine.intents().is_empty());
}

#[gpui_kit::test]
fn not_analysed_yet(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut tempo = rules(vec![rule(F::Bpm, Op::GreaterThan, V::Number(0.), false)]);
    engine.answer(
        Query::Tracks {
            sort: tempo.sort,
            filter: TrackFilter::Rules(tempo.clone()),
            offset: 0,
            limit: 1,
        },
        answer("Known"),
    );
    tempo.rules[0].value = V::Number(120.);
    tempo.rules.push(rule(F::Key, Op::Is, V::Text("8A".into()), false));
    let cx = open(cx, engine, Some(playlist(tempo)));
    assert!(shown(cx, "without a known tempo or key"));
    assert!(shown(cx, t!("smart.known-bpm", count = 17).as_ref()));
    click(cx, ("smart-remove", 1usize));
    click(cx, ("smart-remove", 0usize));
    assert!(!shown(cx, "known tempo"));
}

// Hold individual replies so the old request can complete last.
struct Delayed {
    inner: Arc<FakeEngine>,
    pending: Mutex<Vec<(Query, oneshot::Sender<QueryResult>)>>,
}

impl EngineApi for Delayed {
    fn dispatch(&self, intent: Intent) {
        self.inner.dispatch(intent);
    }
    fn slices(&self) -> &Slices {
        self.inner.slices()
    }
    fn frame(&self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>> {
        self.inner.frame(instance)
    }
    fn next_notice(&self) -> BoxFut<'static, Notice> {
        self.inner.next_notice()
    }
    fn next_request(&self) -> BoxFut<'static, UiRequest> {
        self.inner.next_request()
    }
    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        self.inner.tap()
    }
    fn mono_ms(&self) -> u64 {
        self.inner.mono_ms()
    }
    fn next_seek_sequence(&self) -> u64 {
        self.inner.next_seek_sequence()
    }

    fn query(&self, query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        if matches!(
            query,
            Query::Tracks {
                filter: TrackFilter::Rules(_),
                ..
            }
        ) {
            let (tx, rx) = oneshot::channel();
            self.pending.lock().expect("pending").push((query, tx));
            Box::pin(async move { Ok(rx.await.expect("reply")) })
        } else {
            self.inner.query(query)
        }
    }
}

#[gpui_kit::test]
fn live_preview(cx: &mut TestAppContext) {
    let engine = Arc::new(Delayed {
        inner: FakeEngine::new(),
        pending: Mutex::default(),
    });
    let cx = open(cx, engine.clone(), None);
    click(cx, ("smart-value", 0usize));
    cx.simulate_input("J");
    frame(cx);
    wait(cx, 180);
    cx.simulate_input("azz");
    frame(cx);
    wait(cx, 249);
    assert!(engine.pending.lock().unwrap().is_empty());
    wait(cx, 1);
    let (query, first) = engine.pending.lock().unwrap().remove(0);
    assert_eq!(
        query,
        preview(rules(vec![rule(F::Genre, Op::Is, V::Text("Jazz".into()), false)]))
    );
    first.send(answer("The first result")).unwrap();
    frame(cx);
    assert!(shown(cx, t!("kit.songs", count = 17).as_ref()));
    assert!(shown(cx, "The Terraces"));
    assert!(shown(cx, "3:18"));
    cx.simulate_input("a");
    frame(cx);
    wait(cx, 250);
    let (_, stale) = engine.pending.lock().unwrap().remove(0);
    assert!(shown(cx, "The first result"));
    cx.simulate_input("b");
    frame(cx);
    wait(cx, 250);
    let (_, last) = engine.pending.lock().unwrap().remove(0);
    last.send(answer("The latest result")).unwrap();
    frame(cx);
    let _ = stale.send(answer("Too late"));
    frame(cx);
    assert!(shown(cx, "The latest result"));
    assert!(!shown(cx, "Too late"));
}

struct Host(AnyView);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

#[gpui_kit::test]
fn playlist_entries_and_back(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.answer(Query::Playlists, QueryResult::Playlists(vec![playlist(jazz())]));
    let ui = cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(
                Route {
                    kind: RouteKind::Playlists,
                    id: None,
                    text: None,
                },
                cx,
            ),
        };
        ui.share(cx);
        let mut registry = Registry::default();
        au_ui_library::register(&mut registry);
        registry.install(cx);
        ui
    });
    let mut host = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = Registry::open(ui.nav.current(cx), &ui, window, cx);
        let built = cx.new(|_| Host(page));
        host = Some(built.clone());
        Root::new(built, window, cx)
    });
    let host = host.expect("host");
    let visit = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let page = Registry::open(ui.nav.current(cx), &ui, window, cx);
            host.update(cx, |view, cx| {
                view.0 = page;
                cx.notify();
            });
        });
        frame(cx);
        frame(cx);
    };
    cx.simulate_resize(DESKTOP);
    frame(cx);
    frame(cx);
    click(cx, "playlist-new-smart");
    visit(cx);
    assert!(shown(cx, "Unplayed gems"));
    key(cx, "escape");
    visit(cx);
    click(cx, ("playlist-art", 1usize));
    assert!(shown(cx, "Clear selection"));
    click(cx, ("playlist-art", 1usize));
    visit(cx);
    assert!(shown(cx, "No songs match these rules"));
    click(cx, "playlist-edit-rules");
    visit(cx);
    assert!(shown(cx, "Jazz"));
    click(cx, ("smart-remove", 0usize));
    cx.update(|_, cx| {
        ui.nav.go(
            Route {
                kind: RouteKind::Playlists,
                id: None,
                text: None,
            },
            cx,
        )
    });
    visit(cx);
    cx.update(|_, cx| ui.nav.back(cx));
    visit(cx);
    assert!(!shown(cx, "Jazz"));
    assert!(shown(cx, "Last played"));
    assert!(engine.intents().is_empty());
}

#[test]
fn pictures() {
    for (name, dimensions, mode) in [
        ("smart/desktop-dark", DESKTOP, ThemeMode::Dark),
        ("smart/desktop-light", DESKTOP, ThemeMode::Light),
        ("smart/phone", size(px(360.), px(640.)), ThemeMode::Dark),
    ] {
        shot(name, dimensions, mode, |window, cx| {
            let engine = FakeEngine::new();
            engine.answer(preview(jazz()), answer("Down by the river"));
            build(engine, Some(playlist(jazz())), window, cx).1
        });
    }
}

#[gpui_kit::test]
fn uncapped_rules_do_not_advertise_a_hundred_song_limit(cx: &mut TestAppContext) {
    let mut rules = jazz();
    rules.limit = None;
    let cx = open(cx, FakeEngine::new(), Some(playlist(rules)));
    assert!(!shown(cx, "100 songs"));
    click(cx, "smart-capped");
    assert!(shown(cx, "100"));
}
