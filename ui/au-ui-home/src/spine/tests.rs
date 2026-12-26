use super::*;
use image::Rgba;
use serde_json::json;

const ATLAS: &str = "a.png
size: 2, 2
format: RGBA8888
filter: Linear,Linear
repeat: none
face
  rotate: false
  xy: 0,0
  size: 2,2
  orig: 2,2
  offset: 0,0
  index: -1

b.png
size: 8,8
pma: true
stripe
  rotate: true
  xy: 1,2
  size: 4,2
  orig: 6,8
  offset: 1,3
  index: 0";

pub(super) fn atlas() -> Atlas {
    Atlas::parse(ATLAS, false, |name, _, pma| {
        if name == "a.png" {
            assert!(!pma);
            Some((
                RgbaImage::from_fn(2, 2, |_, y| {
                    Rgba(if y == 0 { [255, 0, 0, 255] } else { [0, 0, 255, 255] })
                })
                .into(),
                [2, 2],
                1,
            ))
        } else {
            assert!(pma);
            Some((RgbaImage::from_pixel(8, 8, Rgba([128, 0, 0, 128])).into(), [8, 8], 1))
        }
    })
    .expect("atlas")
}

#[test]
fn atlas_preserves_trim_rotation_pages_and_pma() {
    let pages = atlas();
    let face = &pages.regions["face"];
    assert_eq!(face.page, 0);
    assert_eq!(face.uv([0., 0.]), [0., 0.]);
    let stripe = &pages.regions["stripe"];
    assert_eq!(stripe.page, 1);
    assert_eq!(stripe.original, [6., 8.]);
    assert_eq!(stripe.offset, [1., 3.]);
    assert_eq!(stripe.uv([0., 0.]), [1., 6.]);
    assert_eq!(stripe.uv([1., 1.]), [3., 2.]);
    assert_eq!(
        pages.pages[1].pixels().expect("page").get_pixel(0, 0).0,
        [128, 0, 0, 128]
    );
    assert!(Atlas::parse("../x.png\nface\nsize:1,1", false, |_, _, _| panic!("escaped root")).is_none());
}

pub(super) fn fixture() -> Vec<u8> {
    serde_json::to_vec(&json!({
        "skeleton":{"spine":"3.8.99"},
        "bones":[{"name":"root"},{"name":"child","parent":"root","x":1}],
        "slots":[{"name":"body","bone":"root","attachment":"face"},{"name":"detail","bone":"child"}],
        "skins":[{"name":"default","attachments":{
            "body":{"face":{"width":2,"height":2}},
            "detail":{"shape":{"type":"mesh","path":"face","uvs":[0,0,1,0,0,1],"triangles":[0,1,2],
            "vertices":[1,0,0,0,1,1,1,1,0,1,1,0,0,1,1]}}
        }},{"name":"alt","attachments":{"detail":{"linked":{"type":"linkedmesh","parent":"shape","path":"face"}}}}],
        "animations":{
            "Default":{"events":[{"time":2}]},
            "IDLE":{"bones":{"root":{"translate":[{"curve":"stepped"},{"time":1,"x":10}]}}},
            "folder/Interact_01":{
                "bones":{"root":{"translate":[{"curve":0.25,"c2":0,"c3":0.75,"c4":1},{"time":1,"x":4}]}},
                "slots":{"detail":{"attachment":[{"name":"linked"},{"time":0.9,"name":null}]}},
                "deform":{"default":{"detail":{"shape":[{},{"time":1,"vertices":[2,0]}]}}},
                "drawOrder":[{"offsets":[{"slot":"body","offset":1}]}]
            },
            "SKILL":{"bones":{"root":{"rotate":[{},{"time":1,"angle":90}]}}}
        }
    }))
    .expect("json")
}

#[test]
fn sample_json_named_linked_weighted_mesh_and_sparse_deform() {
    let rig = json::parse(&fixture()).expect("rig");
    let [idle, touch, special] = rig.roles();
    assert_eq!(&*rig.animations[idle.expect("idle")].name, "IDLE");
    let rest = rig.pose(idle, 0.8);
    assert_eq!(rest.bones[0].pos, [0., 0.]);
    let mut pose = rig.pose(touch, 0.5);
    assert!((pose.bones[0].pos[0] - 2.).abs() < 0.01);
    assert_eq!(pose.order, [1, 0]);
    let pages = atlas();
    let draw = rig.geometry(&pose, &pages.regions).expect("geometry");
    assert_eq!(draw.len(), 2);
    assert!((draw[0].points[0][0] - 3.).abs() < 0.01);
    assert!((draw[0].points[1][0] - 4.).abs() < 0.01);
    assert!(rig.pose(touch, 0.95).slots[1].name.is_none());
    assert_eq!(rig.pose(special, 0.5).bones[0].rotation, 45.);
    pose.mix(&rest, 0.5);
    assert!((pose.bones[0].pos[0] - 1.).abs() < 0.01);
}

