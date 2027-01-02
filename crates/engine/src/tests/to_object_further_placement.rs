//! An extrude To Object on a part of another component follows that part when a parameter or a move
//! takes it somewhere else, whichever placement of the component was picked (#45683).

use super::*;
use solidcraft_derive::json;

/// How the wall of component `Side` gets its place: drawn at x = `s`, or drawn at x = 0 and the
/// placement moved there, by the parameter or by numbers.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Drawn,
    ByParameter,
    ByNumbers,
}

fn face_at(second: bool) -> [f64; 3] {
    [40.0, if second { 57.0 } else { 7.0 }, 6.0]
}

/// A wall 6 x 20 x 15 with its near face at x = `s` = 40, or a second placement of it 50 further
/// along y, and opposite it a 7 x 6 sketch at x = 8.
fn wall(place: Place, second: bool) -> Session {
    let mut s = Session::default();
    run(&mut s, "parameters.change", json!({"name": "s", "expression": "40 mm"}));
    run(&mut s, "component.create", json!({"name": "Side", "activate": true, "grounded": false}));
    let corner = if place == Place::Drawn { json!(["s", 0, 0]) } else { json!([0, 0, 0]) };
    run(&mut s, "solid.box", json!({"corner": corner, "length": 6, "width": 20, "height": 15, "operation": "new", "body_name": "Wall"}));
    run(&mut s, "component.activate", json!({"component": "root"}));
    if second {
        run(&mut s, "occurrence.copy", json!({"occurrence": "Side"}));
    }
    let y = if second { 50.0 } else { 0.0 };
    let by = match place {
        Place::Drawn => json!([0, y, 0]),
        Place::ByParameter => json!(["s", y, 0]),
        Place::ByNumbers => json!([40, y, 0]),
    };
    if second || place != Place::Drawn {
        run(&mut s, "occurrence.move", json!({"occurrence": if second { "Side:2" } else { "Side" }, "translate": by, "capture": true}));
    }
    run(&mut s, "sketch.create", json!({"plane": {"origin": [8, 0, 0], "x_dir": [0, 1, 0], "y_dir": [0, 0, 1]}, "name": "S"}));
    run(&mut s, "sketch.rectangle.two_point", json!({"p0": [y + 4.0, 3], "p1": [y + 11.0, 9]}));
    run(&mut s, "sketch.finish", json!({}));
    s
}

/// [`wall`] with the rod extruded from the sketch To Object, on the wall.
fn rod(place: Place, second: bool) -> Session {
    let mut s = wall(place, second);
    run(&mut s, "solid.extrude", json!({"sketch": "S", "to": face_at(second), "operation": "new", "body_name": "Rod"}));
    reaches(&mut s, 40.0, "as made");
    s
}

/// The rod runs from x = 8 to `x`.
fn reaches(s: &mut Session, x: f64, what: &str) {
    let volume = run(s, "inspect.measure", json!({"bodies": ["Rod"]}))["bodies"][0]["volume_mm3"].as_f64().unwrap();
    assert!((volume - 42.0 * (x - 8.0)).abs() < 1e-6, "{what}: the rod reaches x = {}, not {x}", 8.0 + volume / 42.0);
}

fn set_s(s: &mut Session, mm: f64) {
    run(s, "parameters.change", json!({"name": "s", "expression": format!("{mm} mm")}));
}

/// The placements the rod's feature pins, by component.
fn paths(s: &Session) -> Vec<Vec<u64>> {
    let extent = s.doc.features.iter().find_map(|f| match &f.kind {
        solidcraft_doc::FeatureKind::Extrude { extent, .. } => Some(extent),
        _ => None,
    });
    extent.unwrap().picked_placements.iter().map(|p| p.path.clone()).collect()
}

#[test]
fn a_rod_to_a_further_placement_follows_the_wall_the_parameter_moves_in_the_part() {
    for second in [false, true] {
        let mut s = rod(Place::Drawn, second);
        assert_eq!(paths(&s).iter().any(|path| !path.is_empty()), second, "only a further placement is named");
        set_s(&mut s, 29.0);
        reaches(&mut s, 29.0, if second { "second placement" } else { "first placement" });
    }
}

