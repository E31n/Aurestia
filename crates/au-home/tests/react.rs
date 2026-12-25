//! Decisions shared by the desktop, web and phone.
#![cfg(test)]

use au_contracts::home::{Action, ArtRef, Point, Reaction, Rect, Trigger};
use au_home::react::{Press, Showing, Stage, pick, picture_point};

fn reaction(when: Trigger) -> Reaction {
    Reaction {
        when,
        spot: None,
        clip: Some(ArtRef::Cover),
        gesture: None,
        say: None,
        sound: None,
        action: None,
    }
}

const AT: Point = Point { x: 0.25, y: 0.5 };

#[test]
fn smallest_spot_answers() {
    let mut wide = reaction(Trigger::Tap);
    wide.spot = Some(Rect {
        x: 0.1,
        y: 0.2,
        w: 0.6,
        h: 0.6,
    });
    let mut small = reaction(Trigger::Tap);
    small.spot = Some(Rect {
        x: 0.2,
        y: 0.4,
        w: 0.1,
        h: 0.2,
    });
    let list = [reaction(Trigger::Tap), wide, small.clone(), small];
    for (bounds, flip, touch) in [
        (
            Rect {
                x: 0.,
                y: 0.,
                w: 100.,
                h: 100.,
            },
            false,
            Point { x: 25., y: 50. },
        ),
        (
            Rect {
                x: -20.,
                y: 10.,
                w: 400.,
                h: 200.,
            },
            true,
            Point { x: 280., y: 110. },
        ),
    ] {
        let at = picture_point(bounds, flip, touch);
        assert_eq!(at, Some(AT));
        assert_eq!(pick(&list, Trigger::Tap, at), Some(2));
    }
    assert_eq!(pick(&list, Trigger::Tap, Some(Point { x: 0.5, y: 0.5 })), Some(1));
    assert_eq!(pick(&list, Trigger::Tap, Some(Point { x: 0.9, y: 0.5 })), Some(0));
    assert_eq!(pick(&list, Trigger::Tap, None), Some(0));
    assert_eq!(pick(&list, Trigger::Hold, Some(AT)), None);
    assert_eq!(picture_point(Rect::default(), true, AT), None);
    assert_eq!(pick(&list, Trigger::Tap, Some(Point { x: -0.1, y: 0.5 })), None);
}

#[test]
fn double_tap_is_one_double_tap() {
    let list = [reaction(Trigger::Tap), reaction(Trigger::Double)];
    let mut press = Press::default();
    assert_eq!(press.down(&list, AT, 0, false), None);
    assert_eq!(press.up(25), None);
    assert_eq!(press.tick(324), None);
    assert_eq!(press.down(&list, AT, 324, true), None);
    assert_eq!(press.up(340), Some((Trigger::Double, AT)));
    assert_eq!(press.tick(1000), None);
    press.down(&list, AT, 1100, false);
    assert_eq!(press.up(1110), None);
    assert_eq!(press.tick(1410), Some((Trigger::Tap, AT)));
    press.down(&list[..1], AT, 1500, false);
    assert_eq!(press.up(1510), Some((Trigger::Tap, AT)));
    assert_eq!(press.deadline(), None);
}

#[test]
fn hold_is_no_tap() {
    let list = [
        reaction(Trigger::Tap),
        reaction(Trigger::Hold),
        reaction(Trigger::Double),
    ];
    let mut press = Press::default();
    press.down(&list, AT, 0, false);
    assert_eq!(press.deadline(), Some(500));
    assert_eq!(press.tick(499), None);
    assert_eq!(press.tick(500), Some((Trigger::Hold, AT)));
    assert_eq!(press.up(510), None);
    assert_eq!(press.tick(900), None);
    press.down(&list, AT, 1000, false);
    assert_eq!(press.up(1600), Some((Trigger::Hold, AT)));
    press.down(&list, AT, 2000, false);
    press.cancel();
    assert_eq!(press.tick(3000), None);
    assert_eq!(press.up(3010), None);
}

#[test]
fn new_touch_replaces_the_clip() {
    let list = [reaction(Trigger::Tap), reaction(Trigger::Double)];
    let mut stage = Stage::default();
    stage.fire(&list, Trigger::Tap, Some(AT));
    let Showing::Once(first) = stage.showing() else {
        panic!("missing tap")
    };
    stage.fire(&list, Trigger::Tap, Some(AT));
    let Showing::Once(second) = stage.showing() else {
        panic!("missing repeat")
    };
    assert_ne!(first, second);
    stage.finish(first);
    assert_eq!(stage.showing(), Showing::Once(second));
    stage.fire(&list, Trigger::Double, Some(AT));
    let Showing::Once(third) = stage.showing() else {
        panic!("missing double")
    };
    assert_eq!(third.index, 1);
    stage.finish(third);
    assert_eq!(stage.showing(), Showing::Loop);
}

#[test]
fn lasting_clip_comes_and_goes() {
    let list = [
        reaction(Trigger::Playing),
        reaction(Trigger::Paused),
        reaction(Trigger::Tap),
    ];
    let mut stage = Stage::default();
    stage.fire(&list, Trigger::Playing, None);
    let Showing::Lasting(playing) = stage.showing() else {
        panic!("missing playing")
    };
    assert_eq!(playing.index, 0);
    stage.fire(&list, Trigger::Tap, Some(AT));
    let Showing::Once(tap) = stage.showing() else {
        panic!("missing tap")
    };
    stage.fire(&list, Trigger::Paused, None);
    assert_eq!(stage.showing(), Showing::Once(tap));
    stage.finish(tap);
    let Showing::Lasting(paused) = stage.showing() else {
        panic!("missing paused")
    };
    assert_eq!(paused.index, 1);
    stage.fire(&list[1..], Trigger::Playing, None);
    assert_eq!(stage.showing(), Showing::Loop);
}

#[test]
fn action_does_not_wait_for_the_clip() {
    let mut tap = reaction(Trigger::Tap);
    tap.action = Some(Action {
        name: "next".into(),
        args: serde_json::json!({}),
        grants: Some(vec![]),
    });
    let list = [tap];
    let mut stage = Stage::default();
    let reply = stage.fire(&list, Trigger::Tap, Some(AT)).expect("immediate answer");
    assert_eq!(reply.action.as_ref().expect("next").grants, Some(vec![]));
    assert!(matches!(stage.showing(), Showing::Once(_)));
}

#[test]
fn broken_clip_keeps_the_loop() {
    let mut stage = Stage::default();
    stage.fire(&[reaction(Trigger::Playing)], Trigger::Playing, None);
    let Showing::Lasting(cue) = stage.showing() else {
        panic!("missing cue")
    };
    stage.finish(cue);
    assert_eq!(stage.showing(), Showing::Loop);
}
