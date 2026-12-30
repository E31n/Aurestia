//! The queue panel, seen through FakeEngine.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{
    Intent, ItemOrigin, PlayTarget, Query, QueryResult, QueueIntent, QueueItem, QueuePage, QueueSlice, QueueSummary,
    TrackPage,
};
use au_contracts::ids::{AlbumId, ArtistId, QueueId, TrackId};
use au_contracts::model::{AlbumRef, ArtistRef, Track};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, UiCx, set_theme};
use au_ui_player::queue::QueueView;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    ElementId, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};
use serde_json::Value;

const PAGE: u32 = 200;

fn route() -> Route {
    Route {
        kind: RouteKind::Queue,
        id: None,
        text: None,
    }
}

fn frame(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
}

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>) -> (Entity<QueueView>, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(route(), cx),
        };
        ui.share(cx);
        ui
    });
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let built = QueueView::new(ui.clone(), cx);
        view = Some(built.clone());
        Root::new(built, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    frame(cx);
    (view.expect("the queue view is built"), cx)
}

fn item(ordinal: u32, title: &str, origin: ItemOrigin) -> QueueItem {
    QueueItem {
        ordinal,
        track: TrackId(i64::from(ordinal) + 1),
        title: title.to_owned(),
        artist: format!("Artist {ordinal}"),
        cover: None,
        duration_ms: 180_000 + ordinal * 1_000,
        origin,
    }
}

fn items(total: u32, origin: ItemOrigin) -> Vec<QueueItem> {
    (0..total)
        .map(|ordinal| item(ordinal, &format!("Song {ordinal}"), origin))
        .collect()
}

fn summary(id: i64, name: &str, icon: &str, count: u32, title: Option<&str>, position_ms: u32) -> QueueSummary {
    QueueSummary {
        id: QueueId(id),
        name: name.to_owned(),
        icon: icon.to_owned(),
        count,
        current_title: title.map(str::to_owned),
        position_ms,
        speed: 1.0,
    }
}

fn queue_slice(
    active: i64,
    revision: u64,
    count: u32,
    place: Option<u32>,
    current: Option<QueueItem>,
    next: Vec<QueueItem>,
    queues: Vec<QueueSummary>,
) -> QueueSlice {
    QueueSlice {
        active: QueueId(active),
        queues,
        count,
        current,
        place,
        next,
        after_current_ms: 0,
        shuffle: Default::default(),
        repeat: Default::default(),
        revision,
    }
}

fn queue_query(queue: Option<QueueId>, offset: u32) -> Query {
    Query::Queue {
        queue,
        offset,
        limit: PAGE,
    }
}

fn answer_page(
    engine: &FakeEngine,
    queue: Option<QueueId>,
    offset: u32,
    items: Vec<QueueItem>,
    total: u32,
    revision: u64,
) {
    engine.answer(
        queue_query(queue, offset),
        QueryResult::Queue(QueuePage {
            items,
            total,
            offset,
            revision,
        }),
    );
}

fn answer_pages(engine: &FakeEngine, queue: Option<QueueId>, all: &[QueueItem], revision: u64) {
    let total = all.len() as u32;
    let mut offset = 0;
    while offset < total {
        let end = (offset + PAGE).min(total);
        answer_page(
            engine,
            queue,
            offset,
            all[offset as usize..end as usize].to_vec(),
            total,
            revision,
        );
        offset += PAGE;
    }
}

fn queue_queries(engine: &FakeEngine, from: usize) -> Vec<(Option<QueueId>, u32)> {
    engine
        .asked()
        .into_iter()
        .skip(from)
        .filter_map(|query| match query {
            Query::Queue { queue, offset, .. } => Some((queue, offset)),
            _ => None,
        })
        .collect()
}

fn tree(cx: &mut VisualTestContext) -> Value {
    cx.simulate_accessibility_activation();
    frame(cx);
    let json = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility gives a tree");
    serde_json::from_str(&json).expect("the tree is JSON")
}

fn nodes(cx: &mut VisualTestContext) -> Vec<Value> {
    tree(cx)["nodes"]
        .as_object()
        .expect("it has nodes")
        .values()
        .cloned()
        .collect()
}

fn labelled(nodes: &[Value], expected: &str) -> bool {
    nodes
        .iter()
        .any(|node| node["aria"]["role"].as_str() == Some("Label") && node["aria"]["value"].as_str() == Some(expected))
}

fn buttons_with(nodes: &[Value], part: &str) -> Vec<String> {
    nodes
        .iter()
        .filter(|node| node["aria"]["role"].as_str() == Some("Button"))
        .filter_map(|node| node["aria"]["label"].as_str())
        .filter(|label| label.contains(part))
        .map(str::to_owned)
        .collect()
}

fn has_button(nodes: &[Value], name: &str) -> bool {
    nodes
        .iter()
        .any(|node| node["aria"]["role"].as_str() == Some("Button") && node["aria"]["label"].as_str() == Some(name))
}