#[test]
fn a_rod_follows_a_part_the_parameter_places() {
    for second in [false, true] {
        let mut s = rod(Place::ByParameter, second);
        for mm in [29.0, 33.0] {
            set_s(&mut s, mm);
            reaches(&mut s, mm, if second { "second placement" } else { "first placement" });
        }
        run(&mut s, "edit.undo", json!({}));
        reaches(&mut s, 29.0, "after undo");
    }
}

/// A move by the user takes the rod along with the placement it was picked on, and with no other.
#[test]
fn a_rod_follows_the_moved_placement_it_was_picked_on() {
    let mut s = rod(Place::ByNumbers, true);
    run(&mut s, "occurrence.move", json!({"occurrence": "Side:1", "translate": [3, -5, 0], "capture": true}));
    reaches(&mut s, 40.0, "the other placement moved");
    for x in [29.0, 35.0] {
        let now = if x < 30.0 { -11.0 } else { 6.0 };
        run(&mut s, "occurrence.move", json!({"occurrence": "Side:2", "translate": [now, 0, 0], "capture": true}));
        reaches(&mut s, x, "its placement moved");
    }
}

/// Without the placement it was picked on, the rod stays as it is: it does not go over to another
/// placement of the part when that one moves, by numbers or by the parameter.
#[test]
fn a_rod_stays_when_the_placement_it_was_picked_on_is_deleted() {
    let mut s = rod(Place::ByNumbers, true);
    run(&mut s, "occurrence.delete", json!({"occurrence": "Side:2"}));
    reaches(&mut s, 40.0, "its placement deleted");
    run(&mut s, "occurrence.move", json!({"occurrence": "Side:1", "translate": [20, 5, 0], "capture": true}));
    reaches(&mut s, 40.0, "the other placement moved");
    run(&mut s, "occurrence.move", json!({"occurrence": "Side:1", "translate": ["s", 0, 0], "capture": true}));
    set_s(&mut s, 29.0);
    reaches(&mut s, 40.0, "the other placement moved by the parameter");
}

/// A copy of the assembly ends on its own copy of the wall it was picked on, 20 further out than the
/// first, and follows it.
#[test]
fn a_copied_assembly_ends_on_its_own_further_placement() {
    let mut s = Session::default();
    run(&mut s, "parameters.change", json!({"name": "s", "expression": "40 mm"}));
    run(&mut s, "component.create", json!({"name": "Asm", "activate": true, "grounded": false}));
    run(&mut s, "component.create", json!({"name": "Side", "activate": true, "grounded": false}));
    run(&mut s, "solid.box", json!({"corner": ["s", 0, 0], "length": 6, "width": 20, "height": 15, "operation": "new", "body_name": "Wall"}));
    run(&mut s, "component.activate", json!({"component": "Asm"}));
    run(&mut s, "occurrence.copy", json!({"occurrence": "Side"}));
    run(&mut s, "occurrence.move", json!({"occurrence": "Side:2", "translate": [20, 50, 0], "capture": true}));
    run(&mut s, "sketch.create", json!({"plane": {"origin": [8, 0, 0], "x_dir": [0, 1, 0], "y_dir": [0, 0, 1]}, "name": "S"}));
    run(&mut s, "sketch.rectangle.two_point", json!({"p0": [54, 3], "p1": [61, 9]}));
    run(&mut s, "sketch.finish", json!({}));
    run(&mut s, "solid.extrude", json!({"sketch": "S", "to": [60, 57, 6], "operation": "new", "body_name": "Rod"}));
    run(&mut s, "component.activate", json!({"component": "root"}));
    run(&mut s, "component.paste_new", json!({"component": "Asm"}));
    for (wall, x) in [(40.0, 60.0), (29.0, 49.0)] {
        set_s(&mut s, wall);
        let bodies = run(&mut s, "inspect.measure", json!({}))["bodies"].clone();
        let volume: f64 = bodies.as_array().unwrap().iter().map(|b| b["volume_mm3"].as_f64().unwrap()).sum();
        // Four walls of 6 x 20 x 15 and two rods.
        assert!((volume - 4.0 * 1800.0 - 2.0 * 42.0 * (x - 8.0)).abs() < 1e-6, "ends at {x}: {volume}");
    }
}

