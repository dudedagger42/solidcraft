//! Delete Face: a fillet, a hole and a chamfer taken off, healed from the neighbouring planes.

use serde_json::Value;
use solidcraft_derive::json;

use crate::Session;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    match s.execute(id, &p) {
        Ok(v) => v,
        Err(e) => panic!("{id} {p}: {e}"),
    }
}

fn volume(s: &mut Session, b: &str) -> f64 {
    run(s, "inspect.measure", json!({ "bodies": [b] }))["bodies"][0]["volume_mm3"].as_f64().unwrap_or(0.0)
}

#[test]
fn delete_a_fillet_face() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 40, "width": 30, "height": 20, "body_name": "B"}));
    run(&mut s, "solid.fillet", json!({"edges": [[40, 15, 20]], "radius": 5}));
    assert!(volume(&mut s, "B") < 24000.0 - 1.0);
    // A point on the fillet's surface: 45° round from its axis (35, ·, 15).
    let h = 5.0 * std::f64::consts::FRAC_1_SQRT_2;
    let r = run(&mut s, "face.delete", json!({"faces": [[35.0 + h, 15, 15.0 + h]]}));
    assert!(r["feature"].is_u64(), "{r}");
    assert!((volume(&mut s, "B") - 24000.0).abs() < 1e-3 * 24000.0, "{}", volume(&mut s, "B"));
    // Undo-able as a timeline feature, and named after its kind.
    let f = s.doc.features.last().unwrap();
    assert_eq!(f.kind.type_name(), "DeleteFaceFeature");
}

/// A through hole picked in the Delete selection: both halves of its wall go, and the plate
/// closes up.
#[test]
fn delete_a_hole_through_the_selection() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 50, "width": 30, "height": 10, "body_name": "Plate"}));
    run(&mut s, "solid.cylinder", json!({"base": [25, 15, -1], "radius": 4, "height": 12, "body_name": "Drill"}));
    run(&mut s, "solid.combine", json!({"target": "Plate", "tools": ["Drill"], "operation": "cut"}));
    let v = volume(&mut s, "Plate");
    assert!(v < 15000.0 - 100.0, "{v}");
    run(&mut s, "selection.delete", json!({"items": [{"type": "face", "body": "Plate", "index": 0, "point": [29, 15, 5]}]}));
    assert!((volume(&mut s, "Plate") - 15000.0).abs() < 1e-3 * 15000.0, "{}", volume(&mut s, "Plate"));
}

/// A face whose neighbours can't close the gap is refused, and the design is unchanged.
#[test]
fn a_box_face_cannot_be_deleted() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 10, "width": 10, "height": 10, "body_name": "B"}));
    let n = s.doc.features.len();
    let e = s.execute("face.delete", &json!({"faces": [[5, 5, 10]]})).unwrap_err().to_string();
    assert!(e.contains("Delete Face"), "{e}");
    assert_eq!(s.doc.features.len(), n);
}

/// Deleting the round on a cylinder's top edge gives the plain cylinder back: the cylinder's
/// side extends up to the top plane to close the gap (#14938).
#[test]
fn delete_a_round_on_a_cylinder_edge() {
    let mut s = Session::default();
    run(&mut s, "solid.cylinder", json!({"radius": 10, "height": 20, "body_name": "Post"}));
    run(&mut s, "solid.fillet", json!({"edges": [[10, 0, 20]], "radius": 2}));
    let full = std::f64::consts::PI * 10.0 * 10.0 * 20.0;
    assert!(volume(&mut s, "Post") < full - 1.0);
    // A point on the round: 45° round its section circle, centred 8 mm out at height 18.
    let h = 2.0 * std::f64::consts::FRAC_1_SQRT_2;
    let r = run(&mut s, "face.delete", json!({"faces": [[8.0 + h, 0, 18.0 + h]]}));
    assert!(r["feature"].is_u64(), "{r}");
    assert!((volume(&mut s, "Post") - full).abs() < 1e-3 * full, "{} vs {full}", volume(&mut s, "Post"));
}

