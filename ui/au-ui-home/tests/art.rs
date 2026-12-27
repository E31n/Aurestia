//! The character under the hand, and pictures that somebody drops or pastes.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod support;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{EngineApi as _, HomeIntent, Intent, Query, QueryResult};
use au_contracts::home::{ArtPreview, ArtProblem, ArtRef, EditOp, Hero, HomeDoc, Point as Place};
use au_home::edit::apply;
use au_testkit::FakeEngine;
use au_ui_kit::{set_theme, t};
use gpui_kit::component::Root;
use gpui_kit::{
    Bounds, ClipboardEntry, ClipboardItem, ExternalPaths, FileDropEvent, Image, ImageFormat, Keystroke, Modifiers,
    MouseButton, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px, size,
};
use image::{Rgba, RgbaImage};
use serde_json::json;
use support::{document, engine, fixture, page};

const LINK: &str = "https://pictures.example/post/7";

/// Two tiles, and somebody in the middle. The second tile covers a part of them.
fn lobby() -> HomeDoc {
    let mut doc: HomeDoc = serde_json::from_value(json!({"id":"local", "layouts":{"landscape":{"tiles":[
        {"id":"one","widget":"library","rect":[10,10,20,12]},
        {"id":"two","widget":"clock","rect":[40,10,20,12]}
    ]}, "portrait":{"tiles":[{"id":"small","widget":"clock","rect":[12,20,30,20]}]}}}))
    .expect("lobby");
    let mut hero = document().hero.expect("a character");
    hero.anchor = Place { x: 0.5, y: 1. };
    hero.height = 0.9;
    doc.hero = Some(hero);
    doc
}

fn paint(view: &mut VisualTestContext) {
    view.run_until_parked();
    view.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn open(cx: &mut TestAppContext, fake: Arc<FakeEngine>) -> &mut VisualTestContext {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&fake.slices().theme.borrow(), cx);
    });
    let (_, view) = cx.add_window_view(|window, cx| {
        let (_, lobby) = page(au_ui_kit::home(), fake, window, cx);
        Root::new(lobby, window, cx)
    });
    view.simulate_resize(size(px(1280.), px(720.)));
    view.simulate_accessibility_activation();
    paint(view);
    view
}

fn labels(view: &mut VisualTestContext) -> String {
    paint(view);
    view.update(|window, _| window.debug_a11y_tree_json()).expect("tree")
}

fn p(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

/// Inside of them, where no tile lies. A loose lobby keeps its full size.
fn chest() -> Point<Pixels> {
    p(640., 360.)
}

fn key(v: &mut VisualTestContext, keys: &str) {
    for k in keys.split(' ') {
        v.simulate_keystrokes(k);
        paint(v);
    }
}

fn bounds(v: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    paint(v);
    v.debug_bounds(name).expect(name)
}

fn press(v: &mut VisualTestContext, at: Point<Pixels>) {
    v.simulate_click(at, Modifiers::none());
    paint(v);
}

fn pull(v: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    v.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    v.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    paint(v);
}

fn let_go(v: &mut VisualTestContext, at: Point<Pixels>) {
    v.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    paint(v);
}

fn turn(v: &mut VisualTestContext, at: Point<Pixels>, by: f32) {
    v.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(p(0., by)),
        ..ScrollEvent::default()
    });
    paint(v);
}

fn wait(v: &mut VisualTestContext, ms: u64) {
    v.executor().advance_clock(Duration::from_millis(ms));
    paint(v);
}

/// What was changed and taken back, oldest first.
fn changes(fake: &FakeEngine) -> Vec<HomeIntent> {
    fake.intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Home(change @ (HomeIntent::Edit { .. } | HomeIntent::Undo)) => Some(change),
            _ => None,
        })
        .collect()
}

/// The engine carries out everything from `start` on.
fn replay(v: &mut VisualTestContext, fake: &FakeEngine, start: usize) {
    let mut home = (**fake.slices().home.borrow()).clone();
    for change in &changes(fake)[start..] {
        if let HomeIntent::Edit { op } = change {
            home.doc = Arc::new(apply(&home.doc, op).expect("valid edit"));
        }
    }
    fake.set_home(home);
    paint(v);
}

/// The only change from `start` on, which is one of the character.
fn new_hero(fake: &FakeEngine, start: usize) -> Option<Hero> {
    match &changes(fake)[start..] {
        [
            HomeIntent::Edit {
                op: EditOp::SetHero { hero },
            },
        ] => hero.clone(),
        other => panic!("one change of the character, not {}", other.len()),
    }
}

