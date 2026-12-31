//! A flange set back on a sheet's slanted end counts its set-back from the sheet's corner, whether the
//! end was drawn or cut off after the side flange was made (#42768).

use super::*;
use solidcraft_derive::json;

fn volume(s: &mut Session) -> f64 {
    run(s, "inspect.measure", json!({}))["bodies"].as_array().unwrap().iter().map(|b| b["volume_mm3"].as_f64().unwrap()).sum()
}

/// A flange 18 high on the sheet's side y = 60, picked on its top (`top`) or its bottom.
struct Side {
    top: bool,
    position: &'static str,
    angle: f64,
    radius: f64,
}

const INSIDE: Side = Side { top: true, position: "inside", angle: 90.0, radius: 2.0 };

/// A sheet 60 deep and 2 thick whose end leans by `lean` over its depth, x = 84 at y = 0, with the
/// flange `side`: the end drawn, or cut off a longer sheet that has the flange already.
fn sheet(cut: bool, lean: f64, side: &Side) -> Session {
    let end = |y: f64| 84.0 - lean * y / 60.0;
    let mut s = Session::default();
    let rule = json!({"name": "R", "active": true, "thickness": 2, "k_factor": 0.42, "bend_radius": 2});
    run(&mut s, "sheet.manage_rules", rule);
    let (x0, x1) = if cut { (95.0, 95.0) } else { (end(0.0), end(60.0)) };
    run(&mut s, "sketch.create", json!({"plane": "XY", "name": "Base"}));
    run(&mut s, "sketch.line", json!({"points": [[0, 0], [x0, 0], [x1, 60], [0, 60]], "closed": true}));
    run(&mut s, "sketch.finish", json!({}));
    run(&mut s, "sheet.flange", json!({"type": "base", "sketch": "Base"}));
    let z = if side.top { 2 } else { 0 };
    let flange = json!({"type": "edge", "edges": [[30, 60, z]], "height": 18, "angle": format!("{} deg", side.angle), "position": side.position, "radius": side.radius});
    run(&mut s, "sheet.flange", flange);
    if cut {
        run(&mut s, "sketch.create", json!({"plane": "XY", "offset": -60, "name": "Cut"}));
        run(&mut s, "sketch.line", json!({"points": [[end(-40.0), -40], [150, -40], [150, 120], [end(120.0), 120]], "closed": true}));
        run(&mut s, "sketch.finish", json!({}));
        run(&mut s, "solid.extrude", json!({"sketch": "Cut", "distance": 140, "operation": "cut"}));
    }
    s
}

/// The flange 12 high on the slanted end, set back by `set_back` at both ends.
fn end_flange(lean: f64, set_back: f64) -> Value {
    json!({"type": "edge", "edges": [[84.0 - lean / 2.0, 30, 2]], "height": 12, "start_setback": set_back, "end_setback": set_back})
}

/// What the end flange adds. The parts themselves differ: a drawn end's slant runs on up the side
/// flange, where the cut leaves it upright.
fn made(cut: bool, lean: f64, side: &Side, set_back: f64) -> f64 {
    let mut s = sheet(cut, lean, side);
    let before = volume(&mut s);
    run(&mut s, "sheet.flange", end_flange(lean, set_back));
    volume(&mut s) - before
}

/// The side flange's bend lies inside the sheet's edge: the cut end's straight part stops at the
/// bend, short of the corner the set-back counts from. Without the fix the cut parts lack up to 7 mm
/// of the end flange.
#[test]
fn a_set_back_on_a_slanted_cut_end_counts_from_the_corner() {
    let cases = [
        (7.0, INSIDE),
        (-7.0, INSIDE),
        (20.0, INSIDE),
        (7.0, Side { radius: 5.0, ..INSIDE }),
        (7.0, Side { angle: 45.0, ..INSIDE }),
        (7.0, Side { position: "tangent", ..INSIDE }),
    ];
    for (lean, side) in cases {
        let (drawn, cut) = (made(false, lean, &side, 10.0), made(true, lean, &side, 10.0));
        let what = format!("leaning {lean}, {} at {}, radius {}", side.position, side.angle, side.radius);
        assert!((drawn - cut).abs() < 1e-2, "{what}: cut {cut}, drawn {drawn}");
    }
}

/// Where the cut end was right it stays: cut off square, and beside a bend that stands on the sheet's
/// edge or folds to the other side.
#[test]
fn a_set_back_elsewhere_on_a_cut_end_stays() {
    let cases = [
        (0.0, INSIDE),
        (7.0, Side { top: false, ..INSIDE }),
        (7.0, Side { position: "outside", ..INSIDE }),
        (7.0, Side { position: "middle", ..INSIDE }),
    ];
    for (lean, side) in cases {
        let (drawn, cut) = (made(false, lean, &side, 10.0), made(true, lean, &side, 10.0));
        let what = format!("leaning {lean}, {}, top {}", side.position, side.top);
        assert!((drawn - cut).abs() < 1e-2, "{what}: cut {cut}, drawn {drawn}");
    }
}

/// A set-back that would start the flange beside the side flange's bend, where the cut left no
/// straight edge, is refused, saying how much the bend takes.
#[test]
fn a_set_back_too_short_for_a_slanted_cut_end_says_what_the_bend_takes() {
    let mut s = sheet(true, 7.0, &INSIDE);
    let why = s.execute("sheet.flange", &end_flange(7.0, 1.0)).unwrap_err().to_string();
    // The bend's band is 4 deep, across a side that leans by 7 in 60.
    let least = 4.0 * (60.0_f64 * 60.0 + 49.0).sqrt() / 60.0;
    assert!(why.contains(&format!("the first {:.3} mm", (least * 1e3).ceil() / 1e3)), "{why}");
    run(&mut s, "sheet.flange", end_flange(7.0, 7.0));
}

/// A drawn sheet with a 3 mm chamfer at the corner, inside the band of the side flange's bend, and no
/// cut: the set-back counts from the edge's own end, y = 57, as it did. By hand 37 and 45 mm of the
/// flange, less two reliefs 2 x 5 x 2; the shortest set-back as in 0.79.0.
#[test]
fn a_set_back_beside_a_small_drawn_chamfer_stays() {
    let flange_mm = std::f64::consts::PI / 4.0 * 12.0 + 8.0;
    for (set_back, want) in [(10.0, 37.0 * flange_mm - 40.0), (6.0, 45.0 * flange_mm - 40.0), (2.0, 897.513)] {
        let mut s = Session::default();
        let rule = json!({"name": "R", "active": true, "thickness": 2, "k_factor": 0.42, "bend_radius": 2});
        run(&mut s, "sheet.manage_rules", rule);
        run(&mut s, "sketch.create", json!({"plane": "XY", "name": "Base"}));
        run(&mut s, "sketch.line", json!({"points": [[0, 0], [84, 0], [84, 57], [81, 60], [0, 60]], "closed": true}));
        run(&mut s, "sketch.finish", json!({}));
        run(&mut s, "sheet.flange", json!({"type": "base", "sketch": "Base"}));
        run(&mut s, "sheet.flange", json!({"type": "edge", "edges": [[30, 60, 2]], "height": 18}));
        let before = volume(&mut s);
        run(&mut s, "sheet.flange", end_flange(0.0, set_back));
        let added = volume(&mut s) - before;
        assert!((added - want).abs() < 1e-2, "set back {set_back}: {added}, not {want}");
    }
}
