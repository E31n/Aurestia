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
    Atlas::parse(ATLAS, false, |name, _| {
        if name == "a.png" {
            Some((
                RgbaImage::from_fn(2, 2, |_, y| {
                    Rgba(if y == 0 { [255, 0, 0, 255] } else { [0, 0, 255, 255] })
                }),
                [2, 2],
                1,
            ))
        } else {
            Some((RgbaImage::from_pixel(8, 8, Rgba([128, 0, 0, 128])), [8, 8], 1))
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
    assert_eq!(pages.pages[1].get_pixel(0, 0).0, [128, 0, 0, 128]);
    assert!(Atlas::parse("../x.png\nface\nsize:1,1", false, |_, _| panic!("escaped root")).is_none());
}

fn fixture() -> Vec<u8> {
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
    let draw = rig.geometry(&pose, &pages).expect("geometry");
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
    let image = runtime.draw(9000).expect("pixels");
    assert!(image.len() <= 4 * 1024 * 1024);
    let visible: Vec<_> = image.pixels().filter(|p| p[3] != 0).collect();
    let top = visible.first().expect("non-empty");
    assert!(top[2] > top[0], "red at top in BGRA");
    let bottom = visible.last().expect("non-empty");
    assert!(bottom[0] > bottom[2]);
    assert!(json::parse(b"{").is_none());
}

#[test]
fn atlas_supports_all_quarter_turn_rotations() {
    let text = "a.png\nr0\n  rotate: 0\n  xy: 0,0\n  size: 2,4\nr90\n  rotate: 90\n  xy: 0,0\n  size: 2,4\nr180\n  rotate: 180\n  xy: 0,0\n  size: 2,4\nr270\n  rotate: 270\n  xy: 0,0\n  size: 2,4\n";
    let atlas = Atlas::parse(text, true, |_, _| Some((RgbaImage::new(4, 4), [4, 4], 1))).expect("atlas");
    assert_eq!(atlas.regions["r0"].packed(), [2., 4.]);
    assert_eq!(atlas.regions["r0"].uv([0., 0.]), [0., 0.]);
    assert_eq!(atlas.regions["r90"].packed(), [4., 2.]);
    assert_eq!(atlas.regions["r90"].uv([0., 0.]), [0., 2.]);
    assert_eq!(atlas.regions["r180"].packed(), [2., 4.]);
    assert_eq!(atlas.regions["r180"].uv([0., 0.]), [2., 4.]);
    assert_eq!(atlas.regions["r270"].packed(), [4., 2.]);
    assert_eq!(atlas.regions["r270"].uv([0., 0.]), [4., 0.]);
    assert!(
        Atlas::parse("a.png\nbad\n  rotate: 45\n  xy: 0,0\n  size: 2,2\n", true, |_, _| {
            Some((RgbaImage::new(4, 4), [4, 4], 1))
        })
        .is_none()
    );
}