#[track_caller]
fn near(a: f32, b: f32, by: f32) {
    assert!((a - b).abs() <= by, "{a} is not {b}");
}

struct Sample(PathBuf);

impl Sample {
    /// `clear`: only the middle is painted.
    fn picture(name: &str, clear: bool) -> Self {
        let sample = Self::new(&format!("{name}.png"));
        RgbaImage::from_fn(40, 60, |x, y| {
            if clear && !((10..30).contains(&x) && (10..50).contains(&y)) {
                Rgba([0, 0, 0, 0])
            } else {
                Rgba([200, 90, 60, 255])
            }
        })
        .save(&sample.0)
        .expect("sample picture");
        sample
    }

    fn new(name: &str) -> Self {
        Self(std::env::temp_dir().join(format!("aurestia-art-{}-{name}", std::process::id())))
    }

    fn art(&self) -> ArtRef {
        ArtRef::File {
            path: self.0.to_str().expect("a plain path").into(),
        }
    }

    fn drag_in(&self, v: &mut VisualTestContext) {
        v.simulate_event(FileDropEvent::Entered {
            position: chest(),
            paths: ExternalPaths([self.0.clone()].into_iter().collect()),
        });
        paint(v);
    }

    fn drop_on(&self, v: &mut VisualTestContext) {
        self.drag_in(v);
        v.simulate_event(FileDropEvent::Submit { position: chest() });
        paint(v);
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[gpui_kit::test]
fn dragging_the_character_moves_it(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    key(v, "e");
    assert!(v.debug_bounds("editor-character").is_none());
    let to = chest() + p(90., -45.);
    pull(v, chest(), to);
    let frame = bounds(v, "editor-character");
    near(frame.center().x.as_f32(), 730., 1.);
    near(frame.bottom().as_f32(), 675., 1.);
    assert!(changes(&fake).is_empty(), "nothing is sent while the hand moves");
    let_go(v, to);
    let hero = new_hero(&fake, 0).expect("still there");
    near(hero.anchor.x, 0.5 + 90. / 1280., 0.001);
    near(hero.anchor.y, 1. - 45. / 720., 0.001);
    assert_eq!(hero.height, 0.9);
    let waiting = bounds(v, "editor-character");
    near(waiting.center().x.as_f32(), 730., 1.);
    near(waiting.bottom().as_f32(), 675., 1.);
    let moved = t!("editor.moved", name = t!("editor.character").as_str());
    assert!(labels(v).contains(&*moved));
    replay(v, &fake, 0);
    let there = bounds(v, "editor-character");
    near(there.center().x.as_f32(), 730., 1.);
    near(there.bottom().as_f32(), 675., 1.);
}

#[gpui_kit::test]
fn a_press_only_chooses_it(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    key(v, "e");
    press(v, chest());
    assert!(v.debug_bounds("editor-character").is_some());
    press(v, p(172., 108.));
    assert!(v.debug_bounds("editor-character").is_none(), "a tile is chosen instead");
    assert!(changes(&fake).is_empty());
}

#[gpui_kit::test]
fn the_wheel_scales_it(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    key(v, "e");
    for _ in 0..3 {
        turn(v, chest(), 48.);
        wait(v, 200);
    }
    assert!(changes(&fake).is_empty(), "the wheel has not rested yet");
    let larger = (3. * 48. * 0.0012_f32).exp();
    let width = bounds(v, "editor-character").size.width.as_f32();
    near(width, 0.9 * 720. * 0.6 * larger, 1.5);
    wait(v, 150);
    let hero = new_hero(&fake, 0).expect("still there");
    near(hero.height, 0.9 * larger, 0.001);
    replay(v, &fake, 0);
    turn(v, chest(), -48.);
    wait(v, 350);
    assert!(new_hero(&fake, 1).expect("still there").height < hero.height);
}

#[gpui_kit::test]
fn a_turn_of_the_wheel_is_not_lost(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    key(v, "e");
    turn(v, chest(), 48.);
    key(v, "e");
    assert!(new_hero(&fake, 0).expect("still there").height > 0.9);
    wait(v, 400);
    assert_eq!(changes(&fake).len(), 1);
}

#[gpui_kit::test]
fn a_tile_wins_over_the_character(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    key(v, "e");
    let both = p(460., 110.);
    turn(v, both, 48.);
    wait(v, 400);
    assert!(changes(&fake).is_empty());
    pull(v, both, both + p(0., 200.));
    assert!(v.debug_bounds("editor-character").is_none());
    let_go(v, both + p(0., 200.));
    assert!(matches!(
        changes(&fake).as_slice(),
        [HomeIntent::Edit { op: EditOp::MoveTiles { tiles, .. } }] if tiles.iter().any(|t| t.id == "two")
    ));
}

#[gpui_kit::test]
fn character_size_buttons_keep_the_feet_and_reactions(cx: &mut TestAppContext) {
    let doc = lobby();
    let original = doc.hero.clone().expect("character");
    let fake = engine(fixture(doc));
    let v = open(cx, fake.clone());
    key(v, "e");
    press(v, chest());
    let plus = bounds(v, "character-larger");
    press(v, plus.center());
    let bigger = new_hero(&fake, 0).expect("larger character");
    assert!(bigger.height > original.height);
    assert_eq!(bigger.anchor, original.anchor);
    assert_eq!(bigger.reactions, original.reactions);
    replay(v, &fake, 0);
    let minus = bounds(v, "character-smaller");
    press(v, minus.center());
    let restored = new_hero(&fake, 1).expect("smaller character");
    assert!((restored.height - original.height).abs() < 0.001);
}

#[gpui_kit::test]
fn a_transient_single_skin_does_not_download(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    key(v, "e");
    press(v, chest());
    let replace = bounds(v, "editor-replace");
    press(v, replace.center());
    key(v, "r e m n a n t");
    assert!(labels(v).contains("Remnant"));
    key(
        v,
        "backspace backspace backspace backspace backspace backspace backspace",
    );
    wait(v, 500);
    assert!(!fake.asked().iter().any(|q| matches!(q, Query::ArtPreview { .. })));
}

#[gpui_kit::test]
fn the_buttons_of_the_character_stay_clear_of_tiles(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    key(v, "e");
    press(v, chest());
    let usual = bounds(v, "character-bar");
    let mut doc = lobby();
    let unit = bounds(v, "editor-two").size.width.as_f32() / 20.;
    let corner = bounds(v, "editor-two").origin - p(40. * unit, 10. * unit);
    let there = usual.center() - corner;
    let tiles = &mut doc.layouts.landscape.tiles;
    tiles[1].rect.x = (there.x.as_f32() / unit).round();
    tiles[1].rect.y = (there.y.as_f32() / unit - 6.).round().max(0.);
    let mut home = (**fake.slices().home.borrow()).clone();
    home.doc = Arc::new(doc);
    fake.set_home(home);
    paint(v);
    let tile = bounds(v, "editor-two");
    assert!(tile.intersects(&usual), "the tile lies where the buttons were");
    let bar = bounds(v, "character-bar");
    assert!(!bar.intersects(&tile) && !bar.intersects(&bounds(v, "editor-one")));
}

#[gpui_kit::test]
fn a_transparent_picture_becomes_the_character(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    let sample = Sample::picture("clear", true);
    sample.drag_in(v);
    assert!(v.debug_bounds("editor-drop").is_some());
    v.simulate_event(FileDropEvent::Exited);
    paint(v);
    assert!(v.debug_bounds("editor-drop").is_none());
    assert!(changes(&fake).is_empty());
    sample.drop_on(v);
    let old = lobby().hero.expect("a character");
    let expected = Hero {
        art: sample.art(),
        ..old
    };
    assert!(new_hero(&fake, 0) == Some(expected));
    assert!(v.debug_bounds("editor-drop").is_none());
    assert!(v.debug_bounds("editor-one").is_some(), "the lobby is loose now");
    assert!(
        v.debug_bounds("editor-character").is_some(),
        "and the character is chosen"
    );
}

#[gpui_kit::test]
fn the_first_character_gets_a_place(cx: &mut TestAppContext) {
    let mut doc = lobby();
    doc.hero = None;
    let fake = engine(fixture(doc));
    let v = open(cx, fake.clone());
    Sample::picture("first", true).drop_on(v);
    let hero = new_hero(&fake, 0).expect("a character");
    assert_eq!((hero.anchor.x, hero.anchor.y, hero.height), (0.4, 1., 0.95));
}

#[gpui_kit::test]
fn an_opaque_one_the_scene(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    // GPUI drops nothing on an element when the last thing used was a key. The lobby takes it all the same.
    key(v, "e e");
    let sample = Sample::picture("opaque", false);
    sample.drop_on(v);
    let changes = changes(&fake);
    let [
        HomeIntent::Edit {
            op: EditOp::SetScene { scene },
        },
    ] = changes.as_slice()
    else {
        panic!("one change of the background, not {changes:?}, {:?}", labels(v));
    };
    assert!(scene.art == sample.art());
    assert_eq!(scene.dim, 0.25);
    assert_eq!(scene.focal, lobby().scene.focal);
    assert!(v.debug_bounds("editor-one").is_some());
}

#[gpui_kit::test]
fn the_chip_offers_the_other_choice(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    let clear = Sample::picture("offer-clear", true);
    clear.drop_on(v);
    let words = t!("editor.use-background");
    assert!(labels(v).contains(&*words));
    let offer = bounds(v, "editor-offer");
    assert!(!offer.intersects(&bounds(v, "editor-undo")));
    press(v, offer.center());
    assert!(matches!(
        changes(&fake).as_slice(),
        [
            HomeIntent::Edit { op: EditOp::SetHero { .. } },
            HomeIntent::Undo,
            HomeIntent::Edit { op: EditOp::SetScene { scene } },
        ] if scene.art == clear.art()
    ));
    assert!(v.debug_bounds("editor-offer").is_none(), "only once");
    assert!(v.debug_bounds("editor-undo").is_some());

    let opaque = Sample::picture("offer-opaque", false);
    opaque.drop_on(v);
    let words = t!("editor.use-character");
    assert!(labels(v).contains(&*words));
    let offer = bounds(v, "editor-offer");
    press(v, offer.center());
    assert!(matches!(
        &changes(&fake)[3..],
        [
            HomeIntent::Edit { op: EditOp::SetScene { .. } },
            HomeIntent::Undo,
            HomeIntent::Edit { op: EditOp::SetHero { hero: Some(hero) } },
        ] if hero.art == opaque.art()
    ));
}

#[gpui_kit::test]
fn what_is_no_picture_changes_nothing(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    let words = t!("editor.art-not-an-image");
    for name in ["notes.txt", "broken.png"] {
        let sample = Sample::new(name);
        std::fs::write(&sample.0, "only words").expect("sample file");
        sample.drop_on(v);
        assert!(labels(v).contains(&*words), "{name}");
        assert!(v.debug_bounds("editor-undo").is_none(), "there is nothing to undo");
        let note = bounds(v, "editor-note");
        press(v, note.center());
        assert!(v.debug_bounds("editor-note").is_none());
    }
    let picture = Image {
        format: ImageFormat::Png,
        bytes: Vec::new(),
        id: 1,
    };
    for (item, words) in [
        (ClipboardItem::new_image(&picture), t!("editor.save-first")),
        (
            ClipboardItem::new_string("only words".into()),
            t!("editor.nothing-to-paste"),
        ),
    ] {
        v.update(|_, cx| cx.write_to_clipboard(item));
        key(v, "ctrl-v");
        assert!(labels(v).contains(&*words));
    }
    assert!(changes(&fake).is_empty());
    let asked = fake.asked();
    assert!(!asked.iter().any(|query| matches!(query, Query::ArtPreview { .. })));
}

#[gpui_kit::test]
fn a_link_is_checked_first(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    let query = Query::ArtPreview { link: LINK.into() };
    v.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(format!(" {LINK}\n"))));
    let mut texts = BTreeSet::new();
    for (problem, words) in [
        (ArtProblem::Offline, t!("editor.art-offline")),
        (ArtProblem::NotAnImage, t!("editor.art-not-an-image")),
        (ArtProblem::TooLarge, t!("editor.art-too-large")),
        (ArtProblem::Blocked, t!("editor.art-blocked")),
        (ArtProblem::NotFound, t!("editor.art-not-found")),
    ] {
        fake.answer(query.clone(), QueryResult::ArtPreview(Err(problem)));
        key(v, "ctrl-v");
        assert!(labels(v).contains(&*words), "{problem:?}");
        texts.insert(words.to_string());
    }
    assert_eq!(texts.len(), 5, "each one has its own text");
    assert!(changes(&fake).is_empty());
    assert!(v.debug_bounds("editor-one").is_none(), "the lobby stays fixed");
    assert!(fake.asked().contains(&query));

