use serde_json::Value;
use solidcraft_derive::json;
use solidcraft_geom::prelude::*;

use crate::Session;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    match s.execute(id, &p) {
        Ok(v) => v,
        Err(e) => panic!("{id} {p}: {e}"),
    }
}

/// The other sketch: a line on the XZ plane that crosses the XY plane at x = 5.
fn other_sketch(s: &mut Session) -> u64 {
    let id = run(s, "sketch.create", json!({"plane": "XZ"}))["sketch"].as_u64().unwrap();
    run(s, "sketch.line", json!({"points": [[5, -5], [5, 5]], "ids": ["l1"]}));
    run(s, "sketch.finish", json!({}));
    id
}

/// The point of the sketch being edited, by id.
fn point(si: &Value, id: &str) -> Value {
    si["points"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone()
}

/// A Pierce constraint holds a point of this sketch where a curve of another sketch crosses
/// this sketch's plane (#3599): the point of the XY sketch sits on the XZ sketch's line.
#[test]
fn a_pierce_constraint_holds_a_point_where_another_sketches_curve_crosses_this_plane() {
    let mut s = crate::session();
    let other = other_sketch(&mut s);
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    run(&mut s, "sketch.point", json!({"point": [20, 20], "id": "p1"}));

    let r = run(&mut s, "sketch.constraint.pierce", json!({"point": "p1", "curve": {"sketch": other, "curve": "l1"}}));
    assert!(r["constraint"].is_string(), "{r}");

    // The point of this sketch now sits where the other sketch's line crosses this plane.
    let si = run(&mut s, "sketch.inspect", json!({}));
    let p = point(&si, "p1");
    assert!((p["at"][0].as_f64().unwrap() - 5.0).abs() < 1e-9, "{p}");
    assert!(p["at"][1].as_f64().unwrap().abs() < 1e-9, "{p}");
    assert!((p["world"][2].as_f64().unwrap()).abs() < 1e-9, "{p}");

    // The constraint is a Pierce one, named as such.
    let c = si["constraints"].as_array().unwrap().iter().find(|c| c["name"] == "Pierce").unwrap().clone();
    assert_eq!(c["type"], "pierce", "{c}");
    assert_eq!(c["sketch"], other, "{c}");
    assert_eq!(c["curve"], "l1", "{c}");

    // The point is held there, not free to be dragged off the curve.
    assert_eq!(p["fixed"], true, "{p}");
}

/// The point follows the other sketch: the curve moves, the pierced point moves with it.
#[test]
fn a_pierced_point_follows_the_curve_of_the_other_sketch() {
    let mut s = crate::session();
    let other = other_sketch(&mut s);
    let pierced = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].as_u64().unwrap();
    run(&mut s, "sketch.point", json!({"point": [20, 20], "id": "p1"}));
    run(&mut s, "sketch.constraint.pierce", json!({"point": "p1", "curve": {"sketch": other, "curve": "l1"}}));
    run(&mut s, "sketch.finish", json!({}));

    // The other sketch's line moves across this plane: the pierced point follows it.
    // The pierce names `l1`, so `l1` itself moves 2 mm along x (5 + 2 = 7). A second line drawn
    // at x = 7 would not move the pierced curve.
    run(&mut s, "sketch.edit", json!({"sketch": other}));
    run(&mut s, "sketch.move", json!({"entities": ["l1"], "translate": [2, 0]}));
    run(&mut s, "sketch.finish", json!({}));

    let si = run(&mut s, "sketch.inspect", json!({"sketch": pierced}));
    let p = point(&si, "p1");
    assert!((p["at"][0].as_f64().unwrap() - 7.0).abs() < 1e-9, "{p}");
}

/// A Pierce constraint needs a curve of another sketch: anything else is refused.
#[test]
fn a_pierce_constraint_needs_a_curve_of_another_sketch() {
    let mut s = crate::session();
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    run(&mut s, "sketch.point", json!({"point": [20, 20], "id": "p1"}));
    let e = s.execute("sketch.constraint.pierce", &json!({"point": "p1", "curve": {"sketch": "p1"}})).unwrap_err().to_string();
    assert!(e.contains("curve"), "{e}");
}

