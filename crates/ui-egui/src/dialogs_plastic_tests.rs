use crate::test_support::run_all;
use serde_json::json;

use super::*;
use crate::Services;
use crate::dialogs::{apply_commands, face_sel, face_sel_on, for_feature as edit_dialog};

fn app_with(cmds: &[(&str, Value)]) -> SolveApp {
    let mut s = solidcraft_engine_app::session();
    for (id, p) in cmds {
        s.execute(id, p).unwrap();
    }
    SolveApp::new(s, Services::default())
}

/// A face pick places a boss; optional values left empty take the rule; ribs only with a count;
/// Edit Feature keeps the direction and refills the values.
#[test]
fn boss_from_a_face_pick() {
    let mut app = app_with(&[("solid.box", json!({"length": 60, "width": 60, "height": 3}))]);
    app.session.selection = face_sel(&app.session, Vec3::new(30.0, 30.0, 3.0)).into_iter().collect();
    app.start("plastic.boss");
    let mut d = app.dialog.clone().unwrap();
    assert_eq!(d.primary().map(|p| p.0), Some("Height"));
    let c = apply_commands(&app, &d).unwrap();
    let p = &c[0].1;
    assert_eq!(p["position"], json!([30.0, 30.0, 3.0]));
    assert_eq!(p["hole_diameter"], "3 mm");
    assert!(p.get("draft").is_none() && p.get("ribs").is_none(), "{p}");
    if let Kind::Plastic(Pl::Boss { ribs, .. }) = &mut d.kind {
        *ribs = "4".into();
    }
    let c = apply_commands(&app, &d).unwrap();
    assert_eq!(c[0].1["ribs"], "4");
    run_all(&mut app, c);
    let f = app.session.doc.features.last().unwrap().clone();
    let e = edit_dialog(&app, f.id, None).unwrap();
    assert!(matches!(&e.kind, Kind::Plastic(Pl::Boss { ribs, .. }) if ribs == "4"));
    let c = apply_commands(&app, &e).unwrap();
    assert_eq!(c[0].0, "timeline.redefine");
    assert_eq!(c[0].1["params"]["direction"], json!([0.0, 0.0, 1.0]));
}

/// Edit Feature on a boss whose ribs were given a count but no sizes (as a command or a script
/// leaves them) keeps the boss's own sizes on OK. The dialog showed 1, 3 and 1 mm there, and OK
/// wrote them in: a 10 mm boss's 1.5 mm ribs, 5 mm long and up to its top, became 1 mm thick,
/// 3 mm long and 1 mm below it. A boss with no ribs still offers those sizes for new ribs.
#[test]
fn editing_a_boss_keeps_the_rib_sizes_it_left_to_the_boss() {
    let mut app = app_with(&[
        ("solid.box", json!({"length": 60, "width": 60, "height": 3})),
        ("plastic.boss", json!({"position": [30, 30, 3], "diameter": 10, "height": 12, "hole_diameter": 4, "ribs": 4})),
    ]);
    let volume = |app: &mut SolveApp| app.session.execute("inspect.measure", &json!({})).unwrap()["total"]["volume_mm3"].as_f64().unwrap();
    let before = volume(&mut app);
    let id = app.session.doc.features.last().unwrap().id;
    let e = edit_dialog(&app, id, None).unwrap();
    let c = apply_commands(&app, &e).unwrap();
    let p = &c[0].1["params"];
    assert!(p.get("rib_thickness").is_none() && p.get("rib_length").is_none() && p.get("rib_offset").is_none(), "{p}");
    run_all(&mut app, c);
    assert!((volume(&mut app) - before).abs() < 1e-6, "OK changed the boss: {} mm³ before, {} after", before, volume(&mut app));
    // A boss without ribs, or with a count of 0: adding them in Edit Feature starts from the
    // dialog's sizes.
    for ribs in [json!(null), json!(0)] {
        let app = app_with(&[
            ("solid.box", json!({"length": 60, "width": 60, "height": 3})),
            ("plastic.boss", json!({"position": [30, 30, 3], "diameter": 10, "height": 12, "ribs": ribs})),
        ]);
        let id = app.session.doc.features.last().unwrap().id;
        let e = edit_dialog(&app, id, None).unwrap();
        assert!(
            matches!(&e.kind, Kind::Plastic(Pl::Boss { rib_thickness, rib_length, rib_offset, .. })
            if rib_thickness == "1 mm" && rib_length == "3 mm" && rib_offset == "1 mm"),
            "ribs {ribs}"
        );
    }
}

/// Two bodies touching at the picked point: Edit Feature keeps the feature on the body it is on.
#[test]
fn edit_keeps_the_body_of_a_plastic_feature_where_two_bodies_touch() {
    for tool in ["plastic.boss", "plastic.rest", "plastic.snap_fit"] {
        let mut app = app_with(&[
            ("solid.box", json!({"length": 60, "width": 60, "height": 3, "corner": [0, 0, 3], "body_name": "Lid", "operation": "new_body"})),
            ("solid.box", json!({"length": 60, "width": 60, "height": 3, "body_name": "Base", "operation": "new_body"})),
        ]);
        app.session.selection = face_sel_on(&app.session, Some("Base"), Vec3::new(30.0, 30.0, 3.0)).into_iter().collect();
        app.start(tool);
        let c = apply_commands(&app, app.dialog.as_ref().unwrap()).unwrap();
        assert_eq!(c[0].1["body"], "Base", "{tool}");
        run_all(&mut app, c);
        app.dialog = None;
        let id = app.session.doc.features.last().unwrap().id;
        let e = edit_dialog(&app, id, None).unwrap();
        let c = apply_commands(&app, &e).unwrap();
        assert_eq!(c[0].1["params"]["body"], "Base", "{tool}");
    }
}

/// Paint the same host used when the tool is opened from the application ribbon.
#[test]
fn boss_panel_shows_its_fields_and_shared_actions() {
    let mut app = app_with(&[("solid.box", json!({"length":60,"width":60,"height":3}))]);
    app.session.selection = face_sel(&app.session, Vec3::new(30.0, 30.0, 3.0)).into_iter().collect();
    app.start("plastic.boss");
    let ctx = crate::fonts::test_context();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 900.0));
    let mut textures = Default::default();
    let mut output = None;
    for _ in 0..5 {
        let mut frame = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| crate::dialogs::show(&mut app, ui.ctx()));
        crate::ui_kit::test_textures_update(&mut textures, &frame.textures_delta);
        frame.textures_delta.clear();
        output = Some(frame);
    }
    let frame = output.unwrap();
    let panel = app.viewport.dialog_rect.expect("open desktop panel");
    if let Some(path) = std::env::var_os("SOLIDCRAFT_BOSS_PANEL_EVIDENCE") {
        crate::ui_kit::test_raster(&ctx, frame.shapes.clone(), frame.pixels_per_point, panel.expand(5.0), &textures).save(path).unwrap();
    }
    let labels: Vec<_> = crate::test_support::text_shapes(&frame).map(|shape| shape.galley.text()).collect();
    for label in ["Height", "Cancel", "OK"] {
        assert!(labels.contains(&solidcraft_ui_text::tr_label(label)), "{labels:?}");
    }
}