    for (has_alpha, fallback) in [(true, "muse-01"), (false, "dawn-relay")] {
        let start = changes(&fake).len();
        let url = format!("https://pictures.example/{fallback}.png");
        fake.answer(
            query.clone(),
            QueryResult::ArtPreview(Ok(ArtPreview {
                link: LINK.into(),
                image_url: url.clone(),
                page: None,
                path: String::new(),
                width: 40,
                height: 60,
                bytes: 900,
                has_alpha,
            })),
        );
        key(v, "ctrl-v");
        let art = match &changes(&fake)[start..] {
            [
                HomeIntent::Edit {
                    op: EditOp::SetHero { hero: Some(hero) },
                },
            ] if has_alpha => hero.art.clone(),
            [
                HomeIntent::Edit {
                    op: EditOp::SetScene { scene },
                },
            ] if !has_alpha => scene.art.clone(),
            _ => panic!("one change of the right plane"),
        };
        let expected = ArtRef::Link {
            url,
            fallback: fallback.into(),
        };
        assert!(art == expected);
        assert!(v.debug_bounds("editor-one").is_some());
    }
}

#[gpui_kit::test]
fn delete_and_undo(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    key(v, "e");
    press(v, chest());
    key(v, "right");
    near(new_hero(&fake, 0).expect("still there").anchor.x, 0.51, 0.0001);
    replay(v, &fake, 0);
    key(v, "up");
    near(new_hero(&fake, 1).expect("still there").anchor.y, 0.99, 0.0001);
    replay(v, &fake, 1);
    key(v, "delete");
    assert!(new_hero(&fake, 2).is_none());
    replay(v, &fake, 2);
    assert!(v.debug_bounds("editor-character").is_none());
    assert!(v.debug_bounds("editor-one").is_some(), "the tiles stay");
    let chip = bounds(v, "editor-undo");
    press(v, chip.center());
    assert!(matches!(changes(&fake).last(), Some(HomeIntent::Undo)));
    assert_eq!(changes(&fake).len(), 4);
}

