//! PROBE ONLY (never a PR): chamfers on a cross hole's opening (solidcore#3459 part B).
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
use solidcore_ops::{blend, make_box, make_cylinder, Blend, Body, BooleanOp, CheckLevel, Corners};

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
    assert_eq!(seams.len(), 1, "one seam edge");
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

fn edge_near(b: &Body, p: [f64; 3]) -> usize {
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
    let (i, m) = d
        .iter()
        .enumerate()
        .min_by(|a, z| a.1.total_cmp(z.1))
        .unwrap();
    assert!(*m < 1e-6, "no edge through {p:?}: {m}");
    let (_, brep) = kernel_copy(b);
    if !edge::is_closed(&brep, brep.edge_list()[i]).unwrap() {
        eprintln!("NOTE edge through {p:?} is not closed");
    }
    i
}

/// #25697's X-pin (gen.py base(y)): block, pin r 2.5 along +X, hole r 1 at (10, y).
pub fn x_pin(y: f64) -> (Body, usize) {
    let block = make_box([-20.0, -15.0, -15.0], [20.0, 30.0, 30.0]).unwrap();
    let pin = seam_at(make_cylinder([0.0; 3], 2.5, 20.0).unwrap(), -90.0);
    let lay = rotation([0.0; 3], [0.0, 1.0, 0.0], std::f64::consts::FRAC_PI_2).unwrap();
    let map = then(&lay, &translation([-5.0, 0.0, 0.0]).unwrap()).unwrap();
    pin.transform(&map).unwrap();
    let joined = boolean(block, pin, BooleanOp::Union).unwrap().unwrap();
    let hole = seam_at(make_cylinder([0.0, 0.0, -5.0], 1.0, 10.0).unwrap(), 180.0);
    hole.transform(&translation([10.0, y, 0.0]).unwrap())
        .unwrap();
    let b = boolean(joined, hole, BooleanOp::Subtract).unwrap().unwrap();
    let e = edge_near(&b, [11.0, y, (6.25 - y * y).sqrt()]);
    (b, e)
}

/// Stand-in A: plate 160 x 100 x 10, pin r 2.5 along -Y from (82, 0, 4) 20 long (seam turned
/// to its underside), vertical hole r 1.0198 at (81.4, -10.2); the top opening.
pub fn stand_in_a() -> (Body, usize) {
    let plate = make_box([0.0; 3], [160.0, 100.0, 10.0]).unwrap();
    // about +Z, seam at -90 (-Y); laid +Z -> -Y about +X: -Y -> -Z, the underside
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
    let e = edge_near(&b, [81.4 + r, -10.2, 4.0 + (6.25 - x * x).sqrt()]);
    (b, e)
}

pub fn chamfer(name: &str, make: fn() -> (Body, usize), d: f64) -> String {
    let (b, e) = make();
    let t = std::time::Instant::now();
    let got = blend(&b, Blend::Chamfer, &[e], &[d], &[], Corners::Filled);
    let secs = t.elapsed().as_secs_f64();
    let what = match got {
        Ok(_) => {
            let ok = b.check(CheckLevel::All).unwrap().is_valid();
            format!("BUILDS valid={ok}")
        }
        Err(e) => {
            let s = format!("{e} | {e:?}");
            s.chars().take(260).collect()
        }
    };
    let line = format!("RES {name} d={d}: {what} ({secs:.1}s)");
    eprintln!("{line}");
    line
}

fn b_centred() -> (Body, usize) {
    x_pin(0.0)
}
fn b_off() -> (Body, usize) {
    x_pin(0.8)
}