/// A snap fit's catch points across the face; a groove takes its clearance; rests can be round
/// or rectangular.
#[test]
fn snap_lip_rest() {
    for n in [Vec3::Z, Vec3::X, Vec3::new(0.0, -1.0, 0.0)] {
        let dirs = hook_dirs(n);
        assert_eq!(dirs.len(), 4);
        assert!(dirs.iter().all(|(_, d)| d.dot(n).abs() < 1e-12 && (d.len() - 1.0).abs() < 1e-12));
    }
    let mut app = app_with(&[
        ("solid.box", json!({"length": 80, "width": 50, "height": 30})),
        ("solid.shell", json!({"faces": [[40, 25, 30]], "thickness": 2})),
    ]);
    app.session.selection = face_sel(&app.session, Vec3::new(1.0, 25.0, 30.0)).into_iter().collect();
    app.start("plastic.lip");
    let mut d = app.dialog.clone().unwrap();
    if let Kind::Plastic(Pl::Lip { groove, gap, .. }) = &mut d.kind {
        *groove = true;
        *gap = "0.2 mm".into();
    }
    let c = apply_commands(&app, &d).unwrap();
    assert_eq!(c[0].1["type"], "groove");
    assert_eq!(c[0].1["gap"], "0.2 mm");
    run_all(&mut app, c);
    let mut app = app_with(&[("solid.box", json!({"length": 40, "width": 40, "height": 4}))]);
    app.session.selection = face_sel(&app.session, Vec3::new(20.0, 20.0, 4.0)).into_iter().collect();
    app.start("plastic.snap_fit");
    let c = apply_commands(&app, app.dialog.as_ref().unwrap()).unwrap();
    assert_eq!(c[0].1["hook"], json!([1.0, 0.0, 0.0]));
    run_all(&mut app, c);
    app.dialog = None;
    app.session.selection = face_sel(&app.session, Vec3::new(5.0, 5.0, 4.0)).into_iter().collect();
    app.start("plastic.rest");
    let mut d = app.dialog.clone().unwrap();
    assert!(apply_commands(&app, &d).unwrap()[0].1.get("length").is_none(), "round");
    if let Kind::Plastic(Pl::Rest { round, diameter, width, .. }) = &mut d.kind {
        *diameter = "8 mm".into();
        *width = "17 mm".into();
        *round = false;
    }
    let rectangular = &apply_commands(&app, &d).unwrap()[0].1;
    assert_eq!(rectangular["length"], "15 mm");
    assert_eq!(rectangular["width"], "17 mm");
    if let Kind::Plastic(Pl::Rest { round, .. }) = &mut d.kind {
        *round = true;
    }
    let circular = &apply_commands(&app, &d).unwrap()[0].1;
    assert!(circular.get("length").is_none());
    assert_eq!(circular["width"], "8 mm");
}

#[test]
fn plastic_rule_literal_display_uses_document_units_and_keeps_expressions() {
    let mut doc = solidcraft_engine::doc::Document::default();
    for (units, source, shown) in [
        ("mm", "0.1 in", "2.54 mm"),
        ("mm", "0.14 in", "3.556 mm"),
        ("mm", "0.05 in", "1.27 mm"),
        ("in", "25.4 mm", "1 in"),
        ("in", "25.4", "1 in"),
        ("in", "2 * 1 mm", "2 * 1 mm"),
    ] {
        doc.units = units.into();
        assert_eq!(rule_length_display(&doc, source), shown);
    }
    doc.units = "mm".into();
    let original = "0.1 in";
    let shown = rule_length_display(&doc, original);
    assert_eq!(doc.eval(original, ValueKind::Length).unwrap(), doc.eval(&shown, ValueKind::Length).unwrap());
}

#[test]
fn plastic_rule_literal_display_does_not_round_editable_values() {
    let mut doc = solidcraft_engine::doc::Document::default();
    for unit in ["mm", "in"] {
        doc.units = unit.into();
        for number in ["0.123456789012345", "0.00000000000000000012"] {
            let original = format!("{number} {unit}");
            let shown = rule_length_display(&doc, &original);
            let (digits, suffix) = shown.split_once(' ').unwrap();
            let edited = format!("{digits}0 {suffix}");
            let expected = doc.eval(&original, ValueKind::Length).unwrap();
            assert_eq!(doc.eval(&shown, ValueKind::Length).unwrap(), expected, "{shown}");
            assert_eq!(doc.eval(&edited, ValueKind::Length).unwrap(), expected, "{edited}");
        }
    }
}

/// The rule manager edits a library rule into the design; Assign gives bodies a rule.
#[test]
fn plastic_rules_manage_and_assign() {
    let mut app = app_with(&[("solid.box", json!({"length": 10, "width": 10, "height": 10}))]);
    app.start("plastic.manage_rules");
    let d = app.dialog.clone().unwrap();
    assert!(apply_commands(&app, &d).is_ok());
    app.session.selection = vec![Sel::Body { name: "Body1".into() }];
    app.start("plastic.assign_rule");
    let c = apply_commands(&app, app.dialog.as_ref().unwrap()).unwrap();
    assert_eq!(c[0].1["bodies"], json!(["Body1"]));
    assert_eq!(c[0].1["rule"], "ABS (1.5mm)");
    run_all(&mut app, c);
}