fn image_label(nodes: &[Value], name: &str) -> bool {
    nodes
        .iter()
        .any(|node| node["aria"]["role"].as_str() == Some("Image") && node["aria"]["label"].as_str() == Some(name))
}

fn center_of(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Point<Pixels> {
    frame(cx);
    let id = id.into();
    cx.update(|window, _| window.find(id).bounds().center())
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    frame(cx);
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn row_present(cx: &mut VisualTestContext, ordinal: u32) -> bool {
    present(cx, ("queue-item", ordinal))
}

fn click_id(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let at = center_of(cx, id);
    cx.simulate_click(at, Modifiers::none());
    frame(cx);
}

fn row_y(cx: &mut VisualTestContext, ordinal: u32) -> f32 {
    frame(cx);
    cx.update(|window, _| window.find(("queue-item", ordinal)).bounds().origin.y.as_f32())
}

fn drag_between(cx: &mut VisualTestContext, from: impl Into<ElementId>, to: impl Into<ElementId>) {
    let from = center_of(cx, from);
    let to = center_of(cx, to);
    cx.update(|window, cx| window.drag(from, to, cx));
    frame(cx);
}

fn begin_drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    frame(cx);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    frame(cx);
}

fn release(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    frame(cx);
}

#[gpui_kit::test]
fn arrows_skip_section_labels_and_space_plays_the_selection(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let all = items(4, ItemOrigin::Context);
    engine.set_queue(queue_slice(
        1,
        1,
        4,
        Some(0),
        Some(all[0].clone()),
        all[1..].to_vec(),
        vec![summary(1, "Main queue", "playlist", 4, Some("One"), 0)],
    ));
    answer_page(&engine, None, 0, all, 4, 1);
    let (_view, cx) = open(cx, engine.clone());
    click_id(cx, ("queue-item", 0u32));
    cx.simulate_keystrokes("down space");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::JumpTo {
            queue: QueueId(1),
            ordinal: 1
        }))
    );
}

#[gpui_kit::test]
fn row_actions_move_one_occurrence_or_remove_it_without_jumping(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut all = items(4, ItemOrigin::Context);
    all[3].track = all[1].track;
    engine.set_queue(queue_slice(
        1,
        1,
        4,
        Some(0),
        Some(all[0].clone()),
        all[1..].to_vec(),
        vec![summary(1, "Main queue", "playlist", 4, Some("One"), 0)],
    ));
    answer_page(&engine, None, 0, all, 4, 1);
    let (_view, cx) = open(cx, engine.clone());
    click_id(cx, ("queue-play-next", 1u32));
    assert!(engine.intents().is_empty());
    click_id(cx, ("queue-play-next", 3u32));
    click_id(cx, ("queue-remove", 2u32));
    assert_eq!(
        engine.intents(),
        vec![
            Intent::Queue(QueueIntent::Move {
                queue: QueueId(1),
                ordinal: 3,
                before: Some(1)
            }),
            Intent::Queue(QueueIntent::Remove {
                queue: QueueId(1),
                ordinals: vec![2]
            }),
        ]
    );
}

#[gpui_kit::test]
fn song_menu_follows_playback_and_targets_the_chosen_duplicate(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut all = items(4, ItemOrigin::Context);
    all[3].track = all[1].track;
    all[3].ordinal = 17;
    let publish = |at: usize| {
        engine.set_queue(queue_slice(
            1,
            1,
            4,
            Some(at as u32),
            Some(all[at].clone()),
            all[at + 1..].to_vec(),
            vec![summary(1, "Main", "playlist", 4, Some(&all[at].title), 0)],
        ));
    };
    publish(0);
    answer_page(&engine, None, 0, all.clone(), 4, 1);
    let (_view, cx) = open(cx, engine.clone());
    cx.update(|window, cx| window.right_click(("queue-item", 17u32), cx));
    frame(cx);
    assert!(engine.intents().is_empty());
    publish(1);
    frame(cx);
    cx.simulate_keystrokes("down down enter");
    frame(cx);
    cx.update(|window, cx| window.right_click(("queue-item", 17u32), cx));
    frame(cx);
    cx.simulate_keystrokes("down down down enter");
    frame(cx);
    assert_eq!(
        engine.intents(),
        vec![
            Intent::Queue(QueueIntent::Move {
                queue: QueueId(1),
                ordinal: 17,
                before: Some(2),
            }),
            Intent::Queue(QueueIntent::Remove {
                queue: QueueId(1),
                ordinals: vec![17],
            }),
        ]
    );
}

