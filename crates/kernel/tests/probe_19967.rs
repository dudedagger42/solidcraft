use solidcore_record::{Loop2, Plane, Region2, Seg2, Vec2, Vec3};
use solidcraft_geom::prelude::*;
use solidcraft_kernel::{Body, BoolOp, boolean, chamfer, extrude, tangent_chain};

fn poly(pts: &[[f64; 2]]) -> Region2 {
    let n = pts.len();
    let segs = (0..n).map(|i| Seg2::Line { a: Vec2::new(pts[i][0], pts[i][1]), b: Vec2::new(pts[(i + 1) % n][0], pts[(i + 1) % n][1]) }).collect();
    Region2 { outer: Loop2 { segs }, holes: vec![] }
}

fn knee() -> Body {
    let side = poly(&[[0.0, 0.0], [10.0, 0.0], [10.0, 1.0], [9.531835411215479, 1.675561720794196], [6.0, 3.0], [4.0, 3.0], [0.4681645887845223, 1.675561720794196], [0.0, 1.0]]);
    let a = extrude(&Plane::YZ, &[side], 0.0, 5.0).unwrap().pop().unwrap();
    let outline = poly(&[
        [1.5, 0.0],
        [3.5, 0.0],
        [4.121267812518166, 0.48507125007266594],
        [5.0, 4.0],
        [5.0, 6.0],
        [4.121267812518166, 9.514928749927334],
        [3.5, 10.0],
        [1.5, 10.0],
        [0.8787321874818335, 9.514928749927334],
        [0.0, 6.0],
        [0.0, 4.0],
        [0.8787321874818335, 0.48507125007266594],
    ]);
    let b = extrude(&Plane::XY, &[outline], -1.0, 4.0).unwrap().pop().unwrap();
    boolean(&a, &b, BoolOp::Intersect).unwrap().unwrap()
}

fn block() -> Body {
    let l = |a: [f64; 2], b: [f64; 2]| Seg2::Line { a: Vec2::new(a[0], a[1]), b: Vec2::new(b[0], b[1]) };
    let (p, q): ([f64; 2], [f64; 2]) = ([3.995872981732775, 2.069540797824006], [3.325878449210181, 2.2222809320784087]);
    let segs = vec![
        l([2.5, -5.0], [2.5, -4.0]),
        l([2.5, -4.0], [3.7, -2.8]),
        l([3.7, -2.8], [4.5, -2.8]),
        l([4.5, -2.8], [4.5, 0.0]),
        Seg2::Arc { center: Vec2::new(0.0, 0.0), radius: 4.5, start: 0.0, sweep: p[1].atan2(p[0]) },
        l(p, q),
        l(q, [0.0, 0.0]),
        l([0.0, 0.0], [-q[0], q[1]]),
        l([-q[0], q[1]], [-p[0], p[1]]),
        Seg2::Arc { center: Vec2::new(0.0, 0.0), radius: 4.5, start: std::f64::consts::PI - p[1].atan2(p[0]), sweep: p[1].atan2(p[0]) },
        l([-4.5, 0.0], [-4.5, -2.8]),
        l([-4.5, -2.8], [-3.7, -2.8]),
        l([-3.7, -2.8], [-2.5, -4.0]),
        l([-2.5, -4.0], [-2.5, -5.0]),
        l([-2.5, -5.0], [2.5, -5.0]),
    ];
    extrude(&Plane::XY, &[Region2 { outer: Loop2 { segs }, holes: vec![] }], 0.0, 5.0).unwrap().pop().unwrap()
}

fn vol(b: &Body) -> f64 {
    b.mesh(&solidcraft_kernel::MeshTolerance::chord(0.001)).unwrap().measure().volume
}

#[test]
fn probe_case3() {
    let body = knee();
    eprintln!("knee vol {} validity {:?}", vol(&body), body.validity());
    let picks = [Vec3::new(4.5, 8.0, 2.25), Vec3::new(4.5, 2.0, 2.25), Vec3::new(0.5, 8.0, 2.25), Vec3::new(0.5, 2.0, 2.25)];
    for d in [0.01, 0.0169, 0.02, 0.1, 0.5] {
        match chamfer(&body, &picks, d) {
            Ok(m) => eprintln!("case3 all d {d}: ok vol {} validity {:?}", vol(&m), m.validity()),
            Err(e) => eprintln!("case3 all d {d}: ERR {e}"),
        }
    }
    for p in picks {
        for d in [0.1, 0.5] {
            match chamfer(&body, &[p], d) {
                Ok(m) => eprintln!("case3 {p:?} d {d}: ok vol {}", vol(&m)),
                Err(e) => eprintln!("case3 {p:?} d {d}: ERR {e}"),
            }
        }
    }
    for e in body.edges(0.001).unwrap() {
        eprintln!("edge {} mid {:?} len {}", e.index, e.mid, e.length);
    }
}

