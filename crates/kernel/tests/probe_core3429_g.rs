//! Probe for core#3429: which shell or edge makes the open-sheet chamfer refuse.

use solidcore_record::{Plane, Seg2, Vec2, Vec3};
use solidcraft_kernel::{Body, ChamferSide, chamfer, chamfer_sides, extrude_sheet};
use std::f64::consts::PI;

fn square(x: f64, y: f64, s: f64) -> Vec<Seg2> {
    let p = [Vec2::new(x, y), Vec2::new(x + s, y), Vec2::new(x + s, y + s), Vec2::new(x, y + s)];
    (0..4).map(|i| Seg2::Line { a: p[i], b: p[(i + 1) % 4] }).collect()
}

fn run(name: &str, body: &Body, pick: Vec3) {
    eprintln!("PROBE {name} unblended validity {:?}", body.validity());
    for d in [2.0, 5.0, 9.0, 20.0] {
        eprintln!("PROBE ---- {name} d {d} equal");
        let equal = chamfer(body, &[pick], d).map(|b| b.validity());
        eprintln!("PROBE {name} d {d} equal: {equal:?}");
        let sides = chamfer_sides(body, &[pick], d, ChamferSide::Distance(d), false).map(|b| b.validity());
        eprintln!("PROBE {name} d {d} sides: {sides:?}");
    }
}

#[test]
fn probe_core3429_g() {
    let circle = vec![
        Seg2::Arc { center: Vec2::new(35.0, 35.0), radius: 15.0, start: 0.0, sweep: PI },
        Seg2::Arc { center: Vec2::new(35.0, 35.0), radius: 15.0, start: PI, sweep: PI },
    ];
    let pick = Vec3::new(0.0, 0.0, 5.0);
    run("square+circle", &extrude_sheet(&Plane::XY, &[square(0.0, 0.0, 80.0), circle], 0.0, 10.0).unwrap(), pick);
    run("square+square", &extrude_sheet(&Plane::XY, &[square(0.0, 0.0, 80.0), square(120.0, 0.0, 20.0)], 0.0, 10.0).unwrap(), pick);
    let wall = vec![Seg2::Line { a: Vec2::new(120.0, 0.0), b: Vec2::new(120.0, 40.0) }];
    run("square+wall", &extrude_sheet(&Plane::XY, &[square(0.0, 0.0, 80.0), wall], 0.0, 10.0).unwrap(), pick);
    // One open chain: line, line, then a quarter arc, chamfering the line-line corner at the origin.
    let chain = vec![
        Seg2::Line { a: Vec2::new(60.0, 0.0), b: Vec2::new(0.0, 0.0) },
        Seg2::Line { a: Vec2::new(0.0, 0.0), b: Vec2::new(0.0, 60.0) },
        Seg2::Arc { center: Vec2::new(30.0, 60.0), radius: 30.0, start: PI, sweep: -PI / 2.0 },
    ];
    run("line-line-arc", &extrude_sheet(&Plane::XY, &[chain], 0.0, 10.0).unwrap(), pick);
}