#[gpui_kit::test]
fn drag_reorders(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let all = vec![
        item(0, "One", ItemOrigin::Context),
        item(1, "Two", ItemOrigin::Context),
        item(2, "Three", ItemOrigin::Context),
        item(3, "Four", ItemOrigin::Context),
    ];
    engine.set_queue(queue_slice(
        1,
        1,
        4,
        Some(0),
        Some(all[0].clone()),
        all[1..].to_vec(),
        vec![summary(1, "Main queue", "playlist", 4, Some("One"), 0)],
    ));
    answer_page(&engine, None, 0, all, 4, 1);
    let (_view, cx) = open(cx, engine.clone());
    assert!(row_y(cx, 0) < row_y(cx, 1));
    assert!(row_y(cx, 1) < row_y(cx, 2));
    assert!(row_y(cx, 2) < row_y(cx, 3));

    drag_between(cx, ("queue-item", 1u32), ("queue-item", 3u32));
    assert_eq!(
        engine.intents(),
        vec![Intent::Queue(QueueIntent::Move {
            queue: QueueId(1),
            ordinal: 1,
            before: Some(3),
        })],
        "one move on drop, naming what it goes before"
    );
    frame(cx);
    assert_eq!(engine.intents().len(), 1, "nothing is dispatched twice");
    let order = [0u32, 2, 1, 3].map(|ordinal| row_y(cx, ordinal));
    assert!(
        order.windows(2).all(|pair| pair[0] < pair[1]),
        "shows the new order at once: {order:?}"
    );
    click_id(cx, ("queue-play-next", 2u32));
    assert_eq!(engine.intents().len(), 1, "the displayed next song is already next");
    click_id(cx, ("queue-play-next", 1u32));
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Move {
            queue: QueueId(1),
            ordinal: 1,
            before: Some(2),
        }))
    );
}

#[gpui_kit::test]
fn drag_to_end_reorders_last(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let all = vec![
        item(0, "One", ItemOrigin::Context),
        item(1, "Two", ItemOrigin::Context),
        item(2, "Three", ItemOrigin::Context),
        item(3, "Four", ItemOrigin::Context),
    ];
    engine.set_queue(queue_slice(
        1,
        1,
        4,
        Some(0),
        Some(all[0].clone()),
        all[1..].to_vec(),
        vec![summary(1, "Main queue", "playlist", 4, Some("One"), 0)],
    ));
    answer_page(&engine, None, 0, all, 4, 1);
    let (_view, cx) = open(cx, engine.clone());

    drag_between(cx, ("queue-item", 0u32), "queue-drop-end");
    assert_eq!(
        engine.intents(),
        vec![Intent::Queue(QueueIntent::Move {
            queue: QueueId(1),
            ordinal: 0,
            before: None,
        })],
        "dropping at the end names no song after it"
    );
    let order = [1u32, 2, 3, 0].map(|ordinal| row_y(cx, ordinal));
    assert!(
        order.windows(2).all(|pair| pair[0] < pair[1]),
        "the moved song is last at once: {order:?}"
    );
}

#[gpui_kit::test]
fn pages_follow_the_revision(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let all = items(1000, ItemOrigin::Context);
    let next = all[1..51].to_vec();
    let queues = vec![summary(1, "Main queue", "playlist", 1000, Some("Song 0"), 0)];
    engine.set_queue(queue_slice(
        1,
        1,
        1000,
        Some(0),
        Some(all[0].clone()),
        next.clone(),
        queues.clone(),
    ));
    answer_pages(&engine, None, &all, 1);
    let (_view, cx) = open(cx, engine.clone());
    assert_eq!(
        queue_queries(&engine, 0),
        vec![(None, 0)],
        "only the page in view is read"
    );

    let before = engine.asked().len();
    answer_page(&engine, None, 0, all[..200].to_vec(), 1000, 2);
    engine.set_queue(queue_slice(
        1,
        2,
        1000,
        Some(0),
        Some(all[0].clone()),
        next.clone(),
        queues.clone(),
    ));
    frame(cx);
    assert_eq!(
        queue_queries(&engine, before),
        vec![(None, 0)],
        "a new revision reads the visible page again, and no other"
    );

    let before = engine.asked().len();
    engine.set_queue(queue_slice(
        1,
        2,
        1000,
        Some(1),
        Some(all[1].clone()),
        all[2..52].to_vec(),
        queues,
    ));
    frame(cx);
    assert_eq!(engine.asked().len(), before, "a song change asks for nothing");
    assert!(labelled(&nodes(cx), "Song 1"));
}

