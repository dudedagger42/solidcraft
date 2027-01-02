use super::*;

/// The imported part's kernel faces, edges and vertices, whether it is closed, and its volume.
fn part(s: &mut Session, when: &str) -> ([u64; 3], bool, f64) {
    let m = run(s, "inspect.measure", json!({}));
    let found = m["bodies"].as_array().unwrap().iter().find(|b| b["name"] == "part");
    let body = found.unwrap_or_else(|| panic!("{when}: {m}"));
    let count = |what: &str| body["kernel"][what].as_u64().unwrap();
    (["faces", "edges", "vertices"].map(count), body["closed"] == true, body["volume_mm3"].as_f64().unwrap())
}

/// The session with the checks that run beside its imports ended, and what they healed taken in.
fn checked(s: &mut Session) {
    for (_, checks) in s.model.running_import_checks() {
        checks.wait();
    }
    s.settle_import_checks();
    assert!(s.model.results.iter().all(|r| r.error.is_none()), "{:?}", s.model.results);
}

/// A saved design opened, shown as it was saved with no word that anything came out differently.
fn opened(name: &str) -> Session {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/fixtures").join(name);
    let mut s = Session { open_stale: Some(Box::new(|_| panic!("nothing view-only is shown"))), ..Session::default() };
    run(&mut s, "doc.open", json!({"path": path}));
    let said = s.settle_recheck(true);
    assert!(!said.iter().any(|w| w.contains("came out differently")) && !s.is_dirty(), "{said:?}");
    checked(&mut s);
    s
}

/// The design built again from the STEP text it holds, which is read anew.
fn rebuilt(s: &mut Session) {
    solidcraft_kernel::forget_recent_step_imports();
    run(s, "timeline.compute_all", json!({}));
    checked(s);
}

/// The STEP text the design's import holds, in a new design.
fn imported_anew(s: &Session, tag: &str) -> Session {
    let import = s.doc.features.iter().find(|f| matches!(f.kind, solidcraft_doc::FeatureKind::Import { .. })).unwrap();
    assert!(!import.narrow_parts_left_out, "an older design has no such mark");
    let solidcraft_doc::FeatureKind::Import { step, .. } = &import.kind else { unreachable!() };
    let dir = std::env::temp_dir().join(format!("solidcraft-45615-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("part.step");
    std::fs::write(&path, step.as_bytes()).unwrap();
    let mut fresh = Session::default();
    run(&mut fresh, "file.insert_step", json!({"path": path}));
    std::fs::remove_dir_all(&dir).unwrap();
    checked(&mut fresh);
    assert!(fresh.doc.features.iter().any(|f| f.narrow_parts_left_out), "a new import has the mark");
    fresh
}

/// #45615: `imported-strip-funnel-0.79.0.sc`, saved by the 0.79.0 release CLI, holds one imported STEP
/// solid (`part`, made up), a 20 x 10 x 25 mm block whose front has a face that runs down as a strip,
/// 0.0048 mm wide at the top, 0.0016 mm wide further down, and opens into a diamond, a sketch on its
/// back face and a body extruded from that sketch. 0.79.0 read it as needing repair (the check holds
/// two of the strip's edges coincident). The design keeps the part as it was saved, rebuilt too; the
/// same STEP text imported anew comes in with the strip taken out, and takes a chamfer.
#[test]
fn an_import_with_a_narrow_strip_saved_by_0_79_0_keeps_it_and_a_new_one_is_healed() {
    let mut s = opened("imported-strip-funnel-0.79.0.sc");
    for when in ["as saved", "rebuilt"] {
        let (counts, closed, volume) = part(&mut s, when);
        assert_eq!((counts, closed), ([8, 24, 18], true), "{when}");
        assert!(rel(volume, 5000.0) < 1e-9, "{when}: {volume}");
        rebuilt(&mut s);
    }
    let mut fresh = imported_anew(&s, "funnel");
    let (counts, closed, whole) = part(&mut fresh, "imported anew");
    // (the face stays, with its strip gone: three edges and three vertices fewer)
    assert_eq!((counts, closed), ([8, 21, 15], true));
    assert!((whole - 5000.0).abs() < 1e-3, "{whole}");
    run(&mut fresh, "solid.chamfer", json!({"edges": [{"body": "part", "point": [10.0, 10.0, 22.0]}], "distance": 0.2}));
    let (_, closed, left) = part(&mut fresh, "chamfered");
    assert!(closed && (whole - left - 0.4).abs() < 1e-3, "{} went", whole - left);
    checked(&mut fresh);
}

/// #45615: `imported-strip-seam-0.80.0.sc`, saved by the 0.80.0 release CLI, holds the same block (made
/// up) with the strip a face of its own, from the top down to z = 1, and three sketches on XZ: `Seam`
/// projects the edge below the strip where the two walls of the front meet, `Strip` one long side of the
/// strip and `Top` the top edge left of it. With the strip taken out, the walls meet all the way up, and
/// the name `Seam` has for its edge (the two walls) would be the upper edge's too. Each sketch keeps the
/// edge it was made on, rebuilt too, and after the same text was imported anew beside it.
#[test]
fn sketches_on_edges_beside_an_imported_narrow_strip_saved_by_0_80_0_keep_their_edges() {
    let edges = [("Seam", [[10.0, -1.0], [10.0, 3.0]]), ("Strip", [[9.9976, -22.0], [9.9992, -14.0]]), ("Top", [[0.0, -22.0], [9.9976, -22.0]])];
    let look = |s: &mut Session, when: &str| {
        assert_eq!(part(s, when).0, [8, 22, 16], "{when}");
        for (name, want) in &edges {
            let sketch = run(s, "sketch.inspect", json!({"sketch": name}));
            let curves = sketch["curves"].as_array().unwrap();
            assert_eq!(curves.len(), 1, "{when}, {name}: {sketch}");
            let mut ends = ["start_at", "end_at"].map(|e| [0, 1].map(|i| curves[0][e][i].as_f64().unwrap()));
            ends.sort_by(|a, b| (a[0] + a[1]).total_cmp(&(b[0] + b[1])));
            let off = ends.iter().flatten().zip(want.iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            assert!(off < 1e-6, "{when}, {name}: {ends:?}");
        }
    };
    let mut s = opened("imported-strip-seam-0.80.0.sc");
    look(&mut s, "as saved");
    rebuilt(&mut s);
    look(&mut s, "rebuilt");
    let mut fresh = imported_anew(&s, "seam");
    assert_eq!(part(&mut fresh, "imported anew").0[0], 7, "the strip is a face of its own");
    look(&mut s, "after the same text was imported anew");
}
