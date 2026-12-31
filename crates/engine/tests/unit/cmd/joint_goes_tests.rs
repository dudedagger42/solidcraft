//! A joint that goes moves nothing: every part stays where the joint left it, after a Capture
//! Position too (#43507).
use serde_json::Value;
use solidcraft_derive::json;

use crate::Session;

fn run(s: &mut Session, command: &str, p: Value) -> Value {
    s.execute(command, &p).unwrap_or_else(|e| panic!("{command} {p}: {e}"))
}

/// A component holding a 20 mm box at `corner`, in the component that is active: (component, occurrence).
fn boxed(s: &mut Session, name: &str, parent: Value, corner: [f64; 3]) -> (u64, u64) {
    let c = run(s, "component.create", json!({"name": name, "parent": parent, "activate": true}));
    run(s, "solid.box", json!({"length": 20, "width": 20, "height": 20, "corner": corner, "body_name": name}));
    run(s, "component.activate", json!({"component": "root"}));
    (c["component"].as_u64().unwrap(), c["occurrence"].as_u64().unwrap())
}

/// Base, grounded, and beside it the assembly Kit of two boxes, Near and Far, with one slot cut from
/// Base into Near before anything moves. `held`: Kit's parts are one rigid group, as an imported
/// assembly's are. Kit's occurrence and Near's.
fn base_and_kit(held: bool) -> (Session, u64, u64) {
    let mut s = crate::session();
    boxed(&mut s, "Base", json!("root"), [0.0, 0.0, 0.0]);
    let kit = run(&mut s, "component.create", json!({"name": "Kit", "parent": "root"}));
    let (component, occurrence) = (kit["component"].as_u64().unwrap(), kit["occurrence"].as_u64().unwrap());
    let (_, near) = boxed(&mut s, "Near", json!(component), [30.0, 0.0, 0.0]);
    let (_, far) = boxed(&mut s, "Far", json!(component), [60.0, 0.0, 0.0]);
    if held {
        let doc = std::sync::Arc::make_mut(&mut s.doc);
        let id = doc.allocate_id().unwrap();
        doc.assembly.rigid_groups.push(solidcraft_doc::joints::RigidGroup { id, name: "Kit".into(), component, members: vec![near, far] });
    }
    for (command, params) in [
        ("component.activate", json!({"component": "Base"})),
        ("sketch.create", json!({"plane": {"x_dir": [1, 0, 0], "y_dir": [0, 1, 0], "origin": [0, 0, 20]}, "name": "CutSketch"})),
        ("sketch.rectangle.two_point", json!({"p0": [5, 5], "p1": [45, 15]})),
        ("sketch.finish", json!({})),
        ("solid.extrude", json!({"sketch": "CutSketch", "distance": 5, "direction": "negative", "operation": "cut", "targets": ["Base", "Near"]})),
        ("component.activate", json!({"component": "root"})),
    ] {
        run(&mut s, command, params);
    }
    (s, occurrence, near)
}

/// A hinge at a fixed point of Base that holds `b`.
fn hinge(s: &mut Session, b: Value) {
    let at = json!({"occurrence": "Base:1", "point": [25, 10, 4], "z": [0, 0, 1]});
    run(s, "joint.as_built", json!({"type": "revolute", "name": "Hinge", "a": "Base:1", "b": b, "at": at}));
}

fn drive(s: &mut Session, degrees: f64) {
    run(s, "joint.drive", json!({"joint": "Hinge", "value": degrees}));
}

/// Each occurrence's name and placement in its parent.
fn places(s: &Session) -> Vec<(String, solidcraft_doc::Mat)> {
    s.doc.occurrences.iter().map(|o| (o.name.clone(), o.transform)).collect()
}

fn assert_stays(before: &[(String, solidcraft_doc::Mat)], s: &Session, what: &str) {
    let after = places(s);
    assert_eq!(before.len(), after.len(), "{what}");
    for ((name, was), (_, now)) in before.iter().zip(&after) {
        assert!(!solidcraft_doc::joints::placement_moved(was, now), "{what}: {name} was at {was:?} and is at {now:?}");
    }
}

