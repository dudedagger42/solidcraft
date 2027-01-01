use super::*;

/// The imported part's kernel faces, edges and vertices, whether it is closed, and its volume.
fn part(s: &mut Session, when: &str) -> ([u64; 3], bool, f64) {
    let m = run(s, "inspect.measure", json!({}));
    let found = m["bodies"].as_array().unwrap().iter().find(|b| b["name"] == "part");
    let body = found.unwrap_or_else(|| panic!("{when}: {m}"));
    let count = |what: &str| body["kernel"][what].as_u64().unwrap();
    (["faces", "edges", "vertices"].map(count), body["closed"] == true, body["volume_mm3"].as_f64().unwrap())
}

/// #45615: `imported-strip-funnel-0.79.0.sc`, saved by the 0.79.0 release CLI, holds one imported STEP
/// solid (`part`, made up), a 20 x 10 x 25 mm block whose front has a face that runs down as a strip,
/// 0.0048 mm wide at the top, 0.0016 mm wide further down, and opens into a diamond, a sketch on its
/// back face and a body extruded from that sketch. 0.79.0 read it as needing repair (the check holds
/// two of the strip's edges coincident). This build takes the strip out (the exchange family's pending
/// result version, `exchange-narrow-face-part.txt`), in the check that runs beside the import. The
/// design opens as it was saved; rebuilt, with that check ended, the sketch still finds its face and
/// the part takes a chamfer.
#[test]
fn an_import_with_a_narrow_strip_saved_by_0_79_0_keeps_its_faces() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/fixtures/imported-strip-funnel-0.79.0.sc");
    let mut opened = Session { open_stale: Some(Box::new(|_| panic!("nothing view-only is shown"))), ..Session::default() };
    run(&mut opened, "doc.open", json!({"path": path}));
    let (counts, closed, saved) = part(&mut opened, "shown as 0.79.0 saved it");
    assert_eq!((counts, closed), ([8, 24, 18], true));
    assert!(rel(saved, 5000.0) < 1e-9, "{saved}");
    let said = opened.settle_recheck(true);
    for (_, checks) in opened.model.running_import_checks() {
        checks.wait();
    }
    opened.settle_import_checks();
    let (counts, closed, whole) = part(&mut opened, "rebuilt");
    // (the face stays, with its strip gone: three edges and three vertices fewer)
    assert_eq!((counts, closed), ([8, 21, 15], true), "{said:?}");
    assert!((whole - saved).abs() < 1e-3, "{whole}");
    run(&mut opened, "solid.chamfer", json!({"edges": [{"body": "part", "point": [10.0, 10.0, 22.0]}], "distance": 0.2}));
    let (_, closed, left) = part(&mut opened, "chamfered");
    assert!(closed && (whole - left - 0.4).abs() < 1e-3, "{} went", whole - left);
    assert!(opened.model.results.iter().all(|r| r.error.is_none()), "{:?}", opened.model.results);
}