#[gpui_kit::test]
fn queue_moves_on_while_dragging(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let all = items(100, ItemOrigin::Context);
    let queues = vec![summary(1, "Main queue", "playlist", 100, Some("Song 40"), 0)];
    engine.set_queue(queue_slice(
        1,
        1,
        100,
        Some(40),
        Some(all[40].clone()),
        all[41..91].to_vec(),
        queues.clone(),
    ));
    answer_page(&engine, None, 0, all.clone(), 100, 1);
    let (_view, cx) = open(cx, engine.clone());

    let before_y = row_y(cx, 40);
    let before_asked = engine.asked().len();
    let from = center_of(cx, ("queue-item", 43u32));
    let to = center_of(cx, ("queue-item", 45u32));
    begin_drag(cx, from, to);
    assert!(cx.read(|cx| cx.has_active_drag()), "the drag is in hand");

    engine.set_queue(queue_slice(
        1,
        1,
        100,
        Some(41),
        Some(all[41].clone()),
        all[42..92].to_vec(),
        queues.clone(),
    ));
    frame(cx);
    assert!(
        (row_y(cx, 40) - before_y).abs() < 1.0,
        "the next song starts and the list stays put"
    );
    assert_eq!(engine.asked().len(), before_asked, "a song change asks for nothing");
    assert!(cx.read(|cx| cx.has_active_drag()), "the drag goes on");

    let away = point(px(4.0), px(4.0));
    cx.simulate_mouse_move(away, Some(MouseButton::Left), Modifiers::default());
    release(cx, away);
    assert!(cx.read(|cx| !cx.has_active_drag()));
    assert!(engine.intents().is_empty());

    let before_y = row_y(cx, 40);
    let from = center_of(cx, ("queue-item", 43u32));
    let to = center_of(cx, ("queue-item", 45u32));
    begin_drag(cx, from, to);
    assert!(cx.read(|cx| cx.has_active_drag()));

    let shorter: Vec<QueueItem> = all.iter().filter(|entry| entry.ordinal != 43).cloned().collect();
    answer_page(&engine, None, 0, shorter.clone(), 99, 2);
    engine.set_queue(queue_slice(
        1,
        2,
        99,
        Some(41),
        Some(all[41].clone()),
        shorter[42..92].to_vec(),
        vec![summary(1, "Main queue", "playlist", 99, Some("Song 41"), 0)],
    ));
    frame(cx);
    assert!(
        (row_y(cx, 40) - before_y).abs() < 1.0,
        "a row going does not move the list"
    );
    assert!(!row_present(cx, 43), "the dragged entry is gone");
    assert!(row_present(cx, 44));
    release(cx, to);
    assert!(engine.intents().is_empty(), "a drop of a gone entry does nothing");
    assert!(cx.read(|cx| !cx.has_active_drag()));
}

#[gpui_kit::test]
fn sections(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let all = vec![
        item(0, "Played song", ItemOrigin::Context),
        item(1, "Now song", ItemOrigin::Context),
        item(2, "Hand added", ItemOrigin::UserNext),
        item(3, "Album one", ItemOrigin::Context),
        item(4, "Album two", ItemOrigin::Context),
    ];
    engine.set_queue(queue_slice(
        1,
        1,
        5,
        Some(1),
        Some(all[1].clone()),
        all[2..].to_vec(),
        vec![summary(1, "Main queue", "playlist", 5, Some("Now song"), 0)],
    ));
    answer_page(&engine, None, 0, all, 5, 1);
    let (_view, cx) = open(cx, engine);

    let shown = nodes(cx);
    for heading in [
        "Played",
        "Now playing",
        "Next in queue",
        "Next from the album or playlist",
    ] {
        assert!(labelled(&shown, heading), "missing section {heading}: {shown:#?}");
    }
    for title in ["Played song", "Now song", "Hand added", "Album one", "Album two"] {
        assert!(labelled(&shown, title), "missing song {title}");
    }
    let order = [0u32, 1, 2, 3, 4].map(|ordinal| row_y(cx, ordinal));
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
}

#[gpui_kit::test]
fn opens_at_current_song(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let all = items(500, ItemOrigin::Context);
    engine.set_queue(queue_slice(
        1,
        1,
        500,
        Some(300),
        Some(all[300].clone()),
        all[301..351].to_vec(),
        vec![summary(1, "Main queue", "playlist", 500, Some("Song 300"), 0)],
    ));
    answer_pages(&engine, None, &all, 1);
    let (_view, cx) = open(cx, engine.clone());
    assert_eq!(
        queue_queries(&engine, 0),
        vec![(None, 200)],
        "opens on the page of the current song"
    );
    assert!(row_present(cx, 300), "the current song is on screen");
    assert!(row_present(cx, 301), "and what comes after it");
    assert!(!row_present(cx, 0), "the start of the queue is out of view");
}

