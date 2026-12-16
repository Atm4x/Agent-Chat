use rune_motion::{Mount, NodeId, NodeSpec, Prop, PropClass, Rect, Scene};

const HOVER: Prop<f32> = Prop::custom(73, PropClass::Opacity);

fn main() {
    let mut scene = Scene::new();
    let id = NodeId(1);
    scene.insert(id, NodeSpec::new(Rect::new(0.0, 0.0, 100.0, 20.0)), Mount::Initial);
    scene.frame_at(0.0);
    scene.set(id, HOVER, 0.25);
    scene.frame_at(0.01);
    let first = scene.presented(id).unwrap();
    let a = scene.get(id, HOVER).unwrap();
    scene.set(id, HOVER, 0.75);
    scene.frame_at(0.02);
    let second = scene.presented(id).unwrap();
    let b = scene.get(id, HOVER).unwrap();
    assert_eq!(first, second);
    assert_ne!(a.to_bits(), b.to_bits());
    assert!(scene.changed().iter().any(|p| p.node == id));
    println!("PASS: identical Presented with changed custom hover track {a} -> {b}");
    let child = NodeId(2);
    scene.insert(child, NodeSpec::new(Rect::new(1.0, 1.0, 20.0, 5.0)).parent(id), Mount::Initial);
    scene.frame_at(0.03);
    scene.set(id, HOVER, 0.5);
    scene.frame_at(0.04);
    let child_before = scene.presented(child).unwrap();
    scene.set(id, HOVER, 0.6);
    scene.frame_at(0.05);
    assert_eq!(child_before, scene.presented(child).unwrap());
    assert!(scene.changed().iter().any(|p| p.node == child));
    println!("PASS: descendant gets presented again despite equal Presented; ancestor hover track changed");
}