/// The pierced curve in a moved component is read where the component puts it, not in the
/// component's own coordinates: the line at the component's local x = 5, its component moved 50 mm along X, crosses the root's XY plane at
/// x = 55 (it was held at 5), while editing and after the sketch is rebuilt.
#[test]
fn a_pierced_curve_in_a_moved_component_is_read_where_the_component_puts_it() {
    let mut s = crate::session();
    run(&mut s, "component.create", json!({"name": "Part", "activate": true}));
    let other = other_sketch(&mut s);
    run(&mut s, "component.activate", json!({"component": "root"}));
    run(&mut s, "occurrence.ground", json!({"occurrence": "Part:1", "grounded": false}));
    run(&mut s, "occurrence.move", json!({"occurrence": "Part:1", "space": "local", "to_matrix": [1, 0, 0, 50, 0, 1, 0, 0, 0, 0, 1, 0]}));
    let pierced = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].as_u64().unwrap();
    run(&mut s, "sketch.point", json!({"point": [20, 20], "id": "p1"}));
    run(&mut s, "sketch.constraint.pierce", json!({"point": "p1", "curve": {"sketch": other, "curve": "l1"}}));
    let p = point(&run(&mut s, "sketch.inspect", json!({})), "p1");
    assert!((p["at"][0].as_f64().unwrap() - 55.0).abs() < 1e-9, "while editing: {p}");
    assert!(p["at"][1].as_f64().unwrap().abs() < 1e-9, "{p}");
    run(&mut s, "sketch.finish", json!({}));
    let p = point(&run(&mut s, "sketch.inspect", json!({"sketch": pierced})), "p1");
    assert!((p["at"][0].as_f64().unwrap() - 55.0).abs() < 1e-9, "after the rebuild: {p}");
}

/// A curve of a part whose move is not captured is pierced where the part is shown, and the stored
/// point stays there when the sketch is edited further (#45727): x = 55 for the line at the part's
/// x = 5.
#[test]
fn a_pierced_curve_of_a_part_with_a_pending_move_is_read_where_the_part_is_shown() {
    let mut s = crate::session();
    run(&mut s, "component.create", json!({"name": "Part", "grounded": false, "activate": true}));
    let other = other_sketch(&mut s);
    run(&mut s, "component.activate", json!({"component": "root"}));
    run(&mut s, "occurrence.move", json!({"occurrence": "Part:1", "translate": [50, 0, 0], "capture": false}));
    let pierced = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].as_u64().unwrap();
    run(&mut s, "sketch.point", json!({"point": [20, 20], "id": "p1"}));
    run(&mut s, "sketch.constraint.pierce", json!({"point": "p1", "curve": {"sketch": other, "curve": "l1"}}));
    let check = |s: &Session, what: &str| {
        let at = s.doc.sketch(pierced).unwrap().points.iter().find(|p| p.id == "p1").unwrap().pos;
        assert!((at.x - 55.0).abs() < 1e-9 && at.y.abs() < 1e-9, "{what}: {at:?}");
    };
    check(&s, "as made");
    run(&mut s, "sketch.line", json!({"points": [[200, 200], [210, 200]]}));
    check(&s, "after an edit");
}

/// A sketch on another part's construction plane is pierced where that plane is placed (#45727): the
/// part is 10 mm up with its plane at 5, and the line runs from z = 14 to 16.
#[test]
fn a_sketch_on_a_moved_parts_construction_plane_is_pierced_where_the_plane_is() {
    let mut s = crate::session();
    run(&mut s, "component.create", json!({"name": "Part", "grounded": false, "activate": true}));
    run(&mut s, "construct.plane.offset", json!({"base": "XY", "offset": 5, "name": "Level"}));
    run(&mut s, "component.activate", json!({"component": "root"}));
    run(&mut s, "occurrence.move", json!({"occurrence": "Part:1", "translate": [0, 0, 10]}));
    // Up in the XZ plane is -z.
    let upright = run(&mut s, "sketch.create", json!({"plane": "XZ"}))["sketch"].as_u64().unwrap();
    run(&mut s, "sketch.line", json!({"points": [[7, -14], [7, -16]], "ids": ["l1"]}));
    run(&mut s, "sketch.finish", json!({}));
    run(&mut s, "sketch.create", json!({"plane": "Level"}));
    run(&mut s, "sketch.point", json!({"point": [20, 20], "id": "p1"}));
    run(&mut s, "sketch.constraint.pierce", json!({"point": "p1", "curve": {"sketch": upright, "curve": "l1"}}));
    let p = point(&run(&mut s, "sketch.inspect", json!({})), "p1");
    for (axis, at) in [7.0, 0.0, 15.0].into_iter().enumerate() {
        assert!((p["world"][axis].as_f64().unwrap() - at).abs() < 1e-9, "{p}");
    }
}

/// Where the saved point `mark` of sketch `id` lies in the design: the point as the edits left it, not
/// the rebuilt one, on the plane as it is built.
fn saved_point(s: &Session, id: u64) -> cad_values::Vec3 {
    let at = s.doc.sketch(id).unwrap().points.iter().find(|p| p.id == "mark").unwrap().pos;
    s.model.state().sketch(id).unwrap().plane.to_world(at)
}

