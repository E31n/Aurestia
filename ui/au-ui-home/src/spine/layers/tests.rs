use super::*;
use serde_json::json;

#[test]
fn overlay_timing_respects_roles_delays_and_loops() {
    let clock = Clock {
        elapsed: 8.,
        time: 0.4,
        role: Role::Touch,
        ..Clock::default()
    };
    let frame = Frame {
        clock: &clock,
        bones: Vec::new(),
        local: &[],
        role: "Interact",
    };
    assert_eq!(frame.time(&json!({"only":"Special"})), None);
    assert_eq!(frame.time(&json!({"only":"Interact","delay":0.5})), None);
    assert_eq!(frame.time(&json!({"only":"Interact","delay":0.2})), Some(0.2));
    let track = json!({"length":3,"loopFrom":1,"loop":true,"frames":[[0,0,1],[3,6,1]]});
    assert_eq!(frame.sample(&track, 8., 2).unwrap()[1], 4.);
    let off = json!({"frames":[[0,0,0],[1,1,1]]});
    assert!(frame.sample(&off, 0.9, 2).is_none());
}

#[test]
fn overlays_follow_the_current_slot_order_and_keep_stencil_indices() {
    let rig = json::parse(&super::super::tests::fixture()).unwrap();
    let atlas = super::super::tests::atlas();
    let pose = rig.pose(rig.roles()[1], 0.);
    let mut draw = rig.geometry(&pose, &atlas.regions).unwrap();
    assert_eq!(draw.len(), 2);
    assert_eq!(draw[0].slot, 1);
    draw[0].region = None;
    draw[1].clip = Some(0);
    let mut node = json!({"texture":0,"vertices":[0,0,1,0,1,1],"uvs":[0,0,1,0,1,1],"triangles":[0,1,2]});
    let mesh = Mesh::read(&mut node, 2).unwrap();
    let mut empty = J::Null;
    let scene = Scene {
        bounds: Bounds::default(),
        entries: vec![
            Entry::Part(0),
            Entry::Layer(Box::new(Layer { mesh, node, bone: None })),
            Entry::Part(1),
        ],
        separators: vec![false, true],
        textures: vec![Page {
            region: Region::full(0, [2.; 2]),
            wrap: 0.,
        }],
        particles: particles::Systems::read(&mut empty, &rig),
    };
    let draw = scene.compose(&pose, &Clock::default(), draw);
    assert!(draw[0].material.is_some());
    assert_eq!(draw[2].clip, Some(1));
    assert_eq!(draw[2].slot, 0);
}

#[test]
fn malformed_mesh_cannot_escape_the_vertex_buffer() {
    let mut v = json!({"vertices":[0,0,1,0,1,1],"uvs":[0,0,1,0,1,1],"triangles":[0,1,3]});
    assert!(Mesh::read(&mut v, 2).is_none());
    assert!(Mesh::read(&mut json!(123), 3).is_none());
}
