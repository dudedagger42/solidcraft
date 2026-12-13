//! T-6585 stand-in (scratch, not for upstream): Delete Face on a cylinder notch whose wall meets
//! a spline side. A 60 x 40 x 20 block whose top side (y about 40) is a fit-point spline, with a
//! 10 mm radius cylinder cut along Z centred at (30, 44) clipping that side.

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

fn notched_block(spline_top: bool) -> Session {
    let mut s = crate::session();
    run(&mut s, "sketch.create", json!({"plane": "XY", "name": "Profile"}));
    run(&mut s, "sketch.line", json!({"points": [[0, 40], [0, 0], [60, 0], [60, 40]]}));
    if spline_top {
        run(&mut s, "sketch.spline.fit_point", json!({"points": [[60, 40], [40, 46], [20, 36], [0, 40]]}));
    } else {
        run(&mut s, "sketch.line", json!({"points": [[60, 40], [0, 40]]}));
    }
    run(&mut s, "sketch.finish", json!({}));
    run(&mut s, "solid.extrude", json!({"distance": 20, "name": "Block", "body_name": "Block"}));
    run(&mut s, "solid.cylinder", json!({"radius": 10, "height": 30, "base": [30, 44, -5], "axis": "Z", "operation": "cut", "name": "Notch"}));
    s
}

fn try_delete(spline_top: bool, heal: bool) -> Result<(f64, f64, Value), String> {
    let mut s = notched_block(spline_top);
    let before = volume(&mut s, "Block");
    let r = s
        .execute("face.delete", &json!({"body": "Block", "faces": [[30, 34, 10]], "heal": heal}))
        .map_err(|e| e.to_string())?;
    let after = volume(&mut s, "Block");
    Ok((before, after, r))
}

#[test]
fn t6585_controls() {
    for (spline_top, heal) in [(false, true), (true, false)] {
        let out = try_delete(spline_top, heal);
        eprintln!("T6585 RESULT spline_top={spline_top} heal={heal}: {:?}", out.as_ref().map(|(b, a, _)| (b, a)));
    }
}

#[test]
fn t6585_spline_notch_heals() {
    let out = try_delete(true, true);
    eprintln!("T6585 RESULT spline_top=true heal=true: {:?}", out.as_ref().map(|(b, a, r)| (b, a, r["warning"].clone())));
    let (before, after, _) = out.expect("Delete Face with heal on the spline notch");
    assert!(after > before, "the notch should fill: {before} -> {after}");
}