#[gpui_kit::test]
fn mirror(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    key(v, "h");
    assert!(changes(&fake).is_empty(), "a fixed lobby stays as it is");
    key(v, "e h");
    assert!(new_hero(&fake, 0).expect("still there").flip);
    replay(v, &fake, 0);
    press(v, chest());
    let button = bounds(v, "editor-mirror");
    press(v, button.center());
    assert!(!new_hero(&fake, 1).expect("still there").flip);
}

#[gpui_kit::test]
fn replace_keeps_the_pose_in_one_edit(cx: &mut TestAppContext) {
    let mut doc = lobby();
    let hero = doc.hero.as_mut().expect("character");
    hero.flip = true;
    let mut expected = hero.clone();
    let fake = engine(fixture(doc));
    let v = open(cx, fake.clone());
    key(v, "e");
    press(v, chest());
    let replace = bounds(v, "editor-replace");
    press(v, replace.center());
    assert!(labels(v).contains(t!("editor.paste-link").as_str()));
    let previews = fake
        .asked()
        .into_iter()
        .filter(|q| matches!(q, Query::ArtPreview { .. }))
        .count();
    assert_eq!(previews, 0, "opening the gallery never downloads a grid");
    key(v, "s u r t r");
    wait(v, 500);
    assert!(labels(v).contains("Prelude to Transcendence"));
    assert!(!fake.asked().iter().any(|q| matches!(q, Query::ArtPreview { .. })));
    key(v, "enter");
    wait(v, 500);
    assert!(changes(&fake).is_empty(), "first choice narrows the list");
    let links: Vec<_> = fake
        .asked()
        .into_iter()
        .filter_map(|q| match q {
            Query::ArtPreview { link } => Some(link),
            _ => None,
        })
        .collect();
    assert_eq!(links.len(), 1);
    assert!(links[0].ends_with("/Surtr%20-%20Base.webp"));
    key(v, "enter");
    let changed = new_hero(&fake, 0).expect("replacement");
    assert!(matches!(&changed.art, ArtRef::Link { url, .. } if url.ends_with("/Surtr%20-%20Base.webp")));
    expected.art = changed.art.clone();
    assert_eq!(changed, expected);
    assert!(v.debug_bounds("editor-sheet").is_none());
}