#[test]
fn probe_case4() {
    let body = block();
    eprintln!("block vol {} validity {:?}", vol(&body), body.validity());
    let a = tangent_chain(&body, &[Vec3::new(4.5, -1.4, 0.0)]).unwrap();
    let b = tangent_chain(&body, &[Vec3::new(2.660702759368145, 1.777824745662727, 0.0)]).unwrap();
    eprintln!("chain a {a:?}\nchain b {b:?}");
    let both: Vec<Vec3> = a.iter().chain(b.iter()).copied().collect();
    for d in [0.25, 0.3, 0.4, 0.5] {
        match chamfer(&body, &both, d) {
            Ok(m) => eprintln!("case4 both d {d}: ok vol {}", vol(&m)),
            Err(e) => eprintln!("case4 both d {d}: ERR {e}"),
        }
        let seq = chamfer(&body, &a, d).and_then(|m| chamfer(&m, &b, d));
        match seq {
            Ok(m) => eprintln!("case4 a-then-b d {d}: ok vol {}", vol(&m)),
            Err(e) => eprintln!("case4 a-then-b d {d}: ERR {e}"),
        }
        let only_arc = [Vec3::new(4.372, 1.065, 0.0)];
        match chamfer(&body, &[only_arc[0], b[0]], d) {
            Ok(m) => eprintln!("case4 arc+b d {d}: ok vol {}", vol(&m)),
            Err(e) => eprintln!("case4 arc+b d {d}: ERR {e}"),
        }
    }
}

#[test]
fn probe_case1_and_2() {
    let l = |a: [f64; 2], b: [f64; 2]| Seg2::Line { a: Vec2::new(a[0], a[1]), b: Vec2::new(b[0], b[1]) };
    let start = (-20.0f64).atan2(-78.75);
    let segs = vec![
        l([0.0, 0.0], [12.0, 0.0]),
        l([12.0, 0.0], [12.0, -24.0]),
        l([12.0, -24.0], [2.5, -24.0]),
        Seg2::Arc { center: Vec2::new(81.25, -4.0), radius: 81.25, start, sweep: -std::f64::consts::PI - start },
        l([0.0, -4.0], [0.0, 0.0]),
    ];
    let hull = extrude(&Plane::XZ, &[Region2 { outer: Loop2 { segs }, holes: vec![] }], 0.0, 9.0).unwrap().pop().unwrap();
    eprintln!("hull vol {}", vol(&hull));
    let first = chamfer(&hull, &tangent_chain(&hull, &[Vec3::new(0.0, 0.0, 2.0)]).unwrap(), 2.0);
    match first {
        Ok(m) => {
            eprintln!("case1 first ok vol {}", vol(&m));
            match chamfer(&m, &[Vec3::new(3.532, 1.0, 24.0)], 0.5) {
                Ok(n) => eprintln!("case1 second ok vol {} validity {:?}", vol(&n), n.validity()),
                Err(e) => eprintln!("case1 second ERR {e}"),
            }
        }
        Err(e) => eprintln!("case1 first ERR {e}"),
    }
    let bar = solidcraft_kernel::box_solid(Vec3::new(-2.0, -11.0, 0.0), Vec3::new(2.0, 0.0, 5.0)).unwrap();
    let neck = solidcraft_kernel::cylinder(Vec3::new(0.0, -15.0, 2.5), Vec3::Y, 1.5, 5.0).unwrap();
    let bar = boolean(&bar, &neck, BoolOp::Union).unwrap().unwrap();
    eprintln!("case2 bar vol {}", vol(&bar));
    for d in [0.49, 0.5, 0.51] {
        match chamfer(&bar, &[Vec3::new(2.0, -11.0, 2.5), Vec3::new(-2.0, -11.0, 2.5)], d) {
            Ok(m) => eprintln!("case2 d {d} ok vol {} validity {:?}", vol(&m), m.validity()),
            Err(e) => eprintln!("case2 d {d} ERR {e}"),
        }
    }
}