/// A deleted face whose stored name no longer finds a face (a design saved by an older version
/// names merged faces differently) is still deleted by the point it was picked at (#14206).
#[test]
fn a_deleted_face_with_a_stale_name_is_found_by_its_point() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 40, "width": 30, "height": 20, "body_name": "B"}));
    run(&mut s, "solid.fillet", json!({"edges": [[40, 15, 20]], "radius": 5}));
    let h = 5.0 * std::f64::consts::FRAC_1_SQRT_2;
    run(&mut s, "face.delete", json!({"faces": [[35.0 + h, 15, 15.0 + h]]}));
    assert!((volume(&mut s, "B") - 24000.0).abs() < 1e-3 * 24000.0);
    let id = s.doc.features.last().map(|f| f.id).unwrap_or_default();
    s.doc_mut().feature_mut(id).unwrap().face_names = vec!["F99:side:l9".to_string()];
    s.refresh();
    assert!((volume(&mut s, "B") - 24000.0).abs() < 1e-3 * 24000.0, "{}", volume(&mut s, "B"));
}

/// With a stale name, the point must hold exactly one face of the feature's body: on an edge two
/// faces hold it, and in the air none does, so nothing is deleted and the face is to be picked again.
#[test]
fn a_stale_name_deletes_nothing_when_the_point_holds_no_face_or_several() {
    for point in [[35.0, 15.0, 20.0], [20.0, 15.0, 60.0]] {
        let mut s = Session::default();
        run(&mut s, "solid.box", json!({"length": 40, "width": 30, "height": 20, "body_name": "B"}));
        run(&mut s, "solid.fillet", json!({"edges": [[40, 15, 20]], "radius": 5}));
        let h = 5.0 * std::f64::consts::FRAC_1_SQRT_2;
        run(&mut s, "face.delete", json!({"faces": [[35.0 + h, 15, 15.0 + h]]}));
        let id = s.doc.features.last().map(|f| f.id).unwrap_or_default();
        let f = s.doc_mut().feature_mut(id).unwrap();
        f.face_names = vec!["F99:side:l9".to_string()];
        for (p, q) in f.kind.face_points_mut().into_iter().zip([point]) {
            *p = solidcore_record::Vec3::new(q[0], q[1], q[2]);
        }
        s.refresh();
        assert!(volume(&mut s, "B") < 24000.0 - 1.0, "{point:?}: the fillet stays");
    }
}

