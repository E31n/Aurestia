use au_contracts::home::{Reaction, Trigger};
use gpui_kit::{TestAppContext, point, px, size};
use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};
use serde_json::json;

use super::*;

#[test]
fn reaction_frames_leave_room_for_both_decoders() {
    let unknown = (0, 0);
    assert_eq!(reaction_size((400, 720), unknown), (400, 720));
    assert_eq!(reaction_size((2048, 2048), unknown), (1024, 1024));
    let (w, h) = reaction_size((2160, 3840), unknown);
    assert!(w * h <= 1_048_576);
    assert!((w as f32 / h as f32 - 9. / 16.).abs() < 0.001);
}

#[test]
fn a_clip_keeps_its_own_pixels_near_the_size_it_is_shown() {
    for shown in [(694, 900), (832, 1080), (1109, 1440)] {
        assert_eq!(reaction_size(shown, (832, 1080)), (832, 1080));
    }
    // Far from its own size, or too large for the budget.
    assert_eq!(reaction_size((154, 200), (832, 1080)), (154, 200));
    assert_eq!(reaction_size((400, 400), (16, 16)), (400, 400));
    assert_eq!(reaction_size((1000, 1000), (1400, 1400)), (1000, 1000));
}

#[gpui_kit::test]
fn the_idle_loop_is_ready_when_the_intro_ends(view: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("aurestia-intro-{}", std::process::id()));
    std::fs::create_dir(&dir).expect("private fixture directory");
    let mut home = HomeSlice::default();
    let mut paths = Vec::new();
    for (index, name) in ["idle.gif", "idle.gif", "intro.gif"].iter().enumerate() {
        let path = dir.join(name);
        std::fs::write(&path, clip_bytes()).expect("clip");
        let text = path.to_str().expect("path").to_owned();
        home.pictures.insert(
            format!("hero/{index}"),
            ArtState::Ready {
                path: text.clone(),
                width: 4,
                height: 4,
                moving: true,
                page: None,
            },
        );
        paths.push(text);
    }
    let reactions: Vec<Reaction> = serde_json::from_value(json!([
        {"when":"playing","clip":{"kind":"file","path":paths[0]}},
        {"when":"paused","clip":{"kind":"file","path":paths[1]}},
        {"when":"open","clip":{"kind":"file","path":paths[2]}}
    ]))
    .expect("reactions");
    let mut player = Player::default();
    player.stage.fire(&reactions, Trigger::Open, None);
    player.stage.fire(&reactions, Trigger::Paused, None);
    assert!(frame(&mut player, &home, view, 0).is_none());
    view.run_until_parked();
    let intro = frame(&mut player, &home, view, 0).expect("intro");
    view.run_until_parked();
    assert!(matches!(player.stage.showing(), Showing::Once(_)));
    assert!(frame(&mut player, &home, view, 100).is_some());
    view.run_until_parked();
    let idle = frame(&mut player, &home, view, 200).expect("no gap after the intro");
    assert!(!Arc::ptr_eq(&idle, &intro));
    assert!(matches!(player.stage.showing(), Showing::Lasting(_)));
    drop(player);
    std::fs::remove_file(dir.join("idle.gif")).expect("remove idle");
    std::fs::remove_file(dir.join("intro.gif")).expect("remove intro");
    std::fs::remove_dir(dir).expect("empty fixture directory");
}