fn reopened(s: &Session) -> Session {
    Session::new(solidcraft_doc::Document::from_json(&s.doc.to_json()).unwrap())
}

/// The ways to take the hinge away, each on the design that `made` makes: nothing moves, the design
/// opens again the same, and one Undo brings the hinge back.
fn assert_the_hinge_goes_and_nothing_moves(what: &str, made: impl Fn() -> Session) {
    let mut failed = Vec::new();
    for way in ["joint.delete", "joint.edit", "selection.delete"] {
        let mut s = made();
        let params = match way {
            "joint.edit" => json!({"joint": "Hinge", "suppressed": true}),
            "selection.delete" => json!({"joints": [s.doc.assembly.joints.iter().find(|j| j.name == "Hinge").unwrap().id]}),
            _ => json!({"joint": "Hinge"}),
        };
        let before = places(&s);
        let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run(&mut s, way, params);
            assert_stays(&before, &s, "at once");
            assert_stays(&before, &reopened(&s), "opened again");
            run(&mut s, "edit.undo", json!({}));
            assert_stays(&before, &s, "after Undo");
            assert!(s.doc.assembly.joints.iter().any(|j| j.name == "Hinge" && !j.suppressed), "one Undo brings the hinge back");
        }));
        if let Err(why) = checked {
            failed.push(format!("{way}: {}", why.downcast_ref::<String>().map_or("?", String::as_str)));
        }
    }
    assert!(failed.is_empty(), "{what}:\n{}", failed.join("\n"));
}

/// The hinge is on a part of a rigid group, so it turns the whole assembly.
#[test]
fn a_hinge_on_a_part_of_a_rigid_group_goes_and_the_assembly_stays() {
    assert_the_hinge_goes_and_nothing_moves("rigid group", || {
        let (mut s, kit, near) = base_and_kit(true);
        let start = places(&s);
        hinge(&mut s, json!(near));
        drive(&mut s, 90.0);
        run(&mut s, "component.capture_position", json!({}));
        drive(&mut s, 120.0);
        let at = |places: &[(String, solidcraft_doc::Mat)], id: u64| places[s.doc.occurrences.iter().position(|o| o.id == id).unwrap()].1;
        let now = places(&s);
        assert!(solidcraft_doc::joints::placement_moved(&at(&start, kit), &at(&now, kit)), "the hinge turned the assembly");
        assert!(!solidcraft_doc::joints::placement_moved(&at(&start, near), &at(&now, near)), "Near keeps its place in it");
        s
    });
}

/// The same assembly turned on by a parameter since its capture, not by a drive.
#[test]
fn a_rigid_group_that_a_parameter_turned_on_stays_when_the_hinge_goes() {
    assert_the_hinge_goes_and_nothing_moves("rigid group and parameter", || {
        let (mut s, _, near) = base_and_kit(true);
        hinge(&mut s, json!(near));
        run(&mut s, "parameters.add", json!({"name": "ang", "expression": "90 deg"}));
        let id = s.doc.assembly.joints[0].id;
        run(&mut s, "component.capture_position", json!({"joints": [{"joint": id, "values": [0], "exprs": ["ang"]}]}));
        let captured = places(&s);
        run(&mut s, "parameters.change", json!({"name": "ang", "expression": "60 deg"}));
        assert!(captured.iter().zip(places(&s)).any(|(was, now)| solidcraft_doc::joints::placement_moved(&was.1, &now.1)), "it turned on");
        s
    });
}

/// The hinge is on a part inside a sub-assembly that nothing holds together: only that part turns.
#[test]
fn a_hinge_on_a_part_inside_an_assembly_goes_and_the_part_stays() {
    assert_the_hinge_goes_and_nothing_moves("nested part", || {
        let (mut s, _, near) = base_and_kit(false);
        hinge(&mut s, json!(near));
        drive(&mut s, 90.0);
        run(&mut s, "component.capture_position", json!({}));
        drive(&mut s, 120.0);
        s
    });
}