/// A root sketch on a plane that comes from a part with a move not captured keeps its pierced point
/// through further edits (#45727): the plane stands where the design has it, so the curve is read
/// there too. Counted for the curve alone, the move put the saved point 50 off it. Once the move is
/// captured, the plane, the point and the curve have gone with the part.
#[test]
fn a_pierced_point_stays_on_a_plane_made_from_a_part_with_a_pending_move() {
    let offset = |base: Value| ("construct.plane.offset", json!({"base": base, "offset": 1, "name": "Above"}));
    let corners = json!({"a": {"vertex": [10, 0, 2]}, "b": {"vertex": [20, 0, 2]}, "c": {"vertex": [10, 10, 2]}, "name": "Above"});
    let face = json!({"face": [15, 5, 2]});
    let planes = [
        ("the part's plane", None, json!("Level"), 2.0),
        ("a plane on it", Some(offset(json!("Level"))), json!("Above"), 3.0),
        ("a plane over its face", Some(offset(face.clone())), json!("Above"), 3.0),
        ("a plane through its corners", Some(("construct.plane.three_points", corners)), json!("Above"), 2.0),
        ("its face", None, face, 2.0),
    ];
    let mut failed = Vec::new();
    for (what, plane, on, height) in planes {
        let mut s = crate::session();
        run(&mut s, "component.create", json!({"name": "Part", "grounded": false, "activate": true}));
        run(&mut s, "construct.plane.offset", json!({"base": "XY", "offset": 2, "name": "Level"}));
        let other = other_sketch(&mut s);
        run(&mut s, "solid.box", json!({"corner": [10, 0, 0], "length": 10, "width": 10, "height": 2, "operation": "new"}));
        run(&mut s, "component.activate", json!({"component": "root"}));
        if let Some((command, params)) = plane {
            run(&mut s, command, params);
        }
        // Made before the move: a sketch made on the face of a moved part captures the move.
        let pierced = run(&mut s, "sketch.create", json!({"plane": on}))["sketch"].as_u64().unwrap();
        run(&mut s, "sketch.point", json!({"point": [20, 20], "id": "mark"}));
        run(&mut s, "sketch.finish", json!({}));
        run(&mut s, "occurrence.move", json!({"occurrence": "Part:1", "translate": [50, 0, 0], "capture": false}));
        run(&mut s, "sketch.edit", json!({"sketch": pierced}));
        run(&mut s, "sketch.constraint.pierce", json!({"point": "mark", "curve": {"sketch": other, "curve": "l1"}}));
        let mut check = |s: &Session, when: &str, x: f64| {
            let p = saved_point(s, pierced);
            if p.dist(cad_values::Vec3::new(x, 0.0, height)) > 1e-9 {
                failed.push(format!("{what}, {when}: {p:?}"));
            }
        };
        check(&s, "as made", 5.0);
        for y in [200, 220] {
            run(&mut s, "sketch.line", json!({"points": [[200, y], [210, y]]}));
            check(&s, "after an edit", 5.0);
        }
        run(&mut s, "sketch.finish", json!({}));
        run(&mut s, "component.capture_position", json!({"timeline": false}));
        check(&s, "captured", 55.0);
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// A root plane that owes nothing to the moved part stands where it is shown, also one over a face
/// of the root's own body: its sketch has the part's curve where the part is shown, as one on an
/// origin plane does (#45727).
#[test]
fn a_sketch_on_a_plane_of_its_own_component_is_pierced_where_the_part_is_shown() {
    for (base, height) in [(json!("Low"), 2.0), (json!({"face": [105, 5, 2]}), 3.0)] {
        let mut s = crate::session();
        run(&mut s, "component.create", json!({"name": "Part", "grounded": false, "activate": true}));
        let other = other_sketch(&mut s);
        run(&mut s, "component.activate", json!({"component": "root"}));
        run(&mut s, "solid.box", json!({"corner": [100, 0, 0], "length": 10, "width": 10, "height": 2, "operation": "new"}));
        run(&mut s, "construct.plane.offset", json!({"base": "XY", "offset": 1, "name": "Low"}));
        run(&mut s, "construct.plane.offset", json!({"base": base, "offset": 1, "name": "High"}));
        run(&mut s, "occurrence.move", json!({"occurrence": "Part:1", "translate": [50, 0, 0], "capture": false}));
        let pierced = run(&mut s, "sketch.create", json!({"plane": "High"}))["sketch"].as_u64().unwrap();
        run(&mut s, "sketch.point", json!({"point": [20, 20], "id": "mark"}));
        run(&mut s, "sketch.constraint.pierce", json!({"point": "mark", "curve": {"sketch": other, "curve": "l1"}}));
        for y in [200, 220, 240] {
            let p = saved_point(&s, pierced);
            assert!(p.dist(cad_values::Vec3::new(55.0, 0.0, height)) < 1e-9, "{base}, before the line at {y}: {p:?}");
            run(&mut s, "sketch.line", json!({"points": [[200, y], [210, y]]}));
        }
    }
}