#[gpui_kit::test]
fn clipboard_picture_file_still_goes_directly_to_the_character(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    let sample = Sample::picture("clipboard-opaque", false);
    let files = ExternalPaths([sample.0.clone()].into_iter().collect());
    v.update(|_, cx| cx.write_to_clipboard(ClipboardEntry::ExternalPaths(files).into()));
    key(v, "e");
    for id in ["editor-character-menu", "character-paste"] {
        let button = bounds(v, id);
        press(v, button.center());
    }
    assert_eq!(new_hero(&fake, 0).expect("pasted character").art, sample.art());
    assert!(v.debug_bounds("art-link-dialog").is_none());
}

#[gpui_kit::test]
fn explicit_paste_keeps_an_opaque_picture_on_the_character(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    fake.answer(
        Query::ArtPreview { link: LINK.into() },
        QueryResult::ArtPreview(Ok(ArtPreview {
            link: LINK.into(),
            image_url: LINK.into(),
            page: None,
            path: String::new(),
            width: 40,
            height: 60,
            bytes: 900,
            has_alpha: false,
        })),
    );
    v.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(LINK.into())));
    key(v, "e");
    press(v, chest());
    let replace = bounds(v, "editor-replace");
    press(v, replace.center());
    key(v, "p a s t e enter");
    assert!(v.debug_bounds("editor-sheet").is_none());
    assert!(v.debug_bounds("art-link-dialog").is_some());
    assert!(changes(&fake).is_empty());
    key(v, "ctrl-v");
    assert!(!fake.asked().iter().any(|q| matches!(q, Query::ArtPreview { .. })));
    key(v, "enter");
    let hero = new_hero(&fake, 0).expect("character");
    assert!(matches!(hero.art, ArtRef::Link { url, .. } if url == LINK));
    assert!(v.debug_bounds("editor-offer").is_none());
}