#[gpui_kit::test]
fn folder_pack_plays_without_image_loader_entries_and_reverts_on_failure(view: &mut TestAppContext) {
    use std::fs;
    let dir = std::env::temp_dir().join(format!("aurestia-spine-{}", std::process::id()));
    fs::create_dir(&dir).expect("private fixture directory");
    let path = dir.join("test.json");
    let atlas = dir.join("test.atlas");
    let page = dir.join("ink.png");
    let data = json!({
        "skeleton":{"spine":"3.8.99"},
        "bones":[{"name":"root"}],
        "slots":[{"name":"body","bone":"root","attachment":"ink"}],
        "skins":[{"name":"default","attachments":{"body":{"ink":{"width":1,"height":1}}}}],
        "animations":{
            "idle":{"events":[{"time":1}]},
            "tap":{"slots":{"body":{"color":[{"color":"ff0000ff"},{"time":0.2,"color":"ff0000ff"}]}}},
            "burst":{"slots":{"body":{"color":[{"color":"00ff00ff"},{"time":0.2,"color":"00ff00ff"}]}}}
        }
    });
    fs::write(&path, data.to_string()).expect("skeleton");
    fs::write(&atlas, "ink.png\nink\n  xy: 0,0\n  size: 2,2\n").expect("atlas");
    RgbaImage::from_pixel(2, 2, Rgba([255; 4])).save(&page).expect("page");
    assert_eq!(crate::spine::probe(&dir).as_ref(), Some(&path));
    let mut home = HomeSlice::default();
    let reactions: Vec<_> = ["playing", "paused", "tap", "hold"]
        .map(|when| json!({"when":when,"clip":{"kind":"file","path":path}}))
        .into();
    Arc::make_mut(&mut home.doc).hero = Some(
        serde_json::from_value(json!({
            "art":{"kind":"builtin","id":"muse-01"},"reactions":reactions
        }))
        .expect("portrait"),
    );
    let reactions = &home.doc.hero.as_ref().expect("hero").reactions;
    let mut player = Player::default();
    player.stage.fire(reactions, Trigger::Playing, None);
    let sample = |view: &TestAppContext, player: &mut Player, now, still| {
        view.update(|cx| {
            let mut bounds = Bounds::new(point(px(0.), px(0.)), size(px(16.), px(32.)));
            let mut screen = Screen {
                now,
                still,
                view: None,
                rig_still: still,
                auto_rig: None,
                scale: 1.,
                cx,
            };
            let image = player.frame(&home, true, &mut bounds, &mut screen)?;
            assert_eq!(bounds.center().x, px(8.));
            assert!(crate::scene::hero_hit(bounds, bounds.center(), Some(&image)));
            assert!(!crate::scene::hero_hit(bounds, bounds.origin, Some(&image)));
            let pixels = image.as_bytes(0)?;
            Some(pixels.as_chunks::<4>().0.iter().find(|p| p[3] > 0)?.to_vec())
        })
    };
    assert!(sample(view, &mut player, 0, false).is_none());
    assert!(player.has_rig(), "pending frame suppresses the old theme portrait");
    assert!(player.replaces_portrait());
    view.run_until_parked();
    assert_eq!(sample(view, &mut player, 0, false), Some(vec![255; 4]));
    for (start, when, expected) in [
        (10, Trigger::Tap, [0, 0, 255, 255]),
        (500, Trigger::Hold, [0, 255, 0, 255]),
    ] {
        player.stage.fire(reactions, when, None);
        sample(view, &mut player, start, false);
        assert!(
            player.replaces_portrait(),
            "one-shots on a loop keep the rig as the return picture"
        );
        view.run_until_parked();
        assert_eq!(sample(view, &mut player, start, false), Some(expected.to_vec()));
        for t in [start + 100, start + 200] {
            sample(view, &mut player, t, false);
            view.run_until_parked();
        }
        assert_eq!(sample(view, &mut player, start + 200, false), Some(vec![255; 4]));
        assert!(matches!(player.stage.showing(), Showing::Lasting(_)));
    }
    player.stage.fire(reactions, Trigger::Tap, None);
    assert!(
        sample(view, &mut player, 900, true).is_some(),
        "hold the previous frame until the still is ready"
    );
    view.run_until_parked();
    assert_eq!(sample(view, &mut player, 901, true), Some(vec![255; 4]));
    assert!(!player.animating());
    player.stage.fire(reactions, Trigger::Paused, None);
    view.update(|cx| {
        // The layout is steady in edit mode, but the character keeps its
        // own idle loop, even if the music is paused.
        let mut screen = Screen {
            now: 950,
            still: true,
            view: None,
            rig_still: false,
            auto_rig: None,
            scale: 1.,
            cx,
        };
        let mut bounds = Bounds::new(point(px(0.), px(0.)), size(px(64.), px(96.)));
        assert!(player.frame(&home, true, &mut bounds, &mut screen).is_some());
        assert!(player.animating());
    });
    view.run_until_parked();
    assert!(sample(view, &mut player, 960, false).is_some());
    drop(player);
    let mut transient = Player::default();
    transient.stage.fire(reactions, Trigger::Tap, None);
    assert!(sample(view, &mut transient, 0, false).is_none());
    assert!(transient.has_rig());
    assert!(!transient.replaces_portrait(), "a standalone cue returns to the still");
    view.run_until_parked();
    drop(transient);
    fs::remove_file(&page).expect("remove page");
    let mut broken = Player::default();
    broken.stage.fire(reactions, Trigger::Playing, None);
    assert!(sample(view, &mut broken, 0, false).is_none());
    view.run_until_parked();
    assert!(sample(view, &mut broken, 5, false).is_none());
    assert!(!broken.has_rig(), "a broken pack allows the portrait fallback");
    assert!(!broken.replaces_portrait());
    assert_eq!(broken.problem, Some((0, ArtProblem::NotAnImage)));
    // A second skeleton and metadata must not steal the primary illustration.
    let model = dir.join("model.json");
    let entrance = dir.join("entrance.skel");
    let webp = dir.join("page0.webp");
    fs::write(&model, r#"{"skeleton":{"file":"test.json"},"premultipliedAlpha":true}"#).expect("metadata");
    fs::write(&entrance, b"unused").expect("entrance");
    fs::write(&atlas, "page0.webp\nink\n  xy: 0,0\n  size: 2,2\n").expect("webp atlas");
    RgbaImage::from_pixel(2, 2, Rgba([128, 0, 0, 128]))
        .save(&webp)
        .expect("webp");
    for selection in [&dir, &model] {
        assert_eq!(crate::spine::probe(selection).as_ref(), Some(&path));
    }
    let mut runtime = crate::spine::Runtime::open(&path).expect("webp pack");
    let still = runtime.frame(32, 0, false, true).expect("still");
    assert_eq!(still.get_pixel(9, 11).0, [0, 0, 255, 128]);
    fs::remove_file(webp).expect("remove webp");
    fs::remove_file(entrance).expect("remove entrance");
    fs::remove_file(model).expect("remove metadata");
    fs::remove_file(atlas).expect("remove atlas");
    fs::remove_file(path).expect("remove skeleton");
    fs::remove_dir(dir).expect("empty fixture directory");
}

fn clip_bytes() -> Vec<u8> {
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
    bytes
}

fn movie(path: &str, cue: Option<Cue>) -> Movie {
    Movie {
        path: path.to_owned(),
        cue,
        clip: Clip::from_bytes(clip_bytes(), (4, 4)),
        clock: Clock::default(),
    }
}

fn frame(player: &mut Player, home: &HomeSlice, view: &TestAppContext, now: u64) -> Option<Image> {
    frame_in(player, home, view, now, false)
}

fn frame_in(player: &mut Player, home: &HomeSlice, view: &TestAppContext, now: u64, still: bool) -> Option<Image> {
    view.update(|cx| {
        let mut bounds = Bounds::new(point(px(2.), px(0.)), size(px(2.), px(4.)));
        let mut screen = Screen {
            now,
            still,
            view: None,
            rig_still: false,
            auto_rig: None,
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
fn the_editor_shows_the_character_of_the_video_standing_still(view: &mut TestAppContext) {
    let reactions: Vec<Reaction> = serde_json::from_value(json!([
        {"when":"paused","clip":{"kind":"file","path":"idle"}},
        {"when":"open","clip":{"kind":"file","path":"intro"}}
    ]))
    .expect("reactions");
    let mut home = HomeSlice::default();
    Arc::make_mut(&mut home.doc).hero = Some(
        serde_json::from_value(json!({"art":{"kind":"builtin","id":"muse-01"},"reactions":reactions})).expect("hero"),
    );
    let mut player = Player {
        idle: Some(movie("idle", None)),
        ..Player::default()
    };
    player.stage.fire(&reactions, Trigger::Paused, None);
    player.stage.fire(&reactions, Trigger::Open, None);
    assert!(
        !player.awaits_file(&home),
        "nobody has the file yet, so the portrait stands in"
    );
    home.pictures.insert(
        "hero/0".into(),
        ArtState::Ready {
            path: "idle".into(),
            width: 4,
            height: 4,
            moving: true,
            page: None,
        },
    );
    assert!(player.awaits_file(&home), "no other character in the meantime");
    assert!(frame_in(&mut player, &home, view, 0, true).is_none());
    view.run_until_parked();
    let first = frame_in(&mut player, &home, view, 10, true).expect("the character of the video");
    let later = frame_in(&mut player, &home, view, 900, true).expect("it stays");
    assert!(Arc::ptr_eq(&first, &later), "nothing moves");

    // Into the editor in the middle of the loop, and back.
    frame_in(&mut player, &home, view, 1_000, false);
    view.run_until_parked();
    frame_in(&mut player, &home, view, 1_010, false).expect("the lobby");
    view.run_until_parked();
    let held = frame_in(&mut player, &home, view, 1_050, true).expect("the editor");
    for now in [1_300, 5_000] {
        view.run_until_parked();
        let later = frame_in(&mut player, &home, view, now, true).expect("no gap");
        assert!(Arc::ptr_eq(&held, &later), "it stops where it was");
    }
    let back = frame_in(&mut player, &home, view, 5_010, false).expect("no gap on the way back");
    assert!(Arc::ptr_eq(&held, &back));
    let next = frame_in(&mut player, &home, view, 5_200, false).expect("it goes on");
    assert!(!Arc::ptr_eq(&held, &next));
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

#[gpui_kit::test]
fn auto_rig_plays_in_loop_triggers_reactions_and_yields_to_explicit_clip(view: &mut TestAppContext) {
    use std::fs;
    let dir = std::env::temp_dir().join(format!("aurestia-auto-spine-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).expect("private fixture directory");
    let path = dir.join("test.json");
    let atlas = dir.join("test.atlas");
    let page = dir.join("ink.png");
    let data = json!({
        "skeleton":{"spine":"3.8.99"},
        "bones":[{"name":"root"}],
        "slots":[{"name":"body","bone":"root","attachment":"ink"}],
        "skins":[{"name":"default","attachments":{"body":{"ink":{"width":1,"height":1}}}}],
        "animations":{
            "idle":{"events":[{"time":1}]},
            "interact":{"slots":{"body":{"color":[{"color":"ff0000ff"},{"time":0.2,"color":"ff0000ff"}]}}},
            "special":{"slots":{"body":{"color":[{"color":"00ff00ff"},{"time":0.2,"color":"00ff00ff"}]}}}
        }
    });
    fs::write(&path, data.to_string()).expect("skeleton");
    fs::write(&atlas, "ink.png\nink\n  xy: 0,0\n  size: 2,2\n").expect("atlas");
    RgbaImage::from_pixel(2, 2, Rgba([255; 4])).save(&page).expect("page");
    let auto_path = path.to_str().expect("utf-8 path").to_owned();

    let mut home = HomeSlice::default();
    Arc::make_mut(&mut home.doc).hero = Some(
        serde_json::from_value(json!({
            "art":{"kind":"builtin","id":"muse-01"},
            "reactions":[{"when":"like","gesture":"notes"}]
        }))
        .expect("hero"),
    );
    let mut player = Player::default();
    let sample = |view: &TestAppContext, player: &mut Player, home: &HomeSlice, now, auto_rig: Option<String>| {
        view.update(|cx| {
            let mut bounds = Bounds::new(point(px(0.), px(0.)), size(px(16.), px(32.)));
            let mut screen = Screen {
                now,
                still: false,
                view: None,
                rig_still: false,
                auto_rig,
                scale: 1.,
                cx,
            };
            let image = player.frame(home, true, &mut bounds, &mut screen)?;
            let pixels = image.as_bytes(0)?;
            Some(pixels.as_chunks::<4>().0.iter().find(|p| p[3] > 0)?.to_vec())
        })
    };
    assert!(sample(view, &mut player, &home, 0, Some(auto_path.clone())).is_none());
    assert!(player.has_rig());
    assert!(player.replaces_portrait());
    view.run_until_parked();
    assert_eq!(
        sample(view, &mut player, &home, 0, Some(auto_path.clone())),
        Some(vec![255; 4])
    );

    assert!(player.trigger_rig(false));
    sample(view, &mut player, &home, 10, Some(auto_path.clone()));
    assert!(player.replaces_portrait(), "an automatic touch returns to the rig");
    view.run_until_parked();
    assert_eq!(
        sample(view, &mut player, &home, 10, Some(auto_path.clone())),
        Some(vec![0, 0, 255, 255])
    );

    assert!(player.trigger_rig(true));
    sample(view, &mut player, &home, 20, Some(auto_path.clone()));
    view.run_until_parked();
    assert_eq!(
        sample(view, &mut player, &home, 20, Some(auto_path.clone())),
        Some(vec![0, 255, 0, 255])
    );

    // Clearing the local L2D folder releases the rig cleanly.
    assert!(sample(view, &mut player, &home, 30, None).is_none());
    assert!(!player.has_rig());
    assert!(!player.replaces_portrait());

    // An explicit clip reaction takes precedence over the auto-matched rig.
    let explicit = dir.join("explicit.json");
    let explicit_atlas = dir.join("explicit.atlas");
    let explicit_data = json!({
        "skeleton":{"spine":"3.8.99"},
        "bones":[{"name":"root"}],
        "slots":[{"name":"body","bone":"root","attachment":"ink"}],
        "skins":[{"name":"default","attachments":{"body":{"ink":{"width":1,"height":1}}}}],
        "animations":{"idle":{"slots":{"body":{"color":[{"color":"0000ffff"},{"time":0.2,"color":"0000ffff"}]}}}}
    });
    fs::write(&explicit, explicit_data.to_string()).expect("explicit skeleton");
    fs::write(&explicit_atlas, "ink.png\nink\n  xy: 0,0\n  size: 2,2\n").expect("explicit atlas");
    Arc::make_mut(&mut home.doc).hero = Some(
        serde_json::from_value(json!({
            "art":{"kind":"builtin","id":"muse-01"},
            "reactions":[{"when":"playing","clip":{"kind":"file","path":explicit}}]
        }))
        .expect("explicit hero"),
    );
    player
        .stage
        .fire(&home.doc.hero.as_ref().expect("hero").reactions, Trigger::Playing, None);
    assert!(sample(view, &mut player, &home, 40, Some(auto_path)).is_none());
    view.run_until_parked();
    assert_eq!(sample(view, &mut player, &home, 40, None), Some(vec![255, 0, 0, 255]));

    let _ = fs::remove_dir_all(&dir);
}