#[test]
fn idle_touch_special_pause_and_reduced_motion() {
    let rig = json::parse(&fixture()).expect("rig");
    let mut clock = Clock::default();
    for role in [Role::Touch, Role::Special] {
        clock.start(role);
        clock.tick(0, false, false, &rig);
        clock.tick(10000, false, false, &rig);
        assert_eq!(clock.time, 0.1);
        for step in 1..=8 {
            clock.tick(10000 + step * 100, false, false, &rig);
        }
        let mixed = clock.pose(&rig);
        if role == Role::Touch {
            assert!(mixed.bones[0].pos[0] > 0. && mixed.bones[0].pos[0] < 3.);
        } else {
            assert!(mixed.bones[0].rotation > 0. && mixed.bones[0].rotation < 80.);
        }
        clock.tick(11000, false, false, &rig);
        assert_eq!(clock.role, Role::Idle);
    }
    clock.tick(12000, true, false, &rig);
    let paused = clock.idle;
    clock.tick(80000, false, false, &rig);
    assert_eq!(clock.idle, paused);
    clock.start(Role::Special);
    clock.tick(80100, false, true, &rig);
    assert_eq!((clock.role, clock.idle), (Role::Idle, 0.));
}

#[test]
fn missing_action_stays_in_idle_and_prefixed_aliases_resolve() {
    let mut rig = json::parse(&fixture()).expect("rig");
    rig.animations.retain(|a| a.name.as_ref() != "SKILL");
    let [idle, touch, special] = rig.roles();
    assert!(idle.is_some() && touch.is_some() && special.is_none());
    let mut clock = Clock::default();
    clock.start(Role::Special);
    clock.tick(100, false, false, &rig);
    assert!(!clock.playing());
    assert_eq!(clock.pose(&rig).bones[0].pos, [0., 0.]);
}

#[test]
fn frame_is_upright_bounded_and_not_double_drawn() {
    let rig = json::parse(&fixture()).expect("rig");
    let mut runtime = Runtime::new(rig, atlas()).expect("runtime");
    runtime.tried_gpu = true;
    let image = runtime.draw(9000).expect("pixels");
    // This fixture sweeps across more than four times its height. The
    // texture edge limit wins without stretching the animation vertically.
    assert_eq!(image.width(), 4096);
    assert!(image.height() <= LOBBY_HEIGHT);
    let visible: Vec<_> = image.pixels().filter(|p| p[3] != 0).collect();
    let top = visible.first().expect("non-empty");
    assert!(top[2] > top[0], "red at top in BGRA");
    let bottom = visible.last().expect("non-empty");
    assert!(bottom[0] > bottom[2]);
    assert!(json::parse(b"{").is_none());
}

#[test]
fn wide_lobby_art_keeps_the_requested_height_and_aspect_ratio() {
    for width in [900., 1200., 1920., 2560.] {
        let bounds = geometry::Bounds {
            min: [0., 0.],
            max: [width, 1200.],
        };
        let (w, h, scale) = bounds.frame_size(LOBBY_HEIGHT).expect("frame size");
        assert_eq!(h, 1200);
        assert!(((w - 2) as f32 - width * scale).abs() < 1.);
    }
}