#[gpui_kit::test]
fn queue_switcher(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let main = items(3, ItemOrigin::Context);
    let gym = vec![
        item(10, "Gym one", ItemOrigin::Context),
        item(11, "Gym two", ItemOrigin::Context),
    ];
    let main_summary = summary(1, "Main queue", "playlist", 3, Some("Song 0"), 62_000);
    let gym_summary = summary(2, "Gym", "music-note", 2, Some("Gym one"), 125_000);
    engine.set_queue(queue_slice(
        1,
        1,
        3,
        Some(0),
        Some(main[0].clone()),
        main[1..].to_vec(),
        vec![main_summary.clone(), gym_summary],
    ));
    answer_page(&engine, None, 0, main.clone(), 3, 1);
    answer_page(&engine, Some(QueueId(2)), 0, gym, 2, 1);
    let (_view, cx) = open(cx, engine.clone());

    let shown = nodes(cx);
    assert!(
        buttons_with(&shown, "Main queue")
            .iter()
            .any(|label| label.contains("Song 0") && label.contains("1:02")),
        "a tab names the queue, its song and where it stands: {shown:#?}"
    );
    assert!(
        buttons_with(&shown, "Gym")
            .iter()
            .any(|label| label.contains("Gym one") && label.contains("2:05"))
    );
    assert!(image_label(&shown, "playlist"), "each tab shows its queue's icon");
    assert!(image_label(&shown, "music-note"));
    assert!(has_button(&shown, "New queue"));
    assert!(present(cx, ("queue-tab", 1usize)));
    assert!(present(cx, ("queue-tab", 2usize)));

    click_id(cx, ("queue-tab", 2usize));
    assert!(
        engine.intents().is_empty(),
        "another queue can be looked at without switching"
    );
    assert!(
        queue_queries(&engine, 0).contains(&(Some(QueueId(2)), 0)),
        "the other queue is read: {:?}",
        engine.asked()
    );
    assert!(labelled(&nodes(cx), "Gym one"));
    assert!(labelled(&nodes(cx), "Gym two"));
    assert!(
        !labelled(&nodes(cx), "Song 0"),
        "the panel shows the queue that was picked"
    );

    assert!(has_button(&nodes(cx), "Switch to this queue"));
    cx.simulate_resize(gpui_kit::size(px(340.0), px(640.0)));
    frame(cx);
    cx.update(|window, _| {
        let tab = window.find(("queue-tab", 2usize)).bounds();
        let switch = window.find("queue-switch").bounds();
        let create = window.find("queue-new").bounds();
        assert!(tab.bottom() <= switch.top(), "tabs and actions must not overlap");
        assert!(switch.left() >= px(0.0) && create.right() <= px(340.0));
    });
    click_id(cx, "queue-switch");
    assert_eq!(
        engine.intents(),
        vec![Intent::Queue(QueueIntent::Switch { queue: QueueId(2) })],
        "switching names the queue"
    );

    engine.set_queue(queue_slice(
        1,
        1,
        3,
        Some(0),
        Some(main[0].clone()),
        main[1..].to_vec(),
        vec![main_summary],
    ));
    frame(cx);
    let shown = nodes(cx);
    assert!(!present(cx, ("queue-tab", 1usize)), "one queue has no tabs");
    assert!(!present(cx, ("queue-tab", 2usize)));
    assert!(
        buttons_with(&shown, "Main queue").is_empty(),
        "the queue name is not a tab"
    );
    assert!(has_button(&shown, "New queue"), "only New queue stays");

    click_id(cx, "queue-new");
    let created = Intent::Queue(QueueIntent::Create {
        name: "New queue".to_owned(),
        icon: "playlist".to_owned(),
    });
    let intents = engine.intents();
    assert_eq!(intents.last(), Some(&created));
}

#[gpui_kit::test]
fn creating_a_queue_from_a_preview_follows_the_new_active_queue(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut queues = vec![
        summary(1, "Main", "playlist", 0, None, 0),
        summary(2, "Other", "playlist", 1, Some("Other song"), 0),
    ];
    engine.set_queue(queue_slice(1, 1, 0, None, None, vec![], queues.clone()));
    answer_pages(&engine, Some(QueueId(2)), &items(1, ItemOrigin::Context), 7);
    let (_view, cx) = open(cx, engine.clone());
    click_id(cx, ("queue-tab", 2usize));
    assert!(row_present(cx, 0));
    click_id(cx, "queue-new");
    assert!(matches!(
        engine.intents().as_slice(),
        [Intent::Queue(QueueIntent::Create { .. })]
    ));
    queues.push(summary(3, "New queue", "playlist", 0, None, 0));
    engine.set_queue(queue_slice(3, 2, 0, None, None, vec![], queues));
    frame(cx);
    assert!(!present(cx, "queue-switch"));
    assert!(!row_present(cx, 0));
    assert!(labelled(&nodes(cx), "The queue is empty"));
}

#[gpui_kit::test]
fn preview_keeps_undo_and_only_adds_a_copy_to_the_active_queue(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let main = item(0, "Main song", ItemOrigin::Context);
    let mut other = item(0, "Other song", ItemOrigin::Context);
    other.track = TrackId(42);
    engine.set_queue(queue_slice(
        1,
        1,
        1,
        Some(0),
        Some(main.clone()),
        vec![],
        vec![
            summary(1, "Main", "playlist", 1, Some("Main song"), 0),
            summary(2, "Other", "playlist", 1, Some("Other song"), 0),
        ],
    ));
    answer_page(&engine, None, 0, vec![main], 1, 1);
    answer_page(&engine, Some(QueueId(2)), 0, vec![other], 1, 7);
    let (_view, cx) = open(cx, engine.clone());
    click_id(cx, "queue-clear");
    click_id(cx, ("queue-tab", 2usize));
    assert!(present(cx, "queue-undo-bar"));
    assert!(labelled(&nodes(cx), "Other song"));
    assert!(!present(cx, ("queue-remove", 0u32)));
    click_id(cx, ("queue-play-next", 0u32));
    assert!(engine.intents().is_empty());
    click_id(cx, "queue-undo");
    cx.update(|window, cx| window.right_click(("queue-item", 0u32), cx));
    frame(cx);
    cx.simulate_keystrokes("down enter");
    cx.executor().advance_clock(Duration::from_secs(9));
    frame(cx);
    assert_eq!(
        engine.intents(),
        vec![Intent::Queue(QueueIntent::PlayNext {
            what: PlayTarget::Tracks(vec![TrackId(42)]),
        })]
    );
}