/// The hinge is on a part of the second copy of an assembly, so it turns that copy.
#[test]
fn a_hinge_on_a_part_of_a_second_copy_goes_and_the_copy_stays() {
    assert_the_hinge_goes_and_nothing_moves("second copy", || {
        let (mut s, kit, near) = base_and_kit(true);
        let copy = run(&mut s, "occurrence.copy", json!({"occurrence": kit, "translate": [0, 60, 0]}))["occurrence"].as_u64().unwrap();
        let a = json!({"occurrence": "Base:1", "point": [25, 70, 4], "z": [0, 0, 1]});
        let b = json!({"path": [copy, near], "point": [25, 70, 4], "z": [0, 0, 1]});
        run(&mut s, "joint.create", json!({"type": "revolute", "name": "Hinge", "a": a, "b": b, "flip": true}));
        let start = places(&s);
        drive(&mut s, 90.0);
        run(&mut s, "component.capture_position", json!({}));
        drive(&mut s, 120.0);
        let turned = |id: u64| {
            let at = s.doc.occurrences.iter().position(|o| o.id == id).unwrap();
            solidcraft_doc::joints::placement_moved(&start[at].1, &places(&s)[at].1)
        };
        assert!(turned(copy) && !turned(kit), "the hinge turns the copy alone");
        s
    });
}

/// The only step that moves the assembly is suppressed, and the hinge has carried it on since.
#[test]
fn a_part_whose_capture_is_suppressed_stays_when_the_hinge_goes() {
    for held in [true, false] {
        assert_the_hinge_goes_and_nothing_moves(&format!("suppressed step, held {held}"), || {
            let (mut s, _, near) = base_and_kit(held);
            hinge(&mut s, json!(near));
            drive(&mut s, 90.0);
            run(&mut s, "component.capture_position", json!({}));
            let step = s.doc.features.last().unwrap().id;
            run(&mut s, "timeline.suppress", json!({"feature": step, "suppressed": true}));
            run(&mut s, "joint.edit", json!({"joint": "Hinge", "offset": 10}));
            s
        });
    }
}

/// Unlock Contents takes the rigid group away and leaves the hinge: the hinge then holds Near alone,
/// and the assembly it had turned stays, Far with it.
#[test]
fn an_assembly_stays_when_its_contents_are_unlocked() {
    let (mut s, _, near) = base_and_kit(true);
    hinge(&mut s, json!(near));
    drive(&mut s, 90.0);
    run(&mut s, "component.capture_position", json!({}));
    drive(&mut s, 120.0);
    let before = places(&s);
    run(&mut s, "component.unlock", json!({"component": "Kit"}));
    assert!(s.doc.assembly.rigid_groups.is_empty());
    assert_stays(&before, &s, "at once");
    assert_stays(&before, &reopened(&s), "opened again");
    run(&mut s, "edit.undo", json!({}));
    assert_stays(&before, &s, "after Undo");
    assert_eq!(s.doc.assembly.rigid_groups.len(), 1, "one Undo locks it again");
}

