//! core#3429: a chamfer on a corner of an open square tube that shares its sheet body with a
//! separate circular tube, through the three chamfer entry points.

use solidcore_record::{Plane, Seg2, Vec2, Vec3};
use solidcraft_kernel::{Body, ChamferSide, chamfer, chamfer_sides, chamfer_sides_carrying_face, extrude_sheet};
use std::f64::consts::PI;

fn tubes() -> Body {
    let p = [Vec2::new(0.0, 0.0), Vec2::new(80.0, 0.0), Vec2::new(80.0, 80.0), Vec2::new(0.0, 80.0)];
    let square = (0..4).map(|i| Seg2::Line { a: p[i], b: p[(i + 1) % 4] }).collect();
    let circle = vec![
        Seg2::Arc { center: Vec2::new(35.0, 35.0), radius: 15.0, start: 0.0, sweep: PI },
        Seg2::Arc { center: Vec2::new(35.0, 35.0), radius: 15.0, start: PI, sweep: PI },
    ];
    extrude_sheet(&Plane::XY, &[square, circle], 0.0, 10.0).unwrap()
}

#[test]
fn a_corner_chamfer_beside_a_separate_circular_tube_builds() {
    let body = tubes();
    let pick = [Vec3::new(0.0, 0.0, 5.0)];
    let faces = body.faces(0.01).unwrap().len();
    let open = body.validity();
    for d in [2.0, 5.0, 9.0, 20.0] {
        let made = [
            ("equal", chamfer(&body, &pick, d)),
            ("two distances", chamfer_sides(&body, &pick, d, ChamferSide::Distance(d), false)),
            ("carrying", chamfer_sides_carrying_face(&body, &pick, d, ChamferSide::Distance(d), false)),
        ];
        for (how, made) in made {
            let made = made.unwrap_or_else(|e| panic!("{how} {d}: {e}"));
            assert_eq!(made.validity(), open, "{how} {d}");
            assert_eq!(made.faces(0.01).unwrap().len(), faces + 1, "{how} {d}");
        }
    }
    let too_large = chamfer(&body, &pick, 85.0).map(|_| ()).unwrap_err().to_string();
    assert!(!too_large.contains("1005"), "{too_large}");
}