#[gpui_kit::test]
fn undo_clear(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let all = items(3, ItemOrigin::Context);
    let queues = vec![summary(1, "Main queue", "playlist", 3, Some("Song 0"), 0)];
    engine.set_queue(queue_slice(
        1,
        1,
        3,
        Some(0),
        Some(all[0].clone()),
        all[1..].to_vec(),
        queues,
    ));
    answer_page(&engine, None, 0, all, 3, 1);
    let (_view, cx) = open(cx, engine.clone());
    assert!(row_present(cx, 0));

    click_id(cx, "queue-clear");
    assert!(engine.intents().is_empty(), "the clear waits while it can be undone");
    assert!(!row_present(cx, 0), "the queue is shown cleared");
    assert!(present(cx, "queue-undo-bar"));
    assert!(has_button(&nodes(cx), "Undo"));

    cx.executor().advance_clock(Duration::from_secs(7));
    frame(cx);
    assert!(has_button(&nodes(cx), "Undo"), "the offer holds for eight seconds");
    assert!(engine.intents().is_empty());

    click_id(cx, "queue-undo");
    assert!(row_present(cx, 0), "undo brings the queue back");
    assert!(!present(cx, "queue-undo-bar"));
    cx.executor().advance_clock(Duration::from_secs(5));
    frame(cx);
    assert!(engine.intents().is_empty(), "an undone clear never happens");
    assert!(row_present(cx, 0));

    click_id(cx, "queue-clear");
    cx.executor()
        .advance_clock(Duration::from_secs(8) + Duration::from_millis(1));
    frame(cx);
    assert_eq!(
        engine.intents(),
        vec![Intent::Queue(QueueIntent::Clear { queue: QueueId(1) })]
    );
    let shown = nodes(cx);
    assert!(!has_button(&shown, "Undo"), "after eight seconds it cannot be undone");
    assert!(!row_present(cx, 0));

    engine.set_queue(queue_slice(
        1,
        2,
        0,
        None,
        None,
        Vec::new(),
        vec![summary(1, "Main queue", "playlist", 0, None, 0)],
    ));
    frame(cx);
    let shown = nodes(cx);
    assert!(labelled(&shown, "The queue is empty"));
    assert_eq!(
        engine.intents(),
        vec![Intent::Queue(QueueIntent::Clear { queue: QueueId(1) })]
    );
}

#[gpui_kit::test]
fn new_entries_cancel_a_pending_clear(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let publish = |count: u32, revision: u64| {
        let all = items(count, ItemOrigin::Context);
        answer_page(&engine, None, 0, all.clone(), count, revision);
        engine.set_queue(queue_slice(
            1,
            revision,
            count,
            Some(0),
            Some(all[0].clone()),
            all[1..].to_vec(),
            vec![summary(1, "Main", "playlist", count, Some("Song 0"), 0)],
        ));
    };
    publish(2, 1);
    let (_view, cx) = open(cx, engine.clone());
    click_id(cx, "queue-clear");
    publish(3, 2);
    cx.executor().advance_clock(Duration::from_secs(9));
    frame(cx);
    assert!(engine.intents().is_empty());
    assert!(row_present(cx, 2));
    assert!(!present(cx, "queue-undo-bar"));
}

#[gpui_kit::test]
fn ten_thousand_items(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let all = items(10_000, ItemOrigin::Context);
    engine.set_queue(queue_slice(
        1,
        1,
        10_000,
        Some(5000),
        Some(all[5000].clone()),
        all[5001..5051].to_vec(),
        vec![summary(1, "Big queue", "playlist", 10_000, Some("Song 5000"), 0)],
    ));
    answer_pages(&engine, None, &all, 1);
    let (_view, cx) = open(cx, engine.clone());
    assert_eq!(
        queue_queries(&engine, 0),
        vec![(None, 5000)],
        "only the page around the current song is read"
    );
    assert!(row_present(cx, 5000), "the current song is on screen");
    assert!(row_present(cx, 5001));
    assert!(!row_present(cx, 0), "rows out of view are not built");
    assert!(!row_present(cx, 9999));
}

fn metadata(id: i64, album: i64, title: &str, artists: &[(i64, &str)]) -> Track {
    Track {
        id: TrackId(id),
        title: format!("Song {id}"),
        artists: artists
            .iter()
            .map(|&(id, name)| ArtistRef {
                id: ArtistId(id),
                name: name.into(),
            })
            .collect(),
        album: Some(AlbumRef {
            id: AlbumId(album),
            title: title.into(),
        }),
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 180_000,
        cover: None,
        versions: Vec::new(),
        state: Default::default(),
        trim: Default::default(),
        bpm: None,
        key: None,
    }
}

