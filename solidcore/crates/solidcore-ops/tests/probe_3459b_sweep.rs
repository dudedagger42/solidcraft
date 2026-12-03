//! PROBE ONLY (never a PR): chamfer size sweeps on cross-hole stand-ins (solidcore#3459 part B),
//! run on #25697's head and on the chamfer fix to compare what builds.
#![allow(
    clippy::disallowed_methods,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::expect_used,
    dead_code
)]

mod common;

use common::*;

use solidcore::topology::edge;
use solidcore_ops::affine::{rotation, then, translation};
use solidcore_ops::boolean::boolean;
use solidcore_ops::{
    blend, make_box, make_cylinder, Blend, Body, BooleanOp, CheckLevel, Corners, Error,
};

fn seam_angle(b: &Body) -> f64 {
    let (k, mut brep) = kernel_copy(b);
    let seams: Vec<_> = brep
        .edge_list()
        .to_vec()
        .into_iter()
        .filter(|&e| {
            edge::faces(&brep, e, None).unwrap().len() == 1
                && edge::is_seam(&k, &mut brep, e).unwrap()
        })
        .collect();
    let e = seams[0];
    let interval = brep.edge(e).unwrap().interval;
    let mid = edge::curve(&brep, e)
        .unwrap()
        .unwrap()
        .evaluate_point(&k, 0.5 * (interval.min() + interval.max()))
        .unwrap();
    mid.y.atan2(mid.x).to_degrees()
}

fn seam_at(b: Body, seam: f64) -> Body {
    let turn = (seam - seam_angle(&b)).to_radians();
    b.transform(&rotation([0.0; 3], [0.0, 0.0, 1.0], turn).unwrap())
        .unwrap();
    b
}

fn edge_within(b: &Body, p: [f64; 3]) -> usize {
    let (k, brep) = kernel_copy(b);
    let q = solidcore::Vec3::new(p[0], p[1], p[2]);
    let d: Vec<f64> = brep
        .edge_list()
        .iter()
        .map(|&e| {
            solidcore::query::api_queries::edge_closest_point(&k, &brep, e, q)
                .unwrap()
                .closest
                .distance
        })
        .collect();
    let (i, m) = d.iter().enumerate().min_by(|a, z| a.1.total_cmp(z.1)).unwrap();
    assert!(*m < 1e-6, "no edge through {p:?}: {m}");
    i
}

fn x_pin_seams(y: f64, pin_seam: f64, hole_seam: f64) -> (Body, Vec<usize>) {
    let block = make_box([-20.0, -15.0, -15.0], [20.0, 30.0, 30.0]).unwrap();
    let pin = seam_at(make_cylinder([0.0; 3], 2.5, 20.0).unwrap(), pin_seam);
    let lay = rotation([0.0; 3], [0.0, 1.0, 0.0], std::f64::consts::FRAC_PI_2).unwrap();
    let map = then(&lay, &translation([-5.0, 0.0, 0.0]).unwrap()).unwrap();
    pin.transform(&map).unwrap();
    let joined = boolean(block, pin, BooleanOp::Union).unwrap().unwrap();
    let hole = seam_at(make_cylinder([0.0, 0.0, -5.0], 1.0, 10.0).unwrap(), hole_seam);
    hole.transform(&translation([10.0, y, 0.0]).unwrap())
        .unwrap();
    let b = boolean(joined, hole, BooleanOp::Subtract).unwrap().unwrap();
    let mut edges = Vec::new();
    for at in [45.0_f64, -70.0] {
        let (x, yy) = (10.0 + at.to_radians().cos(), y + at.to_radians().sin());
        if yy.abs() >= 2.5 {
            continue;
        }
        let e = edge_within(&b, [x, yy, (6.25 - yy * yy).sqrt()]);
        if !edges.contains(&e) {
            edges.push(e);
        }
    }
    (b, edges)
}

fn plate_pin() -> (Body, Vec<usize>) {
    let plate = make_box([0.0; 3], [160.0, 100.0, 10.0]).unwrap();
    let pin = seam_at(make_cylinder([0.0; 3], 2.5, 20.0).unwrap(), -90.0);
    let lay = rotation([0.0; 3], [1.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2).unwrap();
    let map = then(&lay, &translation([82.0, 0.0, 4.0]).unwrap()).unwrap();
    pin.transform(&map).unwrap();
    let joined = boolean(plate, pin, BooleanOp::Union).unwrap().unwrap();
    let r = 1.0198;
    let hole = seam_at(make_cylinder([0.0, 0.0, -5.0], r, 20.0).unwrap(), 180.0);
    hole.transform(&translation([81.4, -10.2, 0.0]).unwrap())
        .unwrap();
    let b = boolean(joined, hole, BooleanOp::Subtract).unwrap().unwrap();
    let x = 81.4 + r - 82.0;
    let i = edge_within(&b, [81.4 + r, -10.2, 4.0 + (6.25 - x * x).sqrt()]);
    (b, vec![i])
}

fn sweep(name: &str, make: impl Fn() -> (Body, Vec<usize>)) {
    all_fixes();
    for i in 2..=32 {
        let d = f64::from(i) * 0.05;
        let (b, e) = make();
        let what = match blend(&b, Blend::Chamfer, &e, &[d], &[], Corners::Filled) {
            Ok(_) => {
                if b.check(CheckLevel::All).unwrap().is_valid() {
                    "built".to_string()
                } else {
                    "built-invalid".to_string()
                }
            }
            Err(Error::TooLarge { size, kind, .. }) => format!("refused {kind:?} {size:.6}"),
            Err(e) => {
                let s = format!("{e:?}");
                if s.contains("Corner Edge") {
                    "fail-1001-corner".into()
                } else if s.contains("Unable to Compute") {
                    "fail-1001-surface".into()
                } else {
                    format!("fail {}", s.chars().take(80).collect::<String>())
                }
            }
        };
        eprintln!("SW {name} d={d:.2} {what}");
    }
}

#[test]
fn sw_off() {
    sweep("off", || x_pin_seams(0.8, -90.0, 180.0));
}
#[test]
fn sw_centred() {
    sweep("centred", || x_pin_seams(0.0, -90.0, 180.0));
}
#[test]
fn sw_plate() {
    sweep("plate", plate_pin);
}
#[test]
fn sw_off_hole_seam_90() {
    sweep("off_h90", || x_pin_seams(0.8, -90.0, 90.0));
}
#[test]
fn sw_off_pin_seam_top() {
    sweep("off_p180", || x_pin_seams(0.8, 180.0, 180.0));
}
#[test]
fn sw_y04() {
    sweep("y04", || x_pin_seams(0.4, -90.0, 180.0));
}
#[test]
fn sw_y12() {
    sweep("y12", || x_pin_seams(1.2, -90.0, 180.0));
}