/// A slot cut across A and B after B was moved into place, and before the hinge was made, stays in B
/// when the hinge goes: 15 x 10 x 5 mm out of B's 8,000 mm³.
#[test]
fn a_cut_between_a_parts_older_move_and_its_joint_stays_when_the_joint_goes() {
    let mut failed = Vec::new();
    for captured in [false, true] {
        let mut s = crate::session();
        boxed(&mut s, "A", json!("root"), [0.0, 0.0, 0.0]);
        boxed(&mut s, "B", json!("root"), [25.0, 0.0, 0.0]);
        for (command, params) in [
            ("assemble.begin", json!({})),
            ("occurrence.drag", json!({"occurrence": "B:1", "at": [35, 10, 20], "point": [40, 10, 20]})),
            ("assemble.finish", json!({})),
            ("component.activate", json!({"component": "A"})),
            ("sketch.create", json!({"plane": {"x_dir": [1, 0, 0], "y_dir": [0, 1, 0], "origin": [0, 0, 20]}, "name": "CutSketch"})),
            ("sketch.rectangle.two_point", json!({"p0": [5, 5], "p1": [45, 15]})),
            ("sketch.finish", json!({})),
            ("solid.extrude", json!({"sketch": "CutSketch", "distance": 5, "direction": "negative", "operation": "cut", "targets": ["A", "B"]})),
            ("solid.cylinder", json!({"base": [25, 10, 0], "radius": 2, "height": 4, "axis": [0, 0, 1], "body_name": "Pin", "operation": "new"})),
            ("component.activate", json!({"component": "root"})),
        ] {
            run(&mut s, command, params);
        }
        let volume = |s: &mut Session| run(s, "inspect.measure", json!({"bodies": ["B"]}))["bodies"][0]["volume_mm3"].as_f64().unwrap();
        assert!((volume(&mut s) - 7250.0).abs() < 1e-6, "the slot is in B: {}", volume(&mut s));
        let at = json!({"occurrence": "A:1", "circle": [25, 10, 4]});
        run(&mut s, "joint.as_built", json!({"type": "revolute", "name": "Hinge", "a": "A:1", "b": "B:1", "at": at}));
        drive(&mut s, 90.0);
        if captured {
            run(&mut s, "component.capture_position", json!({}));
        }
        let before = volume(&mut s);
        run(&mut s, "joint.delete", json!({"joint": "Hinge"}));
        let after = volume(&mut s);
        if (before - 7250.0).abs() > 1e-6 || (after - 7250.0).abs() > 1e-6 {
            failed.push(format!("captured {captured}: B had {before} and has {after} mm³"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The assembly was turned on by a parameter since its capture; Unlock Contents moves nothing.
#[test]
fn an_assembly_that_a_parameter_turned_on_stays_when_its_contents_are_unlocked() {
    let (mut s, _, near) = base_and_kit(true);
    hinge(&mut s, json!(near));
    run(&mut s, "parameters.add", json!({"name": "ang", "expression": "90 deg"}));
    let id = s.doc.assembly.joints[0].id;
    run(&mut s, "component.capture_position", json!({"joints": [{"joint": id, "values": [0], "exprs": ["ang"]}]}));
    run(&mut s, "parameters.change", json!({"name": "ang", "expression": "60 deg"}));
    let before = places(&s);
    run(&mut s, "component.unlock", json!({"component": "Kit"}));
    assert_stays(&before, &s, "at once");
}

/// Nor does the next command after Unlock Contents that adds to the timeline.
#[test]
fn an_unlocked_assembly_stays_when_another_component_is_made() {
    let (mut s, _, near) = base_and_kit(true);
    hinge(&mut s, json!(near));
    drive(&mut s, 90.0);
    run(&mut s, "component.capture_position", json!({}));
    drive(&mut s, 120.0);
    let before = places(&s);
    run(&mut s, "component.unlock", json!({"component": "Kit"}));
    boxed(&mut s, "New", json!("root"), [200.0, 0.0, 0.0]);
    let after = places(&s);
    for (name, was) in &before {
        let now = after.iter().find(|(n, _)| n == name).unwrap().1;
        assert!(!solidcraft_doc::joints::placement_moved(was, &now), "{name} was at {was:?} and is at {now:?}");
    }
}

/// The hinge goes in one command with a Capture Position step that moves another part: the hinge's part
/// stays, and the step's part goes back.
#[test]
fn a_part_stays_when_its_joint_goes_with_another_parts_step() {
    let mut failed = Vec::new();
    for way in ["selection", "folder deleted", "folder suppressed"] {
        let (mut s, _, near) = base_and_kit(false);
        boxed(&mut s, "Other", json!("root"), [200.0, 0.0, 0.0]);
        hinge(&mut s, json!(near));
        drive(&mut s, 90.0);
        run(&mut s, "component.capture_position", json!({}));
        boxed(&mut s, "Last", json!("root"), [300.0, 0.0, 0.0]);
        let place = |s: &Session, name: &str| s.doc.occurrences.iter().find(|o| o.name == name).unwrap().transform;
        let start = place(&s, "Other:1");
        run(&mut s, "occurrence.move", json!({"occurrence": "Other:1", "translate": [0, 50, 0], "capture": false}));
        run(&mut s, "component.capture_position", json!({}));
        let last = s.doc.features.last().unwrap();
        assert!(matches!(last.kind, solidcraft_doc::FeatureKind::CapturePosition { .. }), "the move made a step of its own");
        let step = last.id;
        drive(&mut s, 120.0);
        let (before, joint) = (place(&s, "Near:1"), s.doc.assembly.joints[0].id);
        if way == "selection" {
            run(&mut s, "selection.delete", json!({"joints": [joint], "items": [{"type": "feature", "id": step}]}));
        } else {
            let folder = run(&mut s, "timeline.group", json!({"name": "Both", "features": [step], "joints": [joint]}))["group"].clone();
            let command = if way == "folder deleted" { "timeline.delete" } else { "timeline.suppress" };
            run(&mut s, command, json!({"groups": [folder]}));
        }
        assert!(s.doc.assembly.joints.iter().all(|j| j.suppressed) && s.doc.feature(step).is_none_or(|f| f.suppressed), "{way}: both go");
        for (when, s) in [("at once", &s), ("opened again", &reopened(&s))] {
            for (name, wanted) in [("Near:1", &before), ("Other:1", &start)] {
                let is = place(s, name);
                if solidcraft_doc::joints::placement_moved(wanted, &is) {
                    failed.push(format!("{way}, {when}: {name} was at {wanted:?} and is at {is:?}"));
                }
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Plate, turned by the hinge, and Stem welded to it: when the weld goes, Stem stays where the plate
/// has carried it since the capture, by a drive or by a parameter.
#[test]
fn a_welded_part_stays_when_its_weld_goes() {
    let mut failed = Vec::new();
    for (way, by) in [("weld.delete", "drive"), ("weld.suppress", "drive"), ("weld.delete", "parameter"), ("weld.suppress", "parameter")] {
        let mut s = crate::session();
        boxed(&mut s, "Base", json!("root"), [0.0, 0.0, 0.0]);
        for (name, size, corner) in [("Plate", [100, 60, 8], [30, -30, 0]), ("Stem", [100, 8, 40], [30, -4, 8])] {
            run(&mut s, "component.create", json!({"name": name, "parent": "root", "activate": true, "grounded": false}));
            let [length, width, height] = size;
            run(&mut s, "solid.box", json!({"length": length, "width": width, "height": height, "corner": corner, "body_name": name}));
            run(&mut s, "component.activate", json!({"component": "root"}));
        }
        let world = s.world_state().unwrap();
        let face = |name: &str, n: [f64; 3], p: [f64; 3]| {
            let body = &world.body(name).unwrap().body;
            let level = |f: usize| body.face_square_level(f, n.into(), p.into()).unwrap();
            let index = (0..body.face_count()).find(|&f| level(f).is_some_and(|l| l.level.abs() < 1e-9)).unwrap();
            json!({"face": p, "body": name, "index": index})
        };
        let line = [face("Plate", [0.0, 0.0, 1.0], [80.0, -20.0, 8.0]), face("Stem", [0.0, -1.0, 0.0], [80.0, -4.0, 28.0])];
        run(&mut s, "weld.create", json!({"weld_type": "fillet", "size": {"a": 4}, "picks": {"line": line}}));
        hinge(&mut s, json!("Plate:1"));
        let place = |s: &Session| s.doc.occurrences.iter().find(|o| o.name == "Stem:1").unwrap().transform;
        let start = place(&s);
        if by == "drive" {
            drive(&mut s, 90.0);
            run(&mut s, "component.capture_position", json!({}));
        } else {
            run(&mut s, "parameters.add", json!({"name": "turn", "expression": "90 deg"}));
            let id = s.doc.assembly.joints[0].id;
            run(&mut s, "component.capture_position", json!({"joints": [{"joint": id, "values": [0], "exprs": ["turn"]}]}));
        }
        let captured = place(&s);
        assert!(solidcraft_doc::joints::placement_moved(&start, &captured), "{by}: the weld carries Stem");
        if by == "drive" {
            drive(&mut s, 120.0);
        } else {
            run(&mut s, "parameters.change", json!({"name": "turn", "expression": "120 deg"}));
        }
        let before = places(&s);
        assert!(solidcraft_doc::joints::placement_moved(&captured, &place(&s)), "{by}: and carries it on");
        let weld = s.doc.welds[0].id;
        let params = if way == "weld.delete" { json!({"id": weld}) } else { json!({"ids": [weld], "suppressed": true}) };
        run(&mut s, way, params);
        let mut check = |s: &Session, when: &str| {
            for ((name, was), (_, now)) in before.iter().zip(places(s)) {
                if solidcraft_doc::joints::placement_moved(was, &now) {
                    failed.push(format!("{way}, {by}, {when}: {name} was at {was:?} and is at {now:?}"));
                }
            }
        };
        check(&s, "at once");
        check(&reopened(&s), "opened again");
        run(&mut s, "edit.undo", json!({}));
        check(&s, "after Undo");
        assert!(s.doc.welds.iter().any(|w| !w.suppressed), "one Undo brings the weld back");
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// B was moved by `len` before the hinge took it, and a parameter has turned it on since: when the
/// hinge goes, B stays, and still follows `len`.
#[test]
fn a_part_moved_by_a_parameter_still_follows_it_when_its_joint_goes() {
    let mut s = crate::session();
    boxed(&mut s, "Base", json!("root"), [0.0, 0.0, 0.0]);
    let (_, b) = boxed(&mut s, "B", json!("root"), [30.0, 0.0, 0.0]);
    run(&mut s, "parameters.add", json!({"name": "len", "expression": "50 mm"}));
    run(&mut s, "component.capture_position", json!({"moves": [{"occurrence": b, "translate": [0, 0, "len"]}]}));
    let step = s.doc.features.last().unwrap().id;
    let height = |s: &Session| s.doc.occurrences.iter().find(|o| o.id == b).unwrap().transform[3][2];
    assert!((height(&s) - 50.0).abs() < 1e-6, "B is moved by len: {}", height(&s));
    hinge(&mut s, json!(b));
    run(&mut s, "parameters.add", json!({"name": "turn", "expression": "0 deg"}));
    let id = s.doc.assembly.joints[0].id;
    run(&mut s, "component.capture_position", json!({"joints": [{"joint": id, "values": [0], "exprs": ["turn"]}]}));
    run(&mut s, "parameters.change", json!({"name": "turn", "expression": "60 deg"}));
    let before = places(&s);
    run(&mut s, "joint.delete", json!({"joint": "Hinge"}));
    assert_stays(&before, &s, "at once");
    assert_stays(&before, &reopened(&s), "opened again");
    let Some(solidcraft_doc::FeatureKind::CapturePosition { moves, .. }) = s.doc.feature(step).map(|f| &f.kind) else { panic!("the step is there") };
    assert!(moves.iter().any(|m| m.translate.iter().any(|e| e.contains("len"))), "the move by len is kept: {moves:?}");
    run(&mut s, "parameters.change", json!({"name": "len", "expression": "70 mm"}));
    assert!((height(&s) - 70.0).abs() < 1e-6, "B follows len: {}", height(&s));
}

/// What a joint drive in Assemble mode, and deleting the joint after it, cost with many parts standing by.
#[test]
#[ignore = "manual measurement"]
fn time_a_drive_and_a_delete() {
    for parts in [100_u64, 1_000, 3_000] {
        let mut s = crate::session();
        boxed(&mut s, "Base", json!("root"), [0.0, 0.0, 0.0]);
        let (_, b) = boxed(&mut s, "B", json!("root"), [30.0, 0.0, 0.0]);
        let (_, one) = boxed(&mut s, "Part", json!("root"), [0.0, 60.0, 0.0]);
        let doc = std::sync::Arc::make_mut(&mut s.doc);
        let first = doc.occurrences.iter().find(|o| o.id == one).unwrap().clone();
        for k in 1..parts {
            let mut o = first.clone();
            o.id = doc.allocate_id().unwrap();
            o.name = format!("Part:{}", k + 1);
            o.transform = solidcraft_doc::rigid(cad_values::Vec3::Y * (30.0 * k as f64), cad_values::Vec3::ZERO, cad_values::Vec3::Z, 0.0);
            doc.occurrences.push(o);
        }
        hinge(&mut s, json!(b));
        run(&mut s, "assemble.begin", json!({}));
        let ms = |s: &mut Session, command: &str, p: Value| {
            let start = std::time::Instant::now();
            run(s, command, p);
            start.elapsed().as_secs_f64() * 1e3
        };
        drive(&mut s, 5.0);
        let mut drives: Vec<f64> =
            (1..=11).map(|k| ms(&mut s, "joint.drive", json!({"joint": "Hinge", "value": 5.0 + 3.0 * f64::from(k)}))).collect();
        drives.sort_by(f64::total_cmp);
        run(&mut s, "assemble.finish", json!({}));
        let mut deletes = Vec::new();
        for _ in 0..5 {
            deletes.push(ms(&mut s, "joint.delete", json!({"joint": "Hinge"})));
            run(&mut s, "edit.undo", json!({}));
        }
        deletes.sort_by(f64::total_cmp);
        println!(
            "TIME parts={parts} drive median={:.1} min={:.1} max={:.1} ms; delete median={:.1} ms",
            drives[5], drives[0], drives[10], deletes[2]
        );
    }
}

/// B was moved by `len`, then driven on its hinge: it still follows `len`, with the drive recorded in
/// Assemble mode, and with the hinge deleted after a drive outside it.
#[test]
fn a_part_moved_by_a_parameter_still_follows_it_after_a_drive() {
    let mut failed = Vec::new();
    for assembling in [true, false] {
        let mut s = crate::session();
        boxed(&mut s, "Base", json!("root"), [0.0, 0.0, 0.0]);
        let (_, b) = boxed(&mut s, "B", json!("root"), [30.0, 0.0, 0.0]);
        run(&mut s, "parameters.add", json!({"name": "len", "expression": "50 mm"}));
        run(&mut s, "component.capture_position", json!({"moves": [{"occurrence": b, "translate": [0, 0, "len"]}]}));
        let height = |s: &Session| s.doc.occurrences.iter().find(|o| o.id == b).unwrap().transform[3][2];
        hinge(&mut s, json!(b));
        if assembling {
            run(&mut s, "assemble.begin", json!({}));
        }
        drive(&mut s, 60.0);
        if assembling {
            run(&mut s, "assemble.finish", json!({}));
        }
        run(&mut s, "joint.delete", json!({"joint": "Hinge"}));
        assert!((height(&s) - 50.0).abs() < 1e-6, "B is at len: {}", height(&s));
        run(&mut s, "parameters.change", json!({"name": "len", "expression": "70 mm"}));
        if (height(&s) - 70.0).abs() > 1e-6 {
            failed.push(format!("assembling {assembling}: len is 70 and B is at {}", height(&s)));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// B hangs on a copy that a pattern of components made: when the pattern goes, and its copies and the
/// hinge with it, B stays where the hinge has carried it since the capture.
#[test]
fn a_part_stays_when_the_pattern_whose_copy_holds_it_goes() {
    let mut failed = Vec::new();
    for way in ["timeline", "selection"] {
        let mut s = crate::session();
        boxed(&mut s, "Base", json!("root"), [0.0, 0.0, 0.0]);
        let (_, post) = boxed(&mut s, "Post", json!("root"), [0.0, 60.0, 0.0]);
        let (_, b) = boxed(&mut s, "B", json!("root"), [30.0, 120.0, 0.0]);
        let made = run(&mut s, "solid.pattern.rectangular", json!({"occurrences": [[post]], "dir1": [0, 1, 0], "count1": 2, "spacing1": 60}));
        let copy =
            s.doc.occurrences.iter().find(|o| o.id != post && o.component == s.doc.occurrences.iter().find(|o| o.id == post).unwrap().component);
        let copy = copy.unwrap_or_else(|| panic!("the pattern made a copy: {made}")).id;
        let pattern = s.doc.features.last().unwrap().id;
        let at = json!({"occurrence": copy, "point": [25, 130, 4], "z": [0, 0, 1]});
        run(&mut s, "joint.as_built", json!({"type": "revolute", "name": "Hinge", "a": copy, "b": b, "at": at}));
        drive(&mut s, 90.0);
        run(&mut s, "component.capture_position", json!({}));
        drive(&mut s, 120.0);
        let place = |s: &Session| s.doc.occurrences.iter().find(|o| o.id == b).unwrap().transform;
        let before = place(&s);
        if way == "timeline" {
            run(&mut s, "timeline.delete", json!({"feature": pattern}));
        } else {
            run(&mut s, "selection.delete", json!({"items": [{"type": "occurrence", "id": post}]}));
        }
        assert!(s.doc.assembly.joints.is_empty(), "{way}: the hinge goes with the copy");
        for (when, now) in [("at once", place(&s)), ("opened again", place(&reopened(&s)))] {
            if solidcraft_doc::joints::placement_moved(&before, &now) {
                failed.push(format!("{way}, {when}: B was at {before:?} and is at {now:?}"));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// B was moved into place, a slot cut across A and B, and a parameter has turned B on its hinge since
/// the hinge was captured: the slot stays in B when the hinge goes.
#[test]
fn a_cut_after_a_parts_older_move_stays_when_a_joint_turned_by_a_parameter_goes() {
    let mut s = crate::session();
    boxed(&mut s, "A", json!("root"), [0.0, 0.0, 0.0]);
    boxed(&mut s, "B", json!("root"), [25.0, 0.0, 0.0]);
    for (command, params) in [
        ("assemble.begin", json!({})),
        ("occurrence.drag", json!({"occurrence": "B:1", "at": [35, 10, 20], "point": [40, 10, 20]})),
        ("assemble.finish", json!({})),
        ("component.activate", json!({"component": "A"})),
        ("sketch.create", json!({"plane": {"x_dir": [1, 0, 0], "y_dir": [0, 1, 0], "origin": [0, 0, 20]}, "name": "CutSketch"})),
        ("sketch.rectangle.two_point", json!({"p0": [5, 5], "p1": [45, 15]})),
        ("sketch.finish", json!({})),
        ("solid.extrude", json!({"sketch": "CutSketch", "distance": 5, "direction": "negative", "operation": "cut", "targets": ["A", "B"]})),
        ("component.activate", json!({"component": "root"})),
        ("parameters.add", json!({"name": "turn", "expression": "0 deg"})),
    ] {
        run(&mut s, command, params);
    }
    let volume = |s: &mut Session| run(s, "inspect.measure", json!({"bodies": ["B"]}))["bodies"][0]["volume_mm3"].as_f64().unwrap();
    let at = json!({"occurrence": "A:1", "point": [25, 10, 4], "z": [0, 0, 1]});
    run(&mut s, "joint.as_built", json!({"type": "revolute", "name": "Hinge", "a": "A:1", "b": "B:1", "at": at}));
    let id = s.doc.assembly.joints[0].id;
    run(&mut s, "component.capture_position", json!({"joints": [{"joint": id, "values": [0], "exprs": ["turn"]}]}));
    run(&mut s, "parameters.change", json!({"name": "turn", "expression": "60 deg"}));
    let before = volume(&mut s);
    run(&mut s, "joint.delete", json!({"joint": "Hinge"}));
    let after = volume(&mut s);
    assert!((before - 7250.0).abs() < 1e-6 && (after - 7250.0).abs() < 1e-6, "B had {before} and has {after} mm³");
}

/// The hinge was captured at 90 degrees; with the timeline rolled back before that it is driven to 30
/// and deleted. Rolled to the end again, B is not turned by both.
#[test]
fn a_joint_deleted_while_rolled_back_does_not_add_its_moves_up() {
    let mut s = crate::session();
    boxed(&mut s, "Base", json!("root"), [0.0, 0.0, 0.0]);
    let (_, b) = boxed(&mut s, "B", json!("root"), [30.0, 0.0, 0.0]);
    hinge(&mut s, json!(b));
    drive(&mut s, 90.0);
    run(&mut s, "component.capture_position", json!({}));
    let last = s.doc.features.len() - 1;
    run(&mut s, "timeline.roll_to", json!({"position": last}));
    drive(&mut s, 30.0);
    run(&mut s, "joint.delete", json!({"joint": "Hinge"}));
    run(&mut s, "timeline.roll_to", json!({}));
    let m = s.doc.occurrences.iter().find(|o| o.id == b).unwrap().transform;
    let angle = m[0][1].atan2(m[0][0]).to_degrees();
    assert!((angle - 30.0).abs() < 1e-6 || (angle - 90.0).abs() < 1e-6, "B is turned by {angle} degrees");
}