fn answer_metadata(engine: &FakeEngine, ids: Vec<TrackId>, tracks: Vec<Track>) {
    engine.answer(
        Query::TracksByIds { ids },
        QueryResult::Tracks(TrackPage {
            total: tracks.len() as u32,
            offset: 0,
            items: tracks,
        }),
    );
}

#[gpui_kit::test]
fn groups_follow_queue_order_and_play_the_first_occurrence(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut all = items(3, ItemOrigin::Context);
    all[0].ordinal = 77;
    all[2].track = all[0].track;
    engine.set_queue(queue_slice(
        1,
        4,
        3,
        Some(1),
        Some(all[1].clone()),
        vec![all[2].clone()],
        vec![],
    ));
    answer_pages(&engine, None, &all, 4);
    answer_metadata(
        &engine,
        vec![TrackId(1), TrackId(2)],
        vec![
            metadata(2, 1, "First alphabetically", &[(5, "Guest")]),
            metadata(1, 8, "Second alphabetically", &[(7, "Lead"), (5, "Guest")]),
        ],
    );
    let (_view, cx) = open(cx, engine.clone());
    assert!(!engine.asked().iter().any(|q| matches!(q, Query::TracksByIds { .. })));
    cx.simulate_resize(gpui_kit::size(px(300.0), px(600.0)));
    click_id(cx, "queue-view-albums");
    cx.update(|window, _| {
        let tracks = window.find("queue-view-tracks").bounds();
        let albums = window.find("queue-view-albums").bounds();
        let artists = window.find("queue-view-artists").bounds();
        assert!(tracks.left() >= px(0.0) && artists.right() <= px(300.0));
        assert!(tracks.right() <= albums.left() && albums.right() <= artists.left());
    });
    let shown = nodes(cx);
    assert!(labelled(&shown, "Second alphabetically"));
    assert!(labelled(&shown, "2 songs"));
    assert!(labelled(&shown, "1 song"));
    assert!(!row_present(cx, 77));
    click_id(cx, ("queue-play-group", 0usize));
    assert_eq!(
        engine.intents(),
        vec![Intent::Queue(QueueIntent::JumpTo {
            queue: QueueId(1),
            ordinal: 77
        })]
    );
    let before = engine.asked().len();
    click_id(cx, "queue-view-artists");
    let shown = nodes(cx);
    assert!(labelled(&shown, "Lead"));
    assert!(labelled(&shown, "Guest"));
    assert!(labelled(&shown, "2 songs"));
    assert_eq!(engine.asked().len(), before);
    cx.simulate_keystrokes("down down enter");
    frame(cx);
    let route = cx.read(|cx| UiCx::shared(cx).expect("shared UI").nav.current(cx));
    assert_eq!((route.kind, route.id), (RouteKind::Artist, Some(5)));
    assert_eq!(engine.intents().len(), 1);
}

#[gpui_kit::test]
fn groups_span_pages_and_refresh_on_revision(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut all = items(PAGE + 1, ItemOrigin::Context);
    for entry in &mut all {
        entry.track = TrackId(5);
    }
    engine.set_queue(queue_slice(1, 1, PAGE + 1, None, None, vec![], vec![]));
    answer_pages(&engine, None, &all, 1);
    answer_metadata(
        &engine,
        vec![TrackId(5)],
        vec![metadata(5, 2, "Across pages", &[(4, "Artist")])],
    );
    let (_view, cx) = open(cx, engine.clone());
    click_id(cx, "queue-view-albums");
    assert!(queue_queries(&engine, 0).contains(&(None, PAGE)));
    assert!(labelled(&nodes(cx), "Across pages"));
    assert!(!buttons_with(&nodes(cx), "Across pages — 201 songs").is_empty());
    assert!(!present(cx, ("queue-group", 1usize)));
    let mut missing = item(42, " ", ItemOrigin::Context);
    missing.artist.clear();
    answer_pages(&engine, None, &[missing], 2);
    answer_metadata(&engine, vec![TrackId(43)], vec![]);
    engine.set_queue(queue_slice(1, 2, 1, None, None, vec![], vec![]));
    frame(cx);
    let shown = nodes(cx);
    assert!(!labelled(&shown, "Across pages"));
    assert!(labelled(&shown, "Unknown album"));
    click_id(cx, "queue-view-artists");
    assert!(labelled(&nodes(cx), "Unknown artist"));
    click_id(cx, ("queue-group", 0usize));
    assert!(row_present(cx, 42));
    assert!(labelled(&nodes(cx), "Untitled track"));
    assert!(engine.intents().is_empty());
}