/// Features stored with bare numbers (as the old Plastic Enclosure sample did) edit with their
/// units written out, and re-applying keeps the values (#1936).
#[test]
fn bare_numbers_show_their_units() {
    let mut app = app_with(&[
        ("solid.box", json!({"length": 80, "width": 50, "height": 30})),
        ("solid.shell", json!({"faces": [[40, 25, 30]], "thickness": 2})),
        ("plastic.lip", json!({"face": [1, 25, 30], "width": 1, "height": 2})),
        (
            "plastic.snap_fit",
            json!({"position": [40, 44, 2], "hook": [0, -1, 0], "length": 14, "thickness": 1.5, "width": 6, "catch_depth": 1, "catch_length": 2}),
        ),
        (
            "plastic.boss",
            json!({"position": [10, 10, 2], "diameter": 7, "height": 12, "hole_diameter": 2.5, "draft": 1, "ribs": 4, "rib_thickness": 1, "rib_length": 3, "rib_offset": 1}),
        ),
    ]);
    let ids: Vec<_> = app.session.doc.features.iter().rev().take(3).map(|f| f.id).collect();
    let (boss, snap, lip) = (ids[0], ids[1], ids[2]);
    let d = edit_dialog(&app, lip, None).unwrap();
    let before = apply_commands(&app, &d).unwrap();
    assert!(matches!(&d.kind, Kind::Plastic(Pl::Lip { width, height, .. }) if width == "1 mm" && height == "2 mm"));
    let d = edit_dialog(&app, snap, None).unwrap();
    assert!(matches!(&d.kind, Kind::Plastic(Pl::SnapFit { length, thickness, width, catch_depth, catch_length, .. })
        if length == "14 mm" && thickness == "1.5 mm" && width == "6 mm" && catch_depth == "1 mm" && catch_length == "2 mm"));
    let d = edit_dialog(&app, boss, None).unwrap();
    assert!(matches!(&d.kind, Kind::Plastic(Pl::Boss { diameter, height, hole_diameter, draft, ribs, rib_thickness, rib_length, rib_offset, .. })
        if diameter == "7 mm" && height == "12 mm" && hole_diameter == "2.5 mm" && draft == "1 deg" && ribs == "4"
            && rib_thickness == "1 mm" && rib_length == "3 mm" && rib_offset == "1 mm"));
    let c = apply_commands(&app, &d).unwrap();
    assert_eq!(c[0].1["params"]["diameter"], "7 mm");
    assert_eq!(c[0].1["params"]["draft"], "1 deg");
    assert_eq!(c[0].1["params"]["ribs"], "4");
    // Re-applying the dialog redefines the features in place (no new ones, no errors).
    let count = |app: &SolveApp| app.session.doc.features.len();
    let n = count(&app);
    run_all(&mut app, c);
    run_all(&mut app, before);
    assert_eq!(count(&app), n);
}

/// #1994: the Snap Fit dialog sends Base Height and New Body when set, nothing when not,
/// and Edit Feature refills them.
#[test]
fn snap_fit_base_height_and_new_body_dialog() {
    let mut app = app_with(&[("solid.box", json!({"length": 40, "width": 40, "height": 4}))]);
    app.session.selection = face_sel(&app.session, Vec3::new(20.0, 20.0, 4.0)).into_iter().collect();
    app.start("plastic.snap_fit");
    let mut d = app.dialog.clone().unwrap();
    let p = &apply_commands(&app, &d).unwrap()[0].1;
    assert!(p.get("base_height").is_none() && p.get("new_body").is_none(), "defaults send nothing: {p}");
    if let Kind::Plastic(Pl::SnapFit { base_height, new_body, .. }) = &mut d.kind {
        *base_height = "2 mm".into();
        *new_body = true;
    }
    let c = apply_commands(&app, &d).unwrap();
    assert_eq!(c[0].1["base_height"], "2 mm");
    assert_eq!(c[0].1["new_body"], true);
    run_all(&mut app, c);
    let f = app.session.doc.features.last().unwrap().clone();
    let e = edit_dialog(&app, f.id, None).unwrap();
    assert!(matches!(&e.kind, Kind::Plastic(Pl::SnapFit { base_height, new_body, .. }) if base_height == "2 mm" && *new_body));
}

