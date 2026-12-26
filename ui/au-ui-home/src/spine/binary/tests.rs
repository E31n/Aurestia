use super::*;

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn raw(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b);
    }
    fn string(&mut self, s: &str) {
        self.0.push(s.len() as u8 + 1);
        self.raw(s.as_bytes());
    }
    fn floats(&mut self, values: &[f32]) {
        for f in values {
            self.raw(&f.to_be_bytes());
        }
    }
    fn slot(&mut self, name: &str, bone: u8, attachment: u8) {
        self.string(name);
        self.raw(&[bone]);
        self.raw(&[255; 8]);
        self.raw(&[attachment, 0]);
    }
}

fn fixture() -> Vec<u8> {
    let mut w = Writer::default();
    w.string("hash");
    w.string("3.8.99");
    w.floats(&[0., 0., 4., 4.]);
    w.raw(&[1]);
    w.floats(&[30.]);
    w.string("img");
    w.string("audio");
    w.raw(&[5]);
    for s in ["face", "mesh", "alt", "linked", "event"] {
        w.string(s);
    }
    w.raw(&[2]);
    for name in ["root", "child"] {
        w.string(name);
        if name == "child" {
            w.raw(&[0]);
        }
        w.floats(&[0., 0., 0., 1., 1., 0., 0., 0.]);
        w.raw(&[0, 0, 255, 255, 255, 255]);
    }
    w.raw(&[2]);
    w.slot("a", 0, 1);
    w.slot("b", 1, 0);
    w.raw(&[0, 0, 0]); // constraints
    w.raw(&[2, 0, 1, 1, 0, 0, 0]);
    w.floats(&[0., 0., 0., 1., 1., 2., 2.]);
    w.raw(&[255; 4]);
    w.raw(&[1, 1, 2, 0, 2, 1]);
    w.raw(&[255; 4]);
    w.raw(&[3]);
    w.floats(&[0., 0., 1., 0., 0., 1.]);
    w.raw(&[3, 0, 0, 0, 1, 0, 2, 0]);
    w.floats(&[0., 0., 1., 0., 0., 1.]);
    w.raw(&[3, 0]);
    w.floats(&[1., 1.]);
    w.raw(&[1, 3, 0, 0, 0, 0, 1, 1, 1, 4, 0, 3, 1]);
    w.raw(&[255; 4]);
    w.raw(&[0, 2, 1]);
    w.floats(&[1., 1.]);
    w.raw(&[1, 5, 0]);
    w.floats(&[0.]);
    w.string("");
    w.raw(&[0]);
    w.raw(&[1]);
    w.string("Idle");
    w.raw(&[1, 1, 1, 0, 2]);
    w.floats(&[0.]);
    w.raw(&[4]);
    w.floats(&[1.]);
    w.raw(&[0]);
    w.raw(&[1, 0, 1, 0, 4]);
    w.floats(&[0., 0.]);
    w.raw(&[1]);
    w.floats(&[1., 10.]);
    w.raw(&[2]);
    w.floats(&[0.25, 0., 0.75, 1.]);
    w.floats(&[2., 20.]);
    w.raw(&[0]);
    w.floats(&[3., 30.]);
    w.raw(&[0, 0, 0]); // constraint timelines
    w.raw(&[1, 0, 1, 1, 1, 2, 1]);
    w.floats(&[0.]);
    w.raw(&[1, 0]);
    w.floats(&[2.]);
    w.raw(&[1]);
    w.floats(&[1.]);
    w.raw(&[1, 0, 1]);
    w.raw(&[1]);
    w.floats(&[4.]);
    w.raw(&[0, 0]);
    w.floats(&[0.]);
    w.raw(&[0]);
    w.0
}

#[test]
fn binary_loads_geometry_timing_deform_events_and_draw_order() {
    let bytes = fixture();
    let rig = parse(&bytes).expect("binary");
    assert_eq!(rig.roles(), [Some(0), None, None]);
    assert_eq!(rig.animations[0].duration, 4.);
    let pose = rig.pose(Some(0), 0.5);
    assert_eq!(pose.bones[0].rotation, 0.);
    let atlas = super::super::tests::atlas();
    let draw = rig.geometry(&pose, &atlas.regions).expect("geometry");
    assert_eq!(draw.len(), 2);
    assert_eq!(draw[1].points[0], [2., 0.]);
    let pose = rig.pose(Some(0), 1.5);
    assert_eq!(pose.order, [1, 0]);
    assert!(pose.slots[1].name.is_none());
    assert!((pose.bones[0].rotation - 15.).abs() < 0.01);
    assert_eq!(rig.pose(Some(0), 2.5).bones[0].rotation, 25.);
    for n in 0..bytes.len() {
        assert!(parse(&bytes[..n]).is_none(), "prefix {n}");
    }
    assert!(parse(&[255; 24]).is_none());
}