/// PROBE (not for merge): the primitive cases of the 11-30 Delete Face checklist, run through
/// the commands as the app does. Collects every case's outcome and fails listing them.
#[test]
fn probe_gabe_checklist_cases() {
    use std::f64::consts::{FRAC_1_SQRT_2, PI};
    let mut out: Vec<String> = Vec::new();
    let mut try_case = |name: &str, build: &dyn Fn(&mut Session) -> Result<(), String>, body: &str, pick: Value, want: Option<f64>| {
        let mut s = Session::default();
        if let Err(e) = build(&mut s) {
            out.push(format!("{name}: BUILD FAILED {e}"));
            return;
        }
        let before = volume(&mut s, body);
        match s.execute("face.delete", &json!({"faces": pick, "body": body})) {
            Err(e) => out.push(format!("{name}: REFUSED before={before:.4}: {e}")),
            Ok(_) => {
                let after = volume(&mut s, body);
                let ok = want.is_none_or(|w| (after - w).abs() < 1e-3 * w);
                out.push(format!("{name}: {} before={before:.6} after={after:.6} want={want:?}", if ok { "OK" } else { "WRONG VOLUME" }));
            }
        }
    };
    let ex = |s: &mut Session, id: &str, p: Value| s.execute(id, &p).map(|_| ()).map_err(|e| format!("{id}: {e}"));
    let plate_hole = |r: f64| {
        move |s: &mut Session| -> Result<(), String> {
            ex(s, "solid.box", json!({"length": 160, "width": 100, "height": 10, "body_name": "P"}))?;
            ex(s, "solid.cylinder", json!({"base": [80, 50, -1], "radius": r, "height": 12, "body_name": "D"}))?;
            ex(s, "solid.combine", json!({"target": "P", "tools": ["D"], "operation": "cut"}))
        }
    };
    let holed = |r: f64| 160.0 * 100.0 * 10.0 - PI * r * r * 10.0;
    // 2: r10 hole, top edge chamfer 1, delete the chamfer.
    let b2 = plate_hole(10.0);
    try_case("2 r10 hole chamfer", &|s| { b2(s)?; ex(s, "solid.chamfer", json!({"edges": [[90, 50, 10]], "distance": 1})) }, "P", json!([[90.5, 50, 9.5]]), Some(holed(10.0)));
    // 3: r10 hole, top edge fillet r1.
    try_case("3 r10 hole fillet", &|s| { b2(s)?; ex(s, "solid.fillet", json!({"edges": [[90, 50, 10]], "radius": 1})) }, "P", json!([[80.0 + 11.0 - FRAC_1_SQRT_2, 50, 9.0 + FRAC_1_SQRT_2]]), Some(holed(10.0)));
    // 4: r4 hole, chamfer 1.
    let b4 = plate_hole(4.0);
    try_case("4 r4 hole chamfer", &|s| { b4(s)?; ex(s, "solid.chamfer", json!({"edges": [[84, 50, 10]], "distance": 1})) }, "P", json!([[84.5, 50, 9.5]]), Some(holed(4.0)));
    // 6: pocket 18 x 12 x 5, four rim edges chamfered 1, delete one chamfer face.
    let pocket = |s: &mut Session| -> Result<(), String> {
        ex(s, "solid.box", json!({"length": 160, "width": 100, "height": 10, "body_name": "P"}))?;
        ex(s, "solid.box", json!({"corner": [71, 44, 5], "length": 18, "width": 12, "height": 6, "body_name": "K"}))?;
        ex(s, "solid.combine", json!({"target": "P", "tools": ["K"], "operation": "cut"}))?;
        ex(s, "solid.chamfer", json!({"edges": [[80, 44, 10], [80, 56, 10], [71, 50, 10], [89, 50, 10]], "distance": 1}))
    };
    try_case("6 pocket rim chamfer, one face", &pocket, "P", json!([[80, 43.5, 9.5]]), None);
    // 7: box 20 x 20 x 10 on top, four top edges chamfered 1, delete one chamfer face.
    let boss = |all: bool| {
        move |s: &mut Session| -> Result<(), String> {
            ex(s, "solid.box", json!({"length": 160, "width": 100, "height": 10, "body_name": "P"}))?;
            ex(s, "solid.box", json!({"corner": [70, 40, 10], "length": 20, "width": 20, "height": 10, "body_name": "Q"}))?;
            ex(s, "solid.combine", json!({"target": "P", "tools": ["Q"], "operation": "join"}))?;
            let edges = if all { json!([[80, 40, 20], [80, 60, 20], [70, 50, 20], [90, 50, 20]]) } else { json!([[80, 40, 20]]) };
            ex(s, "solid.chamfer", json!({"edges": edges, "distance": 1}))
        }
    };
    let b7 = boss(true);
    try_case("7 boss four top chamfers, one face", &b7, "P", json!([[80, 40.5, 19.5]]), None);
    let b8 = boss(false);
    try_case("8 boss one top chamfer", &b8, "P", json!([[80, 40.5, 19.5]]), Some(160.0 * 100.0 * 10.0 + 4000.0));
    // 10: plate with a r2.5 pin along Y half sunk at z 10, r1 hole down through the pin's top.
    for (label, x) in [("10a pin on plate, centred hole", 80.0), ("10b pin on plate, off-centre hole", 80.8)] {
        let b = move |s: &mut Session| -> Result<(), String> {
            ex(s, "solid.box", json!({"length": 160, "width": 100, "height": 10, "body_name": "P"}))?;
            ex(s, "solid.cylinder", json!({"base": [80, 30, 10], "axis": [0, 1, 0], "radius": 2.5, "height": 40, "body_name": "N"}))?;
            ex(s, "solid.combine", json!({"target": "P", "tools": ["N"], "operation": "join"}))?;
            ex(s, "solid.cylinder", json!({"base": [x, 50, 10], "radius": 1, "height": 4, "body_name": "D"}))?;
            ex(s, "solid.combine", json!({"target": "P", "tools": ["D"], "operation": "cut"}))
        };
        try_case(label, &b, "P", json!([[x + 1.0, 50, 11.0]]), Some(160000.0 + PI * 2.5 * 2.5 * 40.0 / 2.0));
    }
    // 11: a lone r2.5 pin with a r1 hole through it.
    for (label, x) in [("11a lone pin, centred hole", 0.0), ("11b lone pin, off-centre hole", 0.8)] {
        let b = move |s: &mut Session| -> Result<(), String> {
            ex(s, "solid.cylinder", json!({"base": [0, 0, 0], "axis": [0, 1, 0], "radius": 2.5, "height": 20, "body_name": "N"}))?;
            ex(s, "solid.cylinder", json!({"base": [x, 10, -3], "radius": 1, "height": 6, "body_name": "D"}))?;
            ex(s, "solid.combine", json!({"target": "N", "tools": ["D"], "operation": "cut"}))
        };
        try_case(label, &b, "N", json!([[x + 1.0, 10, 0.5]]), Some(PI * 2.5 * 2.5 * 20.0));
    }
    // 15 / 16: a plate with a round r10 corner (made by joins), delete the arc face; then a
    // chamfer of 2 on the edge where the arc meets the right side.
    let corner = |s: &mut Session| -> Result<(), String> {
        ex(s, "solid.box", json!({"length": 150, "width": 100, "height": 10, "body_name": "P"}))?;
        ex(s, "solid.box", json!({"length": 160, "width": 90, "height": 10, "body_name": "Q"}))?;
        ex(s, "solid.cylinder", json!({"base": [150, 90, 0], "radius": 10, "height": 10, "body_name": "C"}))?;
        ex(s, "solid.combine", json!({"target": "P", "tools": ["Q", "C"], "operation": "join"}))
    };
    try_case("15 round corner, delete arc", &corner, "P", json!([[150.0 + 10.0 * FRAC_1_SQRT_2, 90.0 + 10.0 * FRAC_1_SQRT_2, 5]]), Some(160000.0));
    try_case("16 chamfer where arc meets side", &|s| { corner(s)?; ex(s, "solid.chamfer", json!({"edges": [[160, 90, 5]], "distance": 2})) }, "P", json!([[159.9, 89.0, 5]]), None);
    // 17: a plain box corner edge chamfered 5.
    try_case("17 box edge chamfer 5", &|s| { ex(s, "solid.box", json!({"length": 40, "width": 30, "height": 20, "body_name": "B"}))?; ex(s, "solid.chamfer", json!({"edges": [[40, 15, 20]], "distance": 5})) }, "B", json!([[37.5, 15, 17.5]]), Some(24000.0));
    // The "your design" cases (1, 5, 9, 12, 13, 14) on Gabe's gabe-tests.sc, read from a local
    // path only (the design stays private): their volumes as replayed on 3a8a6559d39.
    if let Ok(path) = std::env::var("LF20_GABE_SC") {
        let design = |s: &mut Session| ex(s, "doc.open", json!({"path": path.clone()}));
        let cases: [(&str, Value, f64); 6] = [
            ("1 design hole chamfer", json!([[71.41, 43.96, 9.5]]), 152176.81356797335),
            ("5 design pocket rim chamfer", json!([[119, 42.5, 9.5]]), 152154.0171105529),
            ("9 design cross hole wall", json!([[82.42, -10.2, 4]]), 152159.82614159302),
            ("12 design arc corner", json!([[132.84, 98.99, 5]]), 152723.09902320823),
            ("13 design sketched chamfer", json!([[158.76, 80.32, 5]]), 152542.5729420172),
            ("14 design arc and chamfer", json!([[132.84, 98.99, 5], [158.76, 80.32, 5]]), 154081.21497468432),
        ];
        for (label, pick, want) in cases {
            try_case(label, &design, "Base Plate", pick, Some(want));
        }
    } else {
        out.push("design cases skipped: LF20_GABE_SC unset".into());
    }
    panic!("PROBE\n{}", out.join("\n"));
}