#[gpui_kit::test]
fn a_stale_page_cannot_complete_a_group_or_enable_playback(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let all = items(PAGE + 1, ItemOrigin::Context);
    engine.set_queue(queue_slice(1, 3, PAGE + 1, None, None, vec![], vec![]));
    answer_pages(&engine, None, &all, 3);
    answer_page(&engine, None, PAGE, vec![all[PAGE as usize].clone()], PAGE + 1, 2);
    for page in all.chunks(PAGE as usize) {
        answer_metadata(&engine, page.iter().map(|entry| entry.track).collect(), vec![]);
    }
    let (_view, cx) = open(cx, engine.clone());
    click_id(cx, "queue-view-artists");
    assert!(present(cx, "queue-retry-groups"));
    assert!(!present(cx, ("queue-play-group", 0usize)));
    cx.simulate_keystrokes("down space");
    frame(cx);
    assert!(engine.intents().is_empty());
    answer_pages(&engine, None, &all, 3);
    click_id(cx, "queue-retry-groups");
    assert!(present(cx, ("queue-group", 0usize)));
    assert!(!present(cx, ("queue-group", 200usize)), "only visible groups are drawn");
    cx.simulate_keystrokes("end space");
    frame(cx);
    assert_eq!(
        engine.intents(),
        vec![Intent::Queue(QueueIntent::JumpTo {
            queue: QueueId(1),
            ordinal: PAGE
        })]
    );
}

#[gpui_kit::test]
fn remove_only_an_empty_extra_queue(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let main = summary(1, "Main", "playlist", 0, None, 0);
    let other = summary(2, "Other", "playlist", 0, None, 0);
    engine.set_queue(queue_slice(1, 1, 0, None, None, vec![], vec![main.clone(), other]));
    let (_view, cx) = open(cx, engine.clone());
    click_id(cx, ("queue-tab", 2usize));
    click_id(cx, "queue-remove-empty");
    assert_eq!(
        engine.intents(),
        vec![Intent::Queue(QueueIntent::Delete { queue: QueueId(2) })]
    );
    engine.set_queue(queue_slice(1, 2, 0, None, None, vec![], vec![main]));
    frame(cx);
    assert!(!present(cx, "queue-remove-empty"));
}

#[gpui_kit::test]
fn grouped_tabs_do_not_modify_a_preview_or_query_an_empty_queue(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_queue(queue_slice(
        1,
        1,
        0,
        None,
        None,
        vec![],
        vec![
            summary(1, "Main", "playlist", 0, None, 0),
            summary(2, "Other", "playlist", 1, None, 0),
        ],
    ));
    answer_pages(&engine, Some(QueueId(2)), &items(1, ItemOrigin::Context), 7);
    answer_metadata(
        &engine,
        vec![TrackId(1)],
        vec![metadata(1, 1, "Other album", &[(1, "Other artist")])],
    );
    let (_view, cx) = open(cx, engine.clone());
    click_id(cx, "queue-view-albums");
    assert!(labelled(&nodes(cx), "The queue is empty"));
    assert!(engine.asked().is_empty());
    click_id(cx, ("queue-tab", 2usize));
    assert!(labelled(&nodes(cx), "Other album"));
    assert!(!present(cx, ("queue-play-group", 0usize)));
    assert!(!present(cx, "queue-clear"));
    click_id(cx, "queue-view-artists");
    cx.simulate_keystrokes("down space");
    frame(cx);
    assert!(engine.intents().is_empty());
}

#[gpui_kit::test]
fn groups_isolate_missing_metadata_and_follow_retags(cx: &mut TestAppContext) {
    use au_contracts::error::{CoreError, ErrorCode};
    let engine = FakeEngine::new();
    let all = items(2, ItemOrigin::Context);
    engine.set_queue(queue_slice(1, 1, 2, None, None, vec![], vec![]));
    answer_pages(&engine, None, &all, 1);
    for ids in [vec![TrackId(1), TrackId(2)], vec![TrackId(1)]] {
        engine.refuse(Query::TracksByIds { ids }, CoreError::new(ErrorCode::NotFound, "track"));
    }
    answer_metadata(&engine, vec![TrackId(2)], vec![metadata(2, 1, "Surviving", &[])]);
    let (_view, cx) = open(cx, engine.clone());
    click_id(cx, "queue-view-albums");
    assert!(labelled(&nodes(cx), "Surviving"));
    cx.simulate_keystrokes("end");
    frame(cx);
    assert!(labelled(&nodes(cx), "Unknown album"));
    answer_metadata(&engine, vec![TrackId(2)], vec![metadata(2, 2, "Retagged", &[])]);
    engine.set_library(au_contracts::engine::LibrarySlice {
        revision: 1,
        ..Default::default()
    });
    frame(cx);
    assert!(labelled(&nodes(cx), "Retagged"));
    assert!(!labelled(&nodes(cx), "Surviving"));
    cx.simulate_keystrokes("space");
    frame(cx);
    assert_eq!(
        engine.intents(),
        vec![Intent::Queue(QueueIntent::JumpTo {
            queue: QueueId(1),
            ordinal: 1
        })]
    );
}