/// A cut made at the top To Object on one part of an assembly, through another part of it, comes
/// along with a copy of the assembly: it ends on the copy's own part, wherever the assembly stands.
#[test]
fn a_cut_brought_along_with_a_copied_assembly_ends_where_it_did() {
    for at in [0.0, 100.0] {
        let mut s = Session::default();
        run(&mut s, "component.create", json!({"name": "Asm", "activate": true, "grounded": false}));
        for (name, corner, length) in [("Plate", [0, 0, 0], 30), ("Stop", [20, 0, 10], 6)] {
            run(&mut s, "component.activate", json!({"component": "Asm"}));
            run(&mut s, "component.create", json!({"name": name, "activate": true, "grounded": false}));
            run(&mut s, "solid.box", json!({"corner": corner, "length": length, "width": 20, "height": 10, "operation": "new", "body_name": name}));
        }
        run(&mut s, "component.activate", json!({"component": "root"}));
        run(&mut s, "occurrence.move", json!({"occurrence": "Asm", "translate": [at, 0, 0], "capture": true}));
        run(&mut s, "sketch.create", json!({"plane": {"origin": [at, 0, 0], "x_dir": [0, 1, 0], "y_dir": [0, 0, 1]}, "name": "S"}));
        run(&mut s, "sketch.rectangle.two_point", json!({"p0": [5, 5], "p1": [15, 10]}));
        run(&mut s, "sketch.finish", json!({}));
        run(&mut s, "solid.extrude", json!({"sketch": "S", "to": [at + 20.0, 10, 15], "operation": "cut", "targets": ["Plate"]}));
        run(&mut s, "component.paste_new", json!({"component": "Asm"}));
        let bodies = run(&mut s, "inspect.measure", json!({}))["bodies"].clone();
        let mut volumes: Vec<f64> = bodies.as_array().unwrap().iter().map(|b| b["volume_mm3"].as_f64().unwrap()).collect();
        volumes.sort_by(f64::total_cmp);
        // Each plate of 30 x 20 x 10 loses 20 x 10 x 5.
        let close = volumes.iter().zip([1200.0, 1200.0, 5000.0, 5000.0]).all(|(v, want)| (v - want).abs() < 1e-6);
        assert!(close && volumes.len() == 4, "assembly at {at}: {volumes:?}");
    }
}

/// Picking the face again on an extrude made without it, and what a saved design keeps. The same
/// point sent again finds the face a design saved before it had no name for.
#[test]
fn a_further_placement_picked_in_an_edit_is_followed_after_reopening() {
    let mut s = wall(Place::Drawn, true);
    let made = run(&mut s, "solid.extrude", json!({"sketch": "S", "distance": 10, "operation": "new", "body_name": "Rod"}));
    run(&mut s, "timeline.edit", json!({"feature": made["feature"], "set": {"extent.to": face_at(true)}}));
    reaches(&mut s, 40.0, "picked in the edit");
    let reopened = solidcraft_doc::Document::from_json(&s.doc.to_json()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(s.doc.features, reopened.features);
    *s.doc_mut() = reopened;
    // As a design saved before it: pinned at the first placement, the face without a name.
    let f = s.doc_mut().features.iter_mut().find(|f| !f.face_names.is_empty()).unwrap();
    f.face_names = vec![String::new()];
    let solidcraft_doc::FeatureKind::Extrude { extent, .. } = &mut f.kind else { panic!("the extrude") };
    for pin in &mut extent.picked_placements {
        (pin.path, pin.placement) = (Vec::new(), solidcraft_doc::IDENTITY);
    }
    run(&mut s, "timeline.edit", json!({"feature": made["feature"], "set": {"extent.to": face_at(true)}}));
    set_s(&mut s, 29.0);
    reaches(&mut s, 29.0, "after reopening and picking again");
}
