//! Probe for core#3429: a two-distance chamfer on a corner edge of an open square tube (a
//! surface extrude), with or without a round on the opposite corner.

use solidcore_record::{Loop2, Plane, Region2, Seg2, Vec2, Vec3};
use solidcraft_kernel::{Body, ChamferSide, chamfer, chamfer_sides, chamfer_sides_carrying_face, extrude, extrude_sheet, fillet};

fn square() -> Vec<Seg2> {
    let p = [Vec2::new(0.0, 0.0), Vec2::new(80.0, 0.0), Vec2::new(80.0, 80.0), Vec2::new(0.0, 80.0)];
    (0..4).map(|i| Seg2::Line { a: p[i], b: p[(i + 1) % 4] }).collect()
}

fn run(name: &str, body: &Body) {
    let pick = [Vec3::new(0.0, 0.0, 5.0)];
    for d in [2.0, 5.0, 9.0, 20.0] {
        let two = chamfer_sides(body, &pick, d, ChamferSide::Distance(d), false).map(|b| b.validity().is_empty());
        let carry = chamfer_sides_carrying_face(body, &pick, d, ChamferSide::Distance(d), false).map(|b| b.validity().is_empty());
        let equal = chamfer(body, &pick, d).map(|b| b.validity().is_empty());
        println!("PROBE {name} d {d}: sides {two:?} | carrying {carry:?} | equal {equal:?}");
    }
}

#[test]
fn probe_core3429_open_tube() {
    let sheet = extrude_sheet(&Plane::XY, &[square()], 0.0, 10.0).unwrap();
    run("sheet", &sheet);
    match fillet(&sheet, &[Vec3::new(80.0, 80.0, 5.0)], 15.0) {
        Ok(rounded) => run("sheet+r15", &rounded),
        Err(e) => println!("PROBE sheet+r15 fillet ERR {e}"),
    }
    let solid = extrude(&Plane::XY, &[Region2 { outer: Loop2 { segs: square() }, holes: vec![] }], 0.0, 10.0).unwrap().pop().unwrap();
    run("solid", &solid);
    let circle = vec![
        Seg2::Arc { center: Vec2::new(35.0, 35.0), radius: 15.0, start: 0.0, sweep: std::f64::consts::PI },
        Seg2::Arc { center: Vec2::new(35.0, 35.0), radius: 15.0, start: std::f64::consts::PI, sweep: std::f64::consts::PI },
    ];
    let two = extrude_sheet(&Plane::XY, &[square(), circle], 0.0, 10.0).unwrap();
    println!("PROBE two-shell sheet: faces {:?} validity {:?}", two.faces(0.01).map(|f| f.len()), two.validity());
    run("two-shell", &two);
}
