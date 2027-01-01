use super::*;

/// Curve `id` of sketch 1 as `sketch.inspect` shows it; the sketch must be solved.
fn curve(s: &mut Session, id: &str) -> Value {
    let sketch = run(s, "sketch.inspect", json!({"sketch": 1}));
    assert_eq!((&sketch["status"], &sketch["failing"]), (&json!("solved"), &json!([])), "{sketch}");
    sketch["curves"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap_or_else(|| panic!("no {id}: {sketch}")).clone()
}

/// Both ends of line `id` along `axis` (0: x, 1: y).
fn ends(s: &mut Session, id: &str, axis: usize) -> [f64; 2] {
    let line = curve(s, id);
    ["start_at", "end_at"].map(|end| line[end][axis].as_f64().unwrap())
}

fn change(s: &mut Session, name: &str, to: f64) {
    run(s, "parameters.change", json!({"name": name, "expression": format!("{to}")}));
}

fn line(s: &mut Session, id: &str, points: [[f64; 2]; 2]) {
    run(s, "sketch.line", json!({"ids": [id], "points": points}));
}

fn dimension(s: &mut Session, entities: [&str; 2], value: &str) {
    run(s, "sketch.dimension", json!({"entities": entities, "value": value}));
}

/// The offset of curve `of` by `distance`, to the side `towards` is on: what the command made.
fn offset(s: &mut Session, of: &str, distance: &str, towards: [f64; 2]) -> Value {
    run(s, "sketch.offset", json!({"curves": [of], "distance": distance, "side": towards}))["created"].clone()
}

/// Line `id` from the end of the line an offset `made`, held `along` an axis.
fn hang(s: &mut Session, id: &str, points: [[f64; 2]; 2], made: &Value, along: &str) {
    line(s, id, points);
    run(s, "sketch.constraint.coincident", json!({"a": format!("{id}.start"), "b": made["points"][1]}));
    run(s, &format!("sketch.constraint.{along}"), json!({"line": id}));
}

/// A plate `w` x 60 with a line at `h` (40) from x = 50 to its right side, and that line's offset 10 above.
fn plate() -> (Session, Value) {
    let mut s = Session::default();
    run(&mut s, "parameters.add", json!({"name": "w", "expression": "100"}));
    run(&mut s, "parameters.add", json!({"name": "h", "expression": "40"}));
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    run(&mut s, "sketch.rectangle.two_point", json!({"p0": [0, 0], "p1": [100, 60]}));
    run(&mut s, "sketch.dimension", json!({"entities": ["p1", "p2"], "value": "w"}));
    line(&mut s, "mid", [[50.0, 40.0], [100.0, 40.0]]);
    run(&mut s, "sketch.constraint.horizontal", json!({"line": "mid"}));
    run(&mut s, "sketch.constraint.coincident", json!({"a": "mid.end", "b": "l2"}));
    dimension(&mut s, ["mid.start", "l4"], "50");
    dimension(&mut s, ["mid.start", "l1"], "h");
    let above = offset(&mut s, "mid", "10", [75.0, 60.0]);
    (s, above)
}

/// #46006: an upright line hangs on the offset's end at the plate's right side, and another is held 9
/// mm inside it. The offset's end moves only when the offset is made again: in one step further than 9
/// mm it went past the inner line, which then stayed 9 mm outside.
#[test]
fn a_line_keeps_its_side_of_one_that_hangs_on_an_offsets_end() {
    for (inner, apart) in [(91.0, 9.0), (109.0, -9.0)] {
        let (mut s, above) = plate();
        hang(&mut s, "hangs", [[100.0, 50.0], [100.0, 20.0]], &above, "vertical");
        line(&mut s, "inner", [[inner, 45.0], [inner, 25.0]]);
        run(&mut s, "sketch.constraint.parallel", json!({"a": "inner", "b": "hangs"}));
        dimension(&mut s, ["inner.start", "hangs"], "9");
        for w in [85.0, 100.0, 70.0, 130.0, 100.0, 90.0] {
            change(&mut s, "w", w);
            for (id, x) in [("hangs", w), ("inner", w - apart)] {
                let at = ends(&mut s, id, 0);
                assert!(at.iter().all(|a| (a - x).abs() < 1e-6), "w {w}, {id}: {at:?}, not {x}");
            }
        }
    }
}

/// The same where the offset's distance changes, for a level line; a circle's offset in the same
/// sketch has the radius of its new distance after the way there.
#[test]
fn a_line_keeps_its_side_when_the_offsets_distance_changes() {
    let mut s = Session::default();
    run(&mut s, "parameters.add", json!({"name": "d", "expression": "10"}));
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    line(&mut s, "base", [[0.0, 0.0], [100.0, 0.0]]);
    run(&mut s, "sketch.constraint.fix", json!({"entities": ["base.start", "base.end"]}));
    run(&mut s, "sketch.circle.center", json!({"center": [200, 0], "radius": 30, "id": "round"}));
    run(&mut s, "sketch.constraint.fix", json!({"entities": ["round"]}));
    let above = offset(&mut s, "base", "d", [50.0, 40.0]);
    let outer = offset(&mut s, "round", "d", [290.0, 0.0]);
    hang(&mut s, "hangs", [[100.0, 10.0], [60.0, 10.0]], &above, "horizontal");
    line(&mut s, "over", [[80.0, 14.0], [65.0, 14.0]]);
    run(&mut s, "sketch.constraint.parallel", json!({"a": "over", "b": "hangs"}));
    dimension(&mut s, ["over.start", "hangs"], "4");
    for d in [25.0, 10.0, 40.0, 12.0] {
        change(&mut s, "d", d);
        for (id, y) in [("hangs", d), ("over", d + 4.0)] {
            let at = ends(&mut s, id, 1);
            assert!(at.iter().all(|a| (a - y).abs() < 1e-6), "d {d}, {id}: {at:?}, not {y}");
        }
        let radius = curve(&mut s, outer["curves"][0].as_str().unwrap())["radius"].as_f64().unwrap();
        assert!((radius - 30.0 - d).abs() < 1e-6, "d {d}: {radius}");
    }
}

/// A line whose held end is passed by the offset's end comes end for end: the one beside it is on the
/// same side as before and stays there.
#[test]
fn a_line_beside_one_that_turns_end_for_end_stays() {
    let (mut s, above) = plate();
    hang(&mut s, "hangs", [[100.0, 50.0], [100.0, 20.0]], &above, "vertical");
    dimension(&mut s, ["hangs.end", "l1"], "20");
    line(&mut s, "inner", [[91.0, 45.0], [91.0, 25.0]]);
    run(&mut s, "sketch.constraint.vertical", json!({"line": "inner"}));
    dimension(&mut s, ["inner.start", "hangs"], "9");
    for h in [3.0, 40.0] {
        change(&mut s, "h", h);
        let hangs = ends(&mut s, "hangs", 1);
        assert!((hangs[0] - h - 10.0).abs() < 1e-6 && (hangs[1] - 20.0).abs() < 1e-6, "h {h}: {hangs:?}");
        let at = ends(&mut s, "inner", 0);
        assert!(at.iter().all(|a| (a - 91.0).abs() < 1e-6), "h {h}: {at:?}");
    }
}