/// Edit Feature keeps a snap fit's catch direction when it is none of the four the dialog lists
/// (a command or a script may give any direction across the face). OK sent the first listed one
/// instead, so the catch turned from (1, 1, 0) to +X.
#[test]
fn editing_a_snap_fit_keeps_a_catch_direction_the_dialog_does_not_list() {
    let mut app = app_with(&[
        ("solid.box", json!({"length": 40, "width": 40, "height": 4})),
        (
            "plastic.snap_fit",
            json!({"position": [20, 20, 4], "hook": [1, 1, 0], "length": 8, "thickness": 1.5, "width": 4, "catch_depth": 1, "catch_length": 2}),
        ),
    ]);
    let id = app.session.doc.features.last().unwrap().id;
    let e = edit_dialog(&app, id, None).unwrap();
    let c = apply_commands(&app, &e).unwrap();
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let hook: Vec<f64> = c[0].1["params"]["hook"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    assert!(hook.len() == 3 && (hook[0] - h).abs() < 1e-9 && (hook[1] - h).abs() < 1e-9 && hook[2].abs() < 1e-9, "{hook:?}");
    run_all(&mut app, c);
    let FeatureKind::SnapFit { hook, .. } = &app.session.doc.feature(id).unwrap().kind else { panic!("no snap fit") };
    assert!(hook.0.dist(Vec3::new(h, h, 0.0)) < 1e-9, "{:?}", hook.0);
    // A listed direction picked in the dialog still replaces it.
    let mut e = edit_dialog(&app, id, None).unwrap();
    if let Kind::Plastic(Pl::SnapFit { hook, .. }) = &mut e.kind {
        *hook = 2;
    }
    let c = apply_commands(&app, &e).unwrap();
    assert_eq!(c[0].1["params"]["hook"], json!([0.0, 1.0, 0.0]));
}

/// `shown_expr` adds the unit only to a bare number of a length or an angle.
#[test]
fn shown_expr_adds_units_to_bare_numbers() {
    use crate::dialogs::shown_expr;
    assert_eq!(shown_expr("2", ValueKind::Length), "2 mm");
    assert_eq!(shown_expr("-1.5", ValueKind::Length), "-1.5 mm");
    assert_eq!(shown_expr("5", ValueKind::Angle), "5 deg");
    assert_eq!(shown_expr("4", ValueKind::Unitless), "4");
    assert_eq!(shown_expr("2 mm", ValueKind::Length), "2 mm");
    assert_eq!(shown_expr("w * 2", ValueKind::Length), "w * 2");
    assert_eq!(shown_expr("", ValueKind::Length), "");
}

#[test]
fn inch_plastic_rule_edit_preserves_material_angles_and_stored_lengths() {
    let mut h = crate::scenario::Harness::new();
    h.app.run("plastic.manage_rules", json!({"name":"Test","thickness":"2","draft":"3","active":true})).unwrap();
    h.app.run("document.units", json!({"units":"in"})).unwrap();
    h.app.start("plastic.manage_rules");
    h.frames(3);
    let mut d = h.app.dialog.clone().unwrap();
    let unchanged = apply_commands(&h.app, &d).unwrap().remove(0).1;
    assert_eq!(unchanged["thickness"], json!("2 mm"));
    assert_eq!(unchanged["draft"], json!("3 deg"));
    let Kind::Plastic(Pl::Rules { values, .. }) = &mut d.kind else { panic!("no rules") };
    values[1] = "0.25".into();
    let changed = apply_commands(&h.app, &d).unwrap().remove(0).1;
    assert_eq!(changed["thickness"], json!("0.25 in"));
    assert_eq!(changed["draft"], unchanged["draft"]);
    assert_eq!(changed["material"], unchanged["material"]);
}

/// The hints the plastic dialogs show in an empty optional field ("from the rule", "at the
/// face", …) are in the user's language: each has a message.
#[test]
fn optional_field_hints_have_messages() {
    crate::i18n::install();
    let ja = solidcraft_ui_text::Locale::for_language("ja");
    for hint in ["no hole", "to the face", "from the rule", "none", "at the face", "solid"] {
        assert_ne!(ja.label(hint), hint, "`{hint}` has a Japanese message");
    }
}

/// #46137: Boss, Snap Fit, Rest and Dogbone keep their directions in the frame of their body. Edit
/// Feature shows them where the design shows that body, in a part turned in the assembly, on a body
/// turned inside its part, and with no body named and a second, turned placement active. OK without
/// a change leaves the part as it was. By hand the plate
/// with its boss is 40 x 30 x 4 + 25 pi x 8 mm3, with its rest 4800 + 20 x 12 x 5 mm3. The Dogbone is
/// on an L of 840 mm2, 4 mm high: a 2 mm bit through its inside corner takes pi / 2 - 1 mm2 there.
#[test]
fn an_unchanged_edit_keeps_the_directions_in_a_turned_part() {
    let snap = |hook: Value| json!({"position": [20, 15, 4], "hook": hook, "length": "12 mm", "thickness": "2 mm", "width": "6 mm", "catch_depth": "1 mm", "catch_length": "3 mm"});
    let cases = [
        ("plastic.boss", json!({"position": [20, 15, 4], "diameter": "10 mm", "height": "8 mm"}), Some(4800.0 + 200.0 * std::f64::consts::PI)),
        ("plastic.snap_fit", snap(json!([0, 1, 0])), None),
        ("plastic.snap_fit", snap(json!([0.6, 0.8, 0])), None),
        ("plastic.rest", json!({"position": [20, 15, 4], "width": "12 mm", "length": "20 mm", "height": "5 mm", "along": [0, 1, 0]}), Some(6000.0)),
        ("solid.dogbone", json!({"faces": [[10, 10, 4]], "diameter": "2 mm", "along": [0, 0, 1]}), Some(3364.0 - 2.0 * std::f64::consts::PI)),
    ];
    let mut failed = Vec::new();
    for (command, mut params, by_hand) in cases {
        for placing in ["part turned", "body turned in its part", "second placement turned and active, no body named"] {
            let second = placing.starts_with("second");
            params["body"] = json!("Block");
            if second {
                params.as_object_mut().unwrap().remove("body");
            }
            let case = format!("{command} {params}, {placing}");
            let mut app = app_with(&[("component.create", json!({"name": "Part", "grounded": false}))]);
            // In one feature, as a cut's tool stays in the part when the body is turned inside it below.
            if command == "solid.dogbone" {
                let outline = json!({"points": [[0, 0], [40, 0], [40, 12], [20, 12], [20, 30], [0, 30], [0, 0]], "infer": false});
                app.run("sketch.create", json!({"plane": "XY", "name": "Outline"})).unwrap();
                app.run("sketch.line", outline).unwrap();
                app.run("sketch.finish", json!({})).unwrap();
                app.run("solid.extrude", json!({"sketch": "Outline", "distance": 4, "operation": "new", "body_name": "Block"})).unwrap();
            } else {
                app.run("solid.box", json!({"length": 40, "width": 30, "height": 4, "corner": [0, 0, 0], "body_name": "Block"})).unwrap();
            }
            let id = app.run(command, params.clone()).unwrap()["feature"].as_u64().unwrap();
            app.run("component.activate", json!({"component": "root"})).unwrap();
            if second {
                let part = app.session.doc.occurrences.last().unwrap().component;
                let copy = app.run("occurrence.copy", json!({"component": part, "translate": [100, 0, 0]})).unwrap()["occurrence"].clone();
                app.run("occurrence.move", json!({"occurrence": copy, "axis": [1, 0, 0], "angle": "90 deg"})).unwrap();
                app.run("component.activate", json!({"component": part, "occurrence": copy, "path": [copy]})).unwrap();
            } else if placing == "part turned" {
                app.run("occurrence.move", json!({"occurrence": "Part:1", "axis": [1, 0, 0], "angle": "90 deg"})).unwrap();
            } else {
                // A quarter turn about X: y goes to z, z goes to -y.
                let turn = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, -1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
                std::sync::Arc::make_mut(&mut app.session.doc).body_offsets.insert("Block".into(), turn);
                app.session.refresh();
            }
            // The feature's directions, and the volume of the part.
            let state = |app: &mut SolveApp| -> (Vec<[f64; 3]>, f64) {
                let kind = serde_json::to_value(&app.session.doc.feature(id).unwrap().kind).unwrap();
                let list = ["direction", "hook", "along"].iter().filter_map(|k| kind.get(*k).filter(|v| !v.is_null()));
                let directions = list.map(|v| [0, 1, 2].map(|i| v[i].as_f64().unwrap())).collect();
                let measured = app.run("inspect.measure", json!({})).unwrap();
                (directions, measured["bodies"].as_array().unwrap().iter().map(|b| b["volume_mm3"].as_f64().unwrap()).sum())
            };
            let (directions, volume) = state(&mut app);
            assert!(!directions.is_empty(), "{case}");
            if let Some(by_hand) = by_hand {
                let by_hand = if second { 2.0 * by_hand } else { by_hand };
                assert!((volume - by_hand).abs() < 0.01, "{case}: {volume}");
            }
            app.edit_feature(id);
            let d = app.dialog.take().unwrap_or_else(|| panic!("{case}: no dialog"));
            if let Err(e) = crate::dialogs::run_dialog(&mut app, &d) {
                failed.push(format!("{case}: {e}"));
                continue;
            }
            let (after, now) = state(&mut app);
            let moved = directions.iter().flatten().zip(after.iter().flatten()).any(|(a, b)| (a - b).abs() > 1e-9);
            if after.len() != directions.len() || moved || (now - volume).abs() > 0.01 {
                failed.push(format!("{case}: {directions:?}, {volume} mm3 became {after:?}, {now} mm3"));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// #46137: the directions of an edited feature are shown as its body is turned. A face picked on a
/// body turned alike gets them as shown. On one that lies another way they turn with it, here back to
/// what is saved.
#[test]
fn the_directions_turn_with_a_face_picked_on_a_body_turned_otherwise() {
    let snap = |hook: Value| json!({"position": [20, 15, 4], "hook": hook, "length": "12 mm", "thickness": "2 mm", "width": "6 mm", "catch_depth": "1 mm", "catch_length": "3 mm", "new_body": true});
    // What each sends: saved, and turned about X with the part (y goes to z, z to -y).
    let up = ("direction", [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]);
    let cases = [
        ("plastic.boss", json!({"position": [20, 15, 4], "diameter": "10 mm", "height": "8 mm"}), vec![up]),
        ("plastic.snap_fit", snap(json!([0, 1, 0])), vec![up, ("hook", [0.0, 1.0, 0.0], [0.0, 0.0, 1.0])]),
        ("plastic.snap_fit", snap(json!([0.6, 0.8, 0])), vec![up, ("hook", [0.6, 0.8, 0.0], [0.6, 0.0, 0.8])]),
        (
            "plastic.rest",
            json!({"position": [20, 15, 4], "width": "12 mm", "length": "20 mm", "height": "5 mm", "along": [1, 0, 0]}),
            vec![up, ("along", [1.0, 0.0, 0.0], [1.0, 0.0, 0.0])],
        ),
        (
            "plastic.rest",
            json!({"position": [20, 15, 4], "width": "12 mm", "length": "20 mm", "height": "5 mm", "along": [0, 1, 0]}),
            vec![up, ("along", [0.0, 1.0, 0.0], [0.0, 0.0, 1.0])],
        ),
        ("solid.dogbone", json!({"faces": [[15, 10, 2]], "diameter": "2 mm", "along": [0, 0, 1]}), vec![("along", up.1, up.2)]),
    ];
    for (command, mut params, directions) in cases {
        let plate = |x: f64, name: &str| json!({"length": 40, "width": 30, "height": 4, "corner": [x, 0, 0], "body_name": name});
        let mut app = app_with(&[
            ("component.create", json!({"name": "Part", "grounded": false})),
            ("solid.box", plate(0.0, "Block")),
            ("solid.box", plate(50.0, "Beside")),
        ]);
        if command == "solid.dogbone" {
            let pocket = json!({"length": 10, "width": 8, "height": 2, "corner": [10, 6, 2], "operation": "cut", "targets": ["Block"]});
            app.run("solid.box", pocket).unwrap();
        }
        params["body"] = json!("Block");
        let id = app.run(command, params).unwrap()["feature"].as_u64().unwrap();
        app.run("component.activate", json!({"component": "root"})).unwrap();
        app.run("occurrence.move", json!({"occurrence": "Part:1", "axis": [1, 0, 0], "angle": "90 deg"})).unwrap();
        app.run("solid.box", plate(100.0, "Level")).unwrap();
        let d = edit_dialog(&app, id, None).unwrap();
        let sent = |d: &crate::dialogs::Dialog, body: &str, at: Vec3| {
            let mut d = d.clone();
            d.inputs[0].items = vec![face_sel_on(&app.session, Some(body), at).unwrap()];
            let sent = apply_commands(&app, &d).unwrap().remove(0).1["params"].clone();
            assert!(sent["body"] == body && ["picked_on", "own_along"].iter().all(|key| sent.get(*key).is_none()), "{command}: {sent}");
            sent
        };
        let same = |sent: &Value, want: [f64; 3]| (0..3).all(|i| sent[i].as_f64().is_some_and(|v| (v - want[i]).abs() < 1e-9));
        // The part is turned about X: its tops face -y.
        let beside = sent(&d, "Beside", Vec3::new(70.0, -4.0, 15.0));
        let level = sent(&d, "Level", Vec3::new(120.0, 15.0, 4.0));
        for (key, saved, shown) in &directions {
            assert!(same(&beside[*key], *shown), "{command} {key}, a body turned alike: {beside}");
            assert!(same(&level[*key], *saved), "{command} {key}, a body turned otherwise: {level}");
        }
        // So it is where the feature's own body is gone by now.
        if command != "solid.dogbone" {
            app.run("solid.remove", json!({"bodies": ["Block"]})).unwrap();
            let mut d = edit_dialog(&app, id, None).unwrap();
            d.inputs[0].items = vec![face_sel_on(&app.session, Some("Level"), Vec3::new(120.0, 15.0, 4.0)).unwrap()];
            let level = apply_commands(&app, &d).unwrap().remove(0).1["params"].clone();
            for (key, saved, _) in &directions {
                assert!(same(&level[*key], *saved), "{command} {key}, its body gone: {level}");
            }
        }
    }
}

/// #46137: a catch chosen from the list keeps its way in a part turned about any axis. On a plate that
/// is not turned it goes with the face: it is as shown where both tops face the same way, and back to
/// what is saved where the part's top was turned away. It is always one of the list.
#[test]
fn a_listed_catch_keeps_its_way_in_a_part_turned_about_any_axis() {
    for axis in [[1, 0, 0], [0, 1, 0], [0, 0, 1]] {
        for hook in [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0]] {
            let case = format!("turned about {axis:?}, catch {hook:?}");
            let plate = |x: f64, name: &str| json!({"length": 40, "width": 30, "height": 4, "corner": [x, 0, 0], "body_name": name});
            let mut app = app_with(&[("component.create", json!({"name": "Part", "grounded": false})), ("solid.box", plate(0.0, "Block"))]);
            let snap = json!({"position": [20, 15, 4], "body": "Block", "hook": hook, "length": "12 mm", "thickness": "2 mm", "width": "6 mm", "catch_depth": "1 mm", "catch_length": "3 mm", "new_body": true});
            let id = app.run("plastic.snap_fit", snap).unwrap()["feature"].as_u64().unwrap();
            app.run("component.activate", json!({"component": "root"})).unwrap();
            app.run("occurrence.move", json!({"occurrence": "Part:1", "axis": axis, "angle": "90 deg"})).unwrap();
            app.run("solid.box", plate(100.0, "Level")).unwrap();
            let mut d = edit_dialog(&app, id, None).unwrap();
            let want = Vec3::new(hook[0], hook[1], hook[2]);
            let part = app.session.doc.occurrences.last().unwrap().component;
            let placed = app.session.placed_document().component_transform(part);
            // The plates' tops, clear of the snap fit.
            let block = (apply_point(&placed, Vec3::new(5.0, 5.0, 4.0)), apply_vector(&placed, want));
            let level = if axis == [0, 0, 1] { block.1 } else { want };
            for (body, (at, catch)) in [("Block", block), ("Level", (Vec3::new(120.0, 15.0, 4.0), level))] {
                d.inputs[0].items = vec![face_sel_on(&app.session, Some(body), at).unwrap()];
                let sent = apply_commands(&app, &d).unwrap().remove(0).1["params"]["hook"].clone();
                let sent = Vec3::new(sent[0].as_f64().unwrap(), sent[1].as_f64().unwrap(), sent[2].as_f64().unwrap());
                assert!(sent.dist(catch) < 1e-9, "{case}, on {body}: {sent:?}, not {catch:?}");
                let listed = hook_dirs(face_normal(&app, &d.inputs).unwrap());
                assert!(listed.iter().any(|(_, dir)| dir.dist(sent) < 1e-9), "{case}, on {body}: not one of {listed:?}");
            }
        }
    }
}

/// What OK sends of the edited feature's parameter `key`.
fn sent_way(app: &SolveApp, d: &crate::dialogs::Dialog, key: &str) -> Vec3 {
    let sent = apply_commands(app, d).unwrap().remove(0).1["params"][key].clone();
    crate::dialogs::vec3_of(&sent).unwrap_or_else(|| panic!("{key}: {sent}"))
}

/// #46137: the catch list has the design's own directions on a turned part too, as for a new Snap Fit:
/// +X chosen there is the design's +X, not the turned part's.
#[test]
fn a_catch_chosen_on_a_turned_part_points_where_the_list_says() {
    let mut app = app_with(&[
        ("component.create", json!({"name": "Part", "grounded": false})),
        ("solid.box", json!({"length": 40, "width": 30, "height": 4, "body_name": "Block"})),
    ]);
    let snap = json!({"position": [20, 15, 4], "body": "Block", "hook": [0, 1, 0], "length": "12 mm", "thickness": "2 mm", "width": "6 mm", "catch_depth": "1 mm", "catch_length": "3 mm", "new_body": true});
    let id = app.run("plastic.snap_fit", snap).unwrap()["feature"].as_u64().unwrap();
    app.run("component.activate", json!({"component": "root"})).unwrap();
    app.run("occurrence.move", json!({"occurrence": "Part:1", "axis": [0, 0, 1], "angle": "30 deg"})).unwrap();
    let mut d = edit_dialog(&app, id, None).unwrap();
    let own = Vec3::new(-0.5, 0.75_f64.sqrt(), 0.0);
    assert!(sent_way(&app, &d, "hook").dist(own) < 1e-9, "unchanged: {:?}", sent_way(&app, &d, "hook"));
    for (place, want) in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y].into_iter().enumerate() {
        if let Kind::Plastic(Pl::SnapFit { hook, .. }) = &mut d.kind {
            *hook = place;
        }
        assert!(sent_way(&app, &d, "hook").dist(want) < 1e-9, "{want:?} chosen: {:?}", sent_way(&app, &d, "hook"));
    }
}

/// #46137: a click on another face of the body turns an edited feature with it, as dragging its marker
/// there does: it stands out of the face clicked, in a turned part and in one that is not. Back on
/// the top, over two other faces, it is as it was.
#[test]
fn a_click_on_another_face_turns_the_edited_feature_with_it() {
    let cases = [
        ("plastic.boss", json!({"position": [20, 15, 20], "diameter": "6 mm", "height": "8 mm"}), None),
        (
            "plastic.snap_fit",
            json!({"position": [20, 15, 20], "hook": [1, 0, 0], "length": "12 mm", "thickness": "2 mm", "width": "6 mm", "catch_depth": "1 mm", "catch_length": "3 mm", "new_body": true}),
            Some("hook"),
        ),
        ("plastic.rest", json!({"position": [20, 15, 20], "width": "6 mm", "length": "10 mm", "height": "5 mm", "along": [1, 0, 0]}), Some("along")),
    ];
    for (command, mut params, across) in cases {
        for turned in [false, true] {
            let case = format!("{command}, turned: {turned}");
            let mut app = app_with(&[
                ("component.create", json!({"name": "Part", "grounded": false})),
                ("solid.box", json!({"length": 40, "width": 30, "height": 20, "corner": [0, 0, 0], "body_name": "Block"})),
            ]);
            params["body"] = json!("Block");
            let id = app.run(command, params.clone()).unwrap()["feature"].as_u64().unwrap();
            app.run("component.activate", json!({"component": "root"})).unwrap();
            if turned {
                app.run("occurrence.move", json!({"occurrence": "Part:1", "axis": [1, 0, 0], "angle": "90 deg"})).unwrap();
            }
            let part = app.session.doc.occurrences.last().unwrap().component;
            let placed = app.session.placed_document().component_transform(part);
            let mut d = edit_dialog(&app, id, None).unwrap();
            d.active = 0;
            d.inputs[0].items.clear();
            app.dialog = Some(d);
            let mut click = |at: Vec3| {
                let sel = face_sel_on(&app.session, Some("Block"), apply_point(&placed, at)).unwrap();
                let Sel::Face { body, index, point } = sel.clone() else { panic!("{case}: no face") };
                crate::viewport::dialog_pick(&mut app, &crate::viewport::Hit::Face { body, index, point }, sel);
                let d = app.dialog.as_ref().unwrap();
                (sent_way(&app, d, "direction"), across.map(|key| sent_way(&app, d, key)))
            };
            // The +Y, the +X and the top face, clear of the feature, and what each has: out of the face,
            // and across it.
            for (at, out, along) in [
                (Vec3::new(8.0, 30.0, 8.0), Vec3::Y, Vec3::X),
                (Vec3::new(40.0, 8.0, 8.0), Vec3::X, -Vec3::Z),
                (Vec3::new(5.0, 5.0, 20.0), Vec3::Z, Vec3::X),
                (Vec3::new(8.0, 30.0, 8.0), Vec3::Y, Vec3::X),
            ] {
                let (direction, across) = click(at);
                assert!(direction.dist(apply_vector(&placed, out)) < 1e-9, "{case}, {out:?} clicked: {direction:?}");
                let want = apply_vector(&placed, along);
                assert!(across.is_none_or(|a| a.dist(want) < 1e-9), "{case}, {out:?} clicked: {across:?}, not {want:?}");
            }
            let d = app.dialog.take().unwrap();
            crate::dialogs::run_dialog(&mut app, &d).unwrap_or_else(|e| panic!("{case}: {e}"));
            let kind = serde_json::to_value(&app.session.doc.feature(id).unwrap().kind).unwrap();
            let saved = crate::dialogs::vec3_of(&kind["direction"]).unwrap();
            assert!(saved.dist(Vec3::Y) < 1e-9, "{case}: saved {saved:?}");
        }
    }
}

/// #46137: a snap fit on an edge of a plate belongs to the face it stands out of, whichever of the two
/// its saved point finds first: a click there leaves it as it is, and one on the plate's end turns it out
/// of that.
#[test]
fn a_click_turns_a_feature_on_an_edge_from_the_face_it_stands_on() {
    for (out, hook, own) in [(Vec3::Z, -Vec3::Y, Vec3::new(10.0, 15.0, 4.0)), (-Vec3::Y, Vec3::Z, Vec3::new(10.0, 0.0, 2.0))] {
        let mut app = app_with(&[("solid.box", json!({"length": 40, "width": 30, "height": 4, "corner": [0, 0, 0], "body_name": "Block"}))]);
        let mut params = json!({"position": [20, 0, 4], "body": "Block", "length": "12 mm", "thickness": "2 mm", "width": "6 mm", "catch_depth": "1 mm", "catch_length": "3 mm"});
        (params["direction"], params["hook"]) = (pt(out), pt(hook));
        let id = app.run("plastic.snap_fit", params).unwrap()["feature"].as_u64().unwrap();
        // As the user opens it: with the plate as it was before the snap fit covered the edge.
        app.edit_feature(id);
        let opened = app.dialog.take().unwrap();
        for (at, want) in [(own, out), (Vec3::new(40.0, 15.0, 2.0), Vec3::X)] {
            let mut d = opened.clone();
            d.inputs[0].items = vec![face_sel_on(&app.session, Some("Block"), at).unwrap()];
            let sent = ["direction", "hook"].map(|key| sent_way(&app, &d, key));
            assert!(sent[0].dist(want) < 1e-9 && sent[1].dist(hook) < 1e-9, "out of {out:?}, {at:?} clicked: {sent:?}");
        }
    }
}

/// #46137: a boss that stands upright on a sloping plate still does after a click beside it on that
/// plate, and once it is put on a level one, however steep the slope.
#[test]
fn an_upright_boss_on_a_slope_stays_upright_on_a_level_plate() {
    let plate = |x: f64, name: &str| json!({"length": 40, "width": 30, "height": 4, "corner": [x, 0, 0], "body_name": name});
    for slope in ["10 deg", "60 deg"] {
        let mut app = app_with(&[("component.create", json!({"name": "Part", "grounded": false})), ("solid.box", plate(0.0, "Slope"))]);
        app.run("component.activate", json!({"component": "root"})).unwrap();
        app.run("occurrence.move", json!({"occurrence": "Part:1", "axis": [1, 0, 0], "angle": slope})).unwrap();
        app.run("solid.box", plate(100.0, "Level")).unwrap();
        let part = app.session.doc.occurrences.last().unwrap().component;
        let placed = app.session.placed_document().component_transform(part);
        let at = apply_point(&placed, Vec3::new(20.0, 15.0, 4.0));
        let boss = json!({"position": pt(at), "direction": [0, 0, 1], "body": "Slope", "diameter": "6 mm", "height": "8 mm"});
        let id = app.run("plastic.boss", boss).unwrap()["feature"].as_u64().unwrap();
        let opened = edit_dialog(&app, id, None).unwrap();
        assert!(sent_way(&app, &opened, "direction").dist(Vec3::Z) < 1e-9, "{slope}, unchanged: {:?}", sent_way(&app, &opened, "direction"));
        for (body, at) in [("Slope", apply_point(&placed, Vec3::new(35.0, 25.0, 4.0))), ("Level", Vec3::new(120.0, 15.0, 4.0))] {
            let mut d = opened.clone();
            d.inputs[0].items = vec![face_sel_on(&app.session, Some(body), at).unwrap()];
            assert!(sent_way(&app, &d, "direction").dist(Vec3::Z) < 1e-9, "{slope}, {body}: {:?}", sent_way(&app, &d, "direction"));
        }
    }
}

/// #46137: a boss hung through a lid from its top still hangs down after a click on another spot of
/// that top, and points into the lid's end once it is put there.
#[test]
fn a_boss_hung_through_a_lid_still_hangs_after_a_click_on_the_same_face() {
    let mut app = app_with(&[("solid.box", json!({"length": 40, "width": 30, "height": 4, "corner": [0, 0, 0], "body_name": "Lid"}))]);
    let boss = json!({"position": [20, 15, 4], "direction": [0, 0, -1], "body": "Lid", "diameter": "6 mm", "height": "12 mm"});
    let id = app.run("plastic.boss", boss).unwrap()["feature"].as_u64().unwrap();
    app.edit_feature(id);
    let opened = app.dialog.take().unwrap();
    for (at, want) in [(Vec3::new(10.0, 15.0, 4.0), -Vec3::Z), (Vec3::new(40.0, 15.0, 2.0), -Vec3::X)] {
        let mut d = opened.clone();
        d.inputs[0].items = vec![face_sel_on(&app.session, Some("Lid"), at).unwrap()];
        let sent = sent_way(&app, &d, "direction");
        assert!(sent.dist(want) < 1e-9, "{at:?} clicked: {sent:?}");
    }
}

/// #46137: a catch chosen on a turned plate points the same way once the snap fit is put on a level
/// plate beside it: both tops face up.
#[test]
fn a_chosen_catch_keeps_its_way_on_a_plate_turned_otherwise() {
    let plate = |x: f64, name: &str| json!({"length": 40, "width": 30, "height": 4, "corner": [x, 0, 0], "body_name": name});
    let mut app = app_with(&[("component.create", json!({"name": "Part", "grounded": false})), ("solid.box", plate(0.0, "Block"))]);
    let snap = json!({"position": [20, 15, 4], "body": "Block", "hook": [0, 1, 0], "length": "12 mm", "thickness": "2 mm", "width": "6 mm", "catch_depth": "1 mm", "catch_length": "3 mm", "new_body": true});
    let id = app.run("plastic.snap_fit", snap).unwrap()["feature"].as_u64().unwrap();
    app.run("component.activate", json!({"component": "root"})).unwrap();
    app.run("occurrence.move", json!({"occurrence": "Part:1", "axis": [0, 0, 1], "angle": "90 deg"})).unwrap();
    app.run("solid.box", plate(100.0, "Level")).unwrap();
    let opened = edit_dialog(&app, id, None).unwrap();
    for want in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y] {
        let mut d = opened.clone();
        let place = (0..4).find(|place| {
            if let Kind::Plastic(Pl::SnapFit { hook, .. }) = &mut d.kind {
                *hook = *place;
            }
            sent_way(&app, &d, "hook").dist(want) < 1e-9
        });
        assert!(place.is_some(), "{want:?} is not listed");
        d.inputs[0].items = vec![face_sel_on(&app.session, Some("Level"), Vec3::new(120.0, 15.0, 4.0)).unwrap()];
        assert!(sent_way(&app, &d, "hook").dist(want) < 1e-9, "{want:?} on the level plate: {:?}", sent_way(&app, &d, "hook"));
    }
}

/// #46137: a Dogbone's axis goes by the body of the first corner its command takes, and that takes the
/// edges before the faces. With a pocket floor of a turned copy picked first and then an edge of a level
/// copy, the axis stays the part's own Z.
#[test]
fn a_dogbones_axis_goes_by_the_body_its_command_takes_first() {
    let pocket = |x: f64| json!({"length": 12, "width": 10, "height": 4, "corner": [x, 15, 4], "operation": "cut", "targets": ["Block"]});
    let mut app = app_with(&[
        ("component.create", json!({"name": "Part", "grounded": false})),
        ("solid.box", json!({"length": 60, "width": 40, "height": 8, "corner": [0, 0, 0], "body_name": "Block"})),
        ("solid.box", pocket(8.0)),
        ("solid.box", pocket(36.0)),
    ]);
    let id = app.run("solid.dogbone", json!({"faces": [[14, 20, 4]], "diameter": "2 mm", "along": [0, 0, 1], "body": "Block"})).unwrap()["feature"]
        .as_u64()
        .unwrap();
    app.run("component.activate", json!({"component": "root"})).unwrap();
    let part = app.session.doc.occurrences.last().unwrap().component;
    let before: Vec<String> = app.session.world_state().unwrap().bodies.iter().map(|b| b.name.clone()).collect();
    app.run("occurrence.copy", json!({"component": part, "translate": [100, 0, 0]})).unwrap();
    let copy = app.session.world_state().unwrap().bodies.iter().map(|b| b.name.clone()).find(|name| !before.contains(name)).unwrap();
    app.run("occurrence.move", json!({"occurrence": "Part:1", "axis": [1, 0, 0], "angle": "90 deg"})).unwrap();
    let mut d = edit_dialog(&app, id, None).unwrap();
    assert!(sent_way(&app, &d, "along").dist(-Vec3::Y) < 1e-9, "unchanged: {:?}", sent_way(&app, &d, "along"));
    // An upright inside corner of the second pocket, half way up it, on the level copy.
    let edge = crate::dialogs::edge_sel_on(&app.session, Some(&copy), Vec3::new(136.0, 15.0, 6.0)).unwrap();
    d.inputs[0].items.push(edge);
    assert!(sent_way(&app, &d, "along").dist(Vec3::Z) < 1e-9, "with the edge: {:?}", sent_way(&app, &d, "along"));
    crate::dialogs::run_dialog(&mut app, &d).unwrap();
    let kind = serde_json::to_value(&app.session.doc.feature(id).unwrap().kind).unwrap();
    let saved = crate::dialogs::vec3_of(&kind["along"]).unwrap();
    assert!(saved.dist(Vec3::Z) < 1e-9, "saved {saved:?}");
}

/// #46137: a move captured after the feature puts its part elsewhere in the whole design than where Edit
/// Feature shows it. OK without a change still keeps the feature as it is saved, with the part turned at
/// the feature and level since, and the other way round.
#[test]
fn an_unchanged_edit_keeps_a_feature_whose_part_moved_since() {
    let cases = [
        ("plastic.boss", json!({"position": [5, 3, 4], "direction": [0, 0, 1], "diameter": "6 mm", "height": "8 mm"})),
        (
            "plastic.snap_fit",
            json!({"position": [5, 3, 4], "direction": [0, 0, 1], "hook": [0, 1, 0], "length": "12 mm", "thickness": "2 mm", "width": "6 mm", "catch_depth": "1 mm", "catch_length": "3 mm"}),
        ),
        (
            "plastic.rest",
            json!({"position": [5, 3, 4], "direction": [0, 0, 1], "width": "6 mm", "length": "12 mm", "height": "5 mm", "along": [0, 1, 0]}),
        ),
        ("solid.dogbone", json!({"faces": [[-10, -5, 2]], "diameter": "2 mm", "along": [0, 0, 1]})),
    ];
    let mut failed = Vec::new();
    for (command, own) in cases {
        for turned_first in [true, false] {
            let case = format!("{command}, turned at the feature: {turned_first}");
            let plate = json!({"length": 40, "width": 30, "height": 4, "corner": [-20, -15, 0], "body_name": "Block"});
            let mut app = app_with(&[("component.create", json!({"name": "Part", "grounded": false})), ("solid.box", plate)]);
            if command == "solid.dogbone" {
                let pocket = json!({"length": 10, "width": 8, "height": 2, "corner": [-15, -9, 2], "operation": "cut", "targets": ["Block"]});
                app.run("solid.box", pocket).unwrap();
            }
            app.run("component.activate", json!({"component": "root"})).unwrap();
            let turn = |app: &mut SolveApp, angle: &str| {
                let quarter = json!({"occurrence": "Part:1", "axis": [1, 0, 0], "angle": angle, "capture": false});
                app.run("occurrence.move", quarter).unwrap();
                app.run("component.capture_position", json!({})).unwrap();
            };
            if turned_first {
                turn(&mut app, "90 deg");
            }
            let part = app.session.doc.occurrences.last().unwrap().component;
            let placed = app.session.placed_document().component_transform(part);
            let mut params = own.clone();
            params["body"] = json!("Block");
            let vec = |v: &Value| crate::dialogs::vec3_of(v).unwrap();
            for key in ["direction", "hook", "along"] {
                if let Some(way) = params.get(key).map(vec) {
                    params[key] = pt(apply_vector(&placed, way));
                }
            }
            if command == "solid.dogbone" {
                params["faces"][0] = pt(apply_point(&placed, vec(&own["faces"][0])));
            } else {
                params["position"] = pt(apply_point(&placed, vec(&own["position"])));
            }
            let id = app.run(command, params).unwrap()["feature"].as_u64().unwrap();
            turn(&mut app, if turned_first { "-90 deg" } else { "90 deg" });
            let check = |app: &SolveApp, when: &str| -> Option<String> {
                let kind = serde_json::to_value(&app.session.doc.feature(id).unwrap().kind).unwrap();
                let saved = |key: &str| if key == "faces" { vec(&kind[key][0]) } else { vec(&kind[key]) };
                let want = |key: &str| if key == "faces" { vec(&own[key][0]) } else { vec(&own[key]) };
                let keys = ["position", "faces", "direction", "hook", "along"].into_iter().filter(|key| own.get(*key).is_some());
                let off: Vec<_> = keys.filter(|key| saved(key).dist(want(key)) > 1e-6).map(|key| format!("{key} {:?}", saved(key))).collect();
                (!off.is_empty()).then(|| format!("{case}, {when}: {}", off.join(", ")))
            };
            assert_eq!(check(&app, "made"), None);
            app.edit_feature(id);
            let d = app.dialog.take().unwrap_or_else(|| panic!("{case}: no dialog"));
            match crate::dialogs::run_dialog(&mut app, &d) {
                Ok(()) => failed.extend(check(&app, "edited")),
                Err(e) => failed.push(format!("{case}: {e}")),
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
