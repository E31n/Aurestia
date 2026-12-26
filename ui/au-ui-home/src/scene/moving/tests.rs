use au_contracts::home::{Reaction, Trigger};
use gpui_kit::{TestAppContext, point, px, size};
use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};
use serde_json::json;

use super::*;

#[test]
fn reaction_frames_leave_room_for_both_decoders() {
    assert_eq!(reaction_size(400, 720), (400, 720));
    assert_eq!(reaction_size(2048, 2048), (1024, 1024));
    let (w, h) = reaction_size(2160, 3840);
    assert!(w * h <= 1_048_576);
    assert!((w as f32 / h as f32 - 9. / 16.).abs() < 0.001);
}

fn movie(path: &str, cue: Option<Cue>) -> Movie {
    let mut bytes = Vec::new();
    {
        let mut gif = GifEncoder::new(&mut bytes);
        for red in [10, 20] {
            let pixels = RgbaImage::from_pixel(4, 4, Rgba([red, 128, 255, 255]));
            let frame = Frame::from_parts(pixels, 0, 0, Delay::from_numer_denom_ms(100, 1));
            let result = gif.encode_frame(frame);
            assert!(result.is_ok(), "encode frame: {result:?}");
        }
    }
    Movie {
        path: path.to_owned(),
        cue,
        clip: Clip::from_bytes(bytes, (4, 4)),
        clock: Clock::default(),
    }
}

fn frame(player: &mut Player, home: &HomeSlice, view: &TestAppContext, now: u64) -> Option<Image> {
    view.update(|cx| {
        let mut bounds = Bounds::new(point(px(2.), px(0.)), size(px(2.), px(4.)));
        let mut screen = Screen {
            now,
            still: false,
            scale: 1.,
            cx,
        };
        let image = player.frame(home, true, &mut bounds, &mut screen);
        if image.is_some() {
            assert_eq!(bounds.size.width, px(4.));
            assert_eq!(bounds.center().x, px(3.));
        }
        image
    })
}

#[gpui_kit::test]
fn one_shot_keeps_the_exact_idle_frame_across_pause_and_resume(view: &mut TestAppContext) {
    let reactions: Vec<Reaction> = serde_json::from_value(json!([
        {"when":"paused","clip":{"kind":"file","path":"idle"}},
        {"when":"playing","clip":{"kind":"file","path":"idle"}},
        {"when":"tap","clip":{"kind":"file","path":"touch"}},
        {"when":"hold","clip":{"kind":"file","path":"special"}}
    ]))
    .expect("reactions");
    let mut home = HomeSlice::default();
    for (index, path) in ["idle", "idle", "touch", "special"].iter().enumerate() {
        home.pictures.insert(
            format!("hero/{index}"),
            ArtState::Ready {
                path: (*path).to_owned(),
                width: 4,
                height: 4,
                moving: true,
                page: None,
            },
        );
    }
    let mut player = Player {
        idle: Some(movie("idle", None)),
        ..Player::default()
    };
    player.stage.fire(&reactions, Trigger::Paused, None);
    assert!(frame(&mut player, &home, view, 0).is_none());
    view.run_until_parked();
    let idle = frame(&mut player, &home, view, 0).expect("first idle frame");
    player.stage.fire(&reactions, Trigger::Tap, None);
    let Showing::Once(cue) = player.stage.showing() else {
        panic!("touch");
    };
    player.answer = Some(movie("touch", Some(cue)));
    let loading = frame(&mut player, &home, view, 20).expect("idle during decode");
    assert!(Arc::ptr_eq(&loading, &idle));
    view.run_until_parked();
    let touch = frame(&mut player, &home, view, 25).expect("touch");
    assert!(!Arc::ptr_eq(&touch, &idle));
    player.stage.fire(&reactions, Trigger::Playing, None);
    let resumed = frame(&mut player, &home, view, 250).expect("idle without reloading");
    assert!(Arc::ptr_eq(&resumed, &idle));
    assert!(player.answer.is_none());
    let next = frame(&mut player, &home, view, 350).expect("idle keeps moving");
    assert!(!Arc::ptr_eq(&next, &idle));

    player.stage.fire(&reactions, Trigger::Hold, None);
    home.pictures.insert(
        "hero/3".into(),
        ArtState::Fallback {
            id: "fallback".into(),
            reason: ArtProblem::NotFound,
        },
    );
    let fallback = frame(&mut player, &home, view, 360).expect("idle after a failed hold");
    assert!(Arc::ptr_eq(&fallback, &next));
    assert_eq!(player.problem, Some((3, ArtProblem::NotFound)));
}