#[gpui_kit::test]
fn saved_character_is_loaded_only_when_its_card_is_visible(cx: &mut TestAppContext) {
    use au_contracts::home::{LobbyPreview, PresetSummary};
    use au_contracts::ids::PresetId;

    let mut home = fixture(lobby());
    let preset = PresetId(45);
    home.presets.push(PresetSummary {
        id: preset,
        name: "Cobalt".into(),
        builtin: false,
        active: false,
        skin: home.doc.skin.id.clone(),
    });
    let mut saved = lobby();
    let art = ArtRef::Link {
        url: LINK.into(),
        fallback: "muse-01".into(),
    };
    saved.hero.as_mut().expect("saved hero").art = art.clone();
    let answer = LobbyPreview {
        doc: saved,
        scene: home.scene.clone(),
        hero: home.hero.clone(),
    };
    let fake = engine(home);
    let query = Query::Lobby { preset };
    fake.answer(query.clone(), QueryResult::Lobby(Box::new(answer)));
    let v = open(cx, fake.clone());
    key(v, "e");
    press(v, chest());
    let replace = bounds(v, "editor-replace");
    press(v, replace.center());
    assert!(!fake.asked().contains(&query));
    key(v, "c o b a l t");
    assert!(fake.asked().contains(&query));
    key(v, "enter");
    assert_eq!(new_hero(&fake, 0).expect("character").art, art);
}

#[gpui_kit::test]
fn character_menu_opens_the_same_picker(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    v.simulate_mouse_down(chest(), MouseButton::Right, Modifiers::none());
    v.simulate_mouse_up(chest(), MouseButton::Right, Modifiers::none());
    let replace = bounds(v, "editor-replace");
    press(v, replace.center());
    assert!(labels(v).contains("Amiya"));
    key(v, "escape");
    let character = bounds(v, "editor-character-menu");
    press(v, character.center());
    let replace = bounds(v, "editor-replace");
    press(v, replace.center());
    assert!(labels(v).contains("Amiya"));
    key(v, "escape");
    assert!(changes(&fake).is_empty());
}

#[gpui_kit::test]
fn ctrl_minus_is_not_ours(cx: &mut TestAppContext) {
    let fake = engine(fixture(lobby()));
    let v = open(cx, fake.clone());
    key(v, "e");
    let before = bounds(v, "editor-one");
    let taken = v.update(|window, cx| {
        let minus = Keystroke::parse("ctrl--").expect("shortcut");
        window.dispatch_keystroke(minus, cx)
    });
    assert!(!taken, "it is left to the app");
    assert_eq!(bounds(v, "editor-one"), before);
    assert!(changes(&fake).is_empty());
}