#[test]
fn rep_a_0_3() {
    all_fixes();
    chamfer("a", stand_in_a, 0.3);
}
#[test]
fn rep_a_0_34() {
    all_fixes();
    chamfer("a", stand_in_a, 0.34);
}
#[test]
fn rep_a_0_36() {
    all_fixes();
    chamfer("a", stand_in_a, 0.36);
}
#[test]
fn rep_a_0_4() {
    all_fixes();
    chamfer("a", stand_in_a, 0.4);
}
#[test]
fn rep_a_0_5() {
    all_fixes();
    chamfer("a", stand_in_a, 0.5);
}
#[test]
fn rep_a_0_8() {
    all_fixes();
    chamfer("a", stand_in_a, 0.8);
}
#[test]
fn rep_a_0_87() {
    all_fixes();
    chamfer("a", stand_in_a, 0.87);
}
#[test]
fn rep_a_0_9() {
    all_fixes();
    chamfer("a", stand_in_a, 0.9);
}
#[test]
fn rep_a_1_0() {
    all_fixes();
    chamfer("a", stand_in_a, 1.0);
}
#[test]
fn rep_bc_0_3() {
    all_fixes();
    chamfer("bc", b_centred, 0.3);
}
#[test]
fn rep_bc_0_34() {
    all_fixes();
    chamfer("bc", b_centred, 0.34);
}
#[test]
fn rep_bc_0_36() {
    all_fixes();
    chamfer("bc", b_centred, 0.36);
}
#[test]
fn rep_bc_0_4() {
    all_fixes();
    chamfer("bc", b_centred, 0.4);
}
#[test]
fn rep_bc_0_5() {
    all_fixes();
    chamfer("bc", b_centred, 0.5);
}
#[test]
fn rep_bc_0_8() {
    all_fixes();
    chamfer("bc", b_centred, 0.8);
}
#[test]
fn rep_bc_0_87() {
    all_fixes();
    chamfer("bc", b_centred, 0.87);
}
#[test]
fn rep_bc_0_9() {
    all_fixes();
    chamfer("bc", b_centred, 0.9);
}
#[test]
fn rep_bc_1_0() {
    all_fixes();
    chamfer("bc", b_centred, 1.0);
}
#[test]
fn rep_boff_0_3() {
    all_fixes();
    chamfer("boff", b_off, 0.3);
}
#[test]
fn rep_boff_0_34() {
    all_fixes();
    chamfer("boff", b_off, 0.34);
}
#[test]
fn rep_boff_0_36() {
    all_fixes();
    chamfer("boff", b_off, 0.36);
}
#[test]
fn rep_boff_0_4() {
    all_fixes();
    chamfer("boff", b_off, 0.4);
}
#[test]
fn rep_boff_0_5() {
    all_fixes();
    chamfer("boff", b_off, 0.5);
}
#[test]
fn rep_boff_0_8() {
    all_fixes();
    chamfer("boff", b_off, 0.8);
}
#[test]
fn rep_boff_0_87() {
    all_fixes();
    chamfer("boff", b_off, 0.87);
}
#[test]
fn rep_boff_0_9() {
    all_fixes();
    chamfer("boff", b_off, 0.9);
}
#[test]
fn rep_boff_1_0() {
    all_fixes();
    chamfer("boff", b_off, 1.0);
}

fn probe(name: &str, make: fn() -> (Body, usize), d: f64) {
    all_fixes();
    std::env::set_var("PROBE_CD", "1");
    eprintln!("==== PROBE {name} d={d}");
    chamfer(name, make, d);
}
#[test]
fn probe_boff_0_3() {
    probe("boff", b_off, 0.3);
}
#[test]
fn probe_boff_0_306() {
    probe("boff", b_off, 0.306);
}
#[test]
fn probe_boff_0_34() {
    probe("boff", b_off, 0.34);
}
#[test]
fn probe_boff_0_36() {
    probe("boff", b_off, 0.36);
}
#[test]
fn probe_boff_0_4() {
    probe("boff", b_off, 0.4);
}
#[test]
fn probe_boff_0_5() {
    probe("boff", b_off, 0.5);
}
#[test]
fn probe_a_0_9() {
    probe("a", stand_in_a, 0.9);
}
#[test]
fn probe_a_1_0() {
    probe("a", stand_in_a, 1.0);
}
#[test]
fn probe_bc_0_8() {
    probe("bc", b_centred, 0.8);
}
#[test]
fn probe_bc_1_0() {
    probe("bc", b_centred, 1.0);
}
#[test]
fn probe_boff_0_8() {
    probe("boff", b_off, 0.8);
}
#[test]
fn probe_boff_0_87() {
    probe("boff", b_off, 0.87);
}
