use super::*;

/// The 32 x 44 x 10 mm block with the dish its file means, and with the whole ellipsoid on it less the
/// dish's cap, as 0.80.0 read the same text.
fn exact() -> (f64, f64) {
    let ellipsoid = 4.0 / 3.0 * PI * 20.0 * 20.0 * 30.0;
    let dish = 32.0 * 44.0 * 10.0 - 400.0 * 30.0 * PI * 0.04 * 2.8 / 3.0;
    (dish, dish + ellipsoid)
}

fn import(s: &Session) -> &solidcraft_doc::Feature {
    s.doc.features.iter().find(|f| matches!(f.kind, solidcraft_doc::FeatureKind::Import { .. })).unwrap()
}

fn step_of(s: &Session) -> String {
    let solidcraft_doc::FeatureKind::Import { step, .. } = &import(s).kind else { unreachable!() };
    step.to_string()
}

fn settled(s: &mut Session) {
    assert!(s.model.results.iter().all(|r| r.error.is_none()), "{:?}", s.model.results);
}

/// #46765: `imported-turned-ellipse-0.80.0.sc`, saved by the 0.80.0 release CLI, holds one imported STEP
/// solid (`part`, made up), a block whose bottom has a dish cut by an ellipse turned about its own axis,
/// and a 2 mm chamfer along one top edge. 0.80.0 took the ellipse on the wrong side of the axis, so the
/// part came in with the rest of the ellipsoid on it. The design keeps that shape as it was saved, and
/// when it is built again from its text; the same text imported anew has the dish, beside the old one
/// too, and the old one still keeps its shape after that.
#[test]
fn an_import_of_a_turned_ellipse_saved_by_0_80_0_keeps_its_shape_and_a_new_one_has_the_dish() {
    let (dish, rest) = exact();
    let chamfer = 0.5 * 2.0 * 2.0 * 44.0;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/fixtures/imported-turned-ellipse-0.80.0.sc");
    let mut s = Session { open_stale: Some(Box::new(|_| panic!("nothing view-only is shown"))), ..Session::default() };
    run(&mut s, "doc.open", json!({"path": path}));
    let said = s.settle_recheck(true);
    assert!(!said.iter().any(|w| w.contains("came out differently")) && !s.is_dirty(), "{said:?}");
    assert!(!import(&s).turned_conics_on_written_side, "an older design has no such mark");
    let rebuilt = |s: &mut Session| {
        solidcraft_kernel::forget_recent_step_imports();
        run(s, "timeline.compute_all", json!({}));
        settled(s);
        volume(s)
    };
    let opened = volume(&mut s);
    assert!(rel(opened, rest - chamfer) < 1e-6, "as saved: {opened}");
    let again = rebuilt(&mut s);
    assert!(rel(again, rest - chamfer) < 1e-6, "rebuilt: {again}");

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("part.step");
    std::fs::write(&file, step_of(&s)).unwrap();
    let mut fresh = Session::default();
    run(&mut fresh, "file.insert_step", json!({"path": file}));
    settled(&mut fresh);
    assert!(import(&fresh).turned_conics_on_written_side, "a new import has the mark");
    let anew = volume(&mut fresh);
    assert!(rel(anew, dish) < 1e-6, "imported anew: {anew}");
    run(&mut s, "timeline.compute_all", json!({}));
    let after = volume(&mut s);
    assert!(rel(after, rest - chamfer) < 1e-6, "after the same text was imported anew: {after}");
    let after = rebuilt(&mut s);
    assert!(rel(after, rest - chamfer) < 1e-6, "rebuilt after that: {after}");
}

/// #46765: a linked import of an older design, without the mark, keeps the side it was read on when its
/// file changed and Update Links reads it again.
#[test]
fn a_linked_import_of_a_turned_ellipse_without_the_mark_keeps_its_side_when_its_file_changes() {
    let (dish, rest) = exact();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/fixtures/imported-turned-ellipse-0.80.0.sc");
    let mut old = Session::default();
    run(&mut old, "doc.open", json!({"path": fixture}));
    let text = step_of(&old);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("part.step");
    std::fs::write(&file, &text).unwrap();
    for (marked, want) in [(true, dish), (false, rest)] {
        std::fs::write(&file, &text).unwrap();
        let mut s = Session::default();
        run(&mut s, "file.insert_step", json!({"path": file}));
        let id = import(&s).id;
        s.doc_mut().feature_mut(id).unwrap().turned_conics_on_written_side = marked;
        s.refresh();
        let before = volume(&mut s);
        assert!(rel(before, want) < 1e-6, "marked {marked}: {before}");
        std::fs::write(&file, text.replacen("DATA;", "DATA;\n#9100=DIRECTION('',(1.,0.,0.));", 1)).unwrap();
        let updated = run(&mut s, "component.update_links", json!({}));
        assert_eq!(updated["updated"].as_array().map(Vec::len), Some(1), "{updated}");
        settled(&mut s);
        let after = volume(&mut s);
        assert!(rel(after, want) < 1e-6 && import(&s).turned_conics_on_written_side == marked, "marked {marked}, updated: {after}");
    }
}