#[test]
fn atlas_supports_all_quarter_turn_rotations() {
    let text = "a.png\nr0\n  rotate: 0\n  xy: 0,0\n  size: 2,4\nr90\n  rotate: 90\n  xy: 0,0\n  size: 2,4\nr180\n  rotate: 180\n  xy: 0,0\n  size: 2,4\nr270\n  rotate: 270\n  xy: 0,0\n  size: 2,4\n";
    let atlas = Atlas::parse(text, true, |_, _, _| Some((RgbaImage::new(4, 4).into(), [4, 4], 1))).expect("atlas");
    assert_eq!(atlas.regions["r0"].packed(), [2., 4.]);
    assert_eq!(atlas.regions["r0"].uv([0., 0.]), [0., 0.]);
    assert_eq!(atlas.regions["r90"].packed(), [4., 2.]);
    assert_eq!(atlas.regions["r90"].uv([0., 0.]), [0., 2.]);
    assert_eq!(atlas.regions["r180"].packed(), [2., 4.]);
    assert_eq!(atlas.regions["r180"].uv([0., 0.]), [2., 4.]);
    assert_eq!(atlas.regions["r270"].packed(), [4., 2.]);
    assert_eq!(atlas.regions["r270"].uv([0., 0.]), [4., 0.]);
    assert!(
        Atlas::parse("a.png\nbad\n  rotate: 45\n  xy: 0,0\n  size: 2,2\n", true, |_, _, _| {
            Some((RgbaImage::new(4, 4).into(), [4, 4], 1))
        })
        .is_none()
    );
}

#[test]
#[ignore = "manual frame timing on a generated atlas"]
fn synthetic_frame_time() {
    use geometry::{Bounds, Draw};
    let mut atlas = Atlas::parse("test.png\nbody\n  xy: 0,0\n  size: 2048,1536\n", true, |_, _, _| {
        let image = RgbaImage::from_fn(2048, 1536, |x, y| Rgba([x as u8 & 127, y as u8 & 127, 64, 180]));
        Some((image.into(), [2048, 1536], 1))
    })
    .expect("atlas");
    let region = &atlas.regions["body"];
    let bounds = Bounds {
        min: [0., 0.],
        max: [2048., 1536.],
    };
    let mut draws: Vec<_> = (0..2)
        .map(|i| Draw {
            slot: 0,
            colors: &[],
            material: None,
            points: vec![[0., 0.], [2048., 0.], [2048., 1536.], [0., 1536.]],
            uv: vec![[0., 0.], [2048., 0.], [2048., 1536.], [0., 1536.]],
            triangles: &[0, 1, 2, 2, 3, 0],
            region: Some(region),
            color: WHITE,
            blend: i,
            clip: None,
        })
        .collect();
    let mut gpu = gpu::Renderer::new(&mut atlas.pages).expect("hardware adapter");
    for height in [720, 1080] {
        let mut timings = Vec::new();
        for _ in 0..12 {
            let start = std::time::Instant::now();
            let image = gpu.render(&atlas, &draws, bounds, height).expect("GPU frame");
            timings.push(start.elapsed());
            assert_eq!(image.height(), height);
            assert_eq!(image.get_pixel(0, 0)[3], 0);
            assert_eq!(image.get_pixel(image.width() / 2, height / 2)[3], 255);
        }
        timings.sort();
        eprintln!("GPU height {height}: {:.2} ms/frame", timings[6].as_secs_f64() * 1000.);
        let mut timings = Vec::new();
        for _ in 0..5 {
            let start = std::time::Instant::now();
            let image = raster::render(&atlas, &draws, bounds, height).expect("frame");
            std::hint::black_box(&image);
            timings.push(start.elapsed());
        }
        timings.sort();
        eprintln!(
            "{:?}: {:.2} ms/frame",
            bounds.frame_size(height).expect("frame size"),
            timings[2].as_secs_f64() * 1000.
        );
    }
    // A concave mask cuts out the upper right corner. The next slot
    // clears it and remains visible outside the clipped area.
    draws.truncate(1);
    draws[0].clip = Some(0);
    draws.insert(
        0,
        Draw {
            slot: 0,
            colors: &[],
            material: None,
            points: vec![
                [0., 0.],
                [2048., 0.],
                [2048., 768.],
                [1024., 768.],
                [1024., 1536.],
                [0., 1536.],
            ],
            region: None,
            uv: vec![],
            triangles: &[],
            color: WHITE,
            blend: 0,
            clip: None,
        },
    );
    let image = gpu.render(&atlas, &draws, bounds, 720).expect("clipped frame");
    assert_eq!(image.get_pixel(800, 120)[3], 0);
    let inside = image.get_pixel(800, 600);
    assert_eq!(inside[3], 180);
    assert!(inside[0].abs_diff(91) <= 1, "straight BGRA {inside:?}");
    draws[1].clip = None;
    let image = gpu.render(&atlas, &draws, bounds, 720).expect("unclipped frame");
    assert_eq!(image.get_pixel(800, 120)[3], 180);
}
