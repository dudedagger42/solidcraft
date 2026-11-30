//! A joint between two parts that start apart: the Joint tool brings B to A (a hole on a plate,
//! a pin 120 mm away).

use serde_json::json;
use solidcore_record::Vec3;
use solidcraft_engine::Sel;
use solidcraft_engine::geom::prelude::*;

use crate::dialogs::Kind;
use crate::dialogs_assembly::Asm;
use crate::scenario::Harness;

fn rim(h: &Harness, body: &str, center: Vec3) -> Sel {
    let st = h.app.session.world_state().unwrap();
    let mesh = st.body(body).unwrap().mesh();
    let index = mesh
        .edges
        .iter()
        .position(|e| crate::dialogs_assembly::circle_of(e).is_some_and(|(c, _)| c.dist(center) < 1e-6))
        .unwrap_or_else(|| panic!("no rim of {body} at {center:?}"));
    Sel::Edge { body: body.into(), index, point: mesh.edges[index][0] }
}

fn pin_x(h: &Harness) -> f64 {
    let st = h.app.session.world_state().unwrap();
    let mesh = st.body("Pin").unwrap().mesh();
    let xs = mesh.edges.iter().flatten().map(|p| p.x);
    let (lo, hi) = xs.fold((f64::MAX, f64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
    (lo + hi) / 2.0
}

fn plate_and_pin(h: &mut Harness, make: &str, ground: bool) {
    h.app.home.open = false;
    for (name, body) in [("Plate", "Plate"), ("Pin", "Pin")] {
        h.app.run("component.activate", json!({"component": "root"})).unwrap();
        if !(make.starts_with("design+") && body == "Plate") {
            h.app.run(make.trim_start_matches("design+"), json!({"name": name})).unwrap();
        }
        if body == "Plate" {
            h.app.run("solid.box", json!({"length": 60, "width": 60, "height": 10, "body_name": "Plate"})).unwrap();
            h.app.run("solid.hole", json!({"position": [30, 30, 10], "diameter": 10})).unwrap();
        } else {
            h.app.run("solid.cylinder", json!({"diameter": 10, "height": 30, "base": [150, 30, 0], "body_name": "Pin"})).unwrap();
        }
    }
    h.app.run("component.activate", json!({"component": "root"})).unwrap();
    if ground && !make.starts_with("design+") {
        h.app.run("occurrence.ground", json!({"occurrence": "Plate:1", "grounded": true})).unwrap();
    }
}

fn revolute_hole_to_pin(h: &mut Harness) -> Result<(), String> {
    h.app.start("joint.create");
    let mut d = h.app.dialog.take().expect("joint dialog");
    if let Kind::Assembly(Asm::Joint(f)) = &mut d.kind {
        f.kind = 1;
    }
    let hole = rim(h, "Plate", Vec3::new(30.0, 30.0, 10.0));
    let pin = rim(h, "Pin", Vec3::new(150.0, 30.0, 0.0));
    d.pick(&h.app.session, hole);
    d.pick(&h.app.session, pin);
    h.app.dialog = Some(d);
    h.frames(2);
    h.step(&json!({"click": {"handle": "dialog:ok"}}))?;
    h.settle();
    Ok(())
}

fn joined(make: &str, ground: bool) -> (Harness, Result<(), String>) {
    let mut h = Harness::new();
    plate_and_pin(&mut h, make, ground);
    assert!((pin_x(&h) - 150.0).abs() < 1e-6);
    let ok = revolute_hole_to_pin(&mut h);
    (h, ok)
}

fn check(make: &str, ground: bool) {
    let (h, ok) = joined(make, ground);
    let joints = h.app.session.doc.assembly.joints.len();
    let x = pin_x(&h);
    assert!(
        ok.is_ok() && joints == 1 && (x - 30.0).abs() < 1e-3,
        "{make}, ground {ground}: ok {ok:?}, joints {joints}, pin x {x}, dialog open {}, status {:?}",
        h.app.dialog.is_some(),
        h.app.status
    );
}

#[test]
fn joint_brings_an_apart_component_to_the_hole() {
    check("component.create", true);
}

#[test]
fn joint_brings_an_apart_ungrounded_component_to_the_hole() {
    check("component.create", false);
}

#[test]
fn joint_brings_an_apart_part_to_the_hole() {
    check("part.create", false);
    check("part.create", true);
}

/// The design's own bodies never move and its first part is grounded when made (#2804), so a
/// joint from a design body to that part is made but moves nothing: it only lines up parts that
/// already sit together. The same with a plain component.
fn moves_nothing(make: &str) {
    let (h, ok) = joined(make, false);
    let status = h.app.status.as_ref().map(|s| s.0.clone()).unwrap_or_default();
    assert!(ok.is_ok() && h.app.session.doc.assembly.joints.len() == 1, "{make}: {ok:?}");
    assert!((pin_x(&h) - 150.0).abs() < 1e-6, "{make}: the pin stays put");
    assert!(status.contains("moves neither part") && status.contains("grounded"), "{make}: {status}");
}

#[test]
fn a_joint_from_the_design_to_its_grounded_first_component_moves_nothing() {
    moves_nothing("design+component.create");
}

#[test]
fn a_joint_from_the_design_to_its_grounded_first_part_moves_nothing() {
    moves_nothing("design+part.create");
}
