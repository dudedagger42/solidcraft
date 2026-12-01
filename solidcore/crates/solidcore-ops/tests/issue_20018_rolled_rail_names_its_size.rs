//! #20018: a round whose rail is rolled over a smooth edge of its face, the whole length, and
//! is then not proved to lie on the face beyond, is refused as larger than its faces allow. The
//! refusal named no size, so the app could not say which radius fits.
//!
//! The body is the L step of `tangent_rollover.rs`, swept 10 along z: a wall x = 0 standing on
//! a strip y = 0 that is `W` wide, then a cliff x = `W` down to y = -5. The cliff's rim is
//! rounded `R1` first, which leaves the strip flat for `A = W - R1` and runs it on tangentially
//! into the rim's round. A notch 0.1 long in z is then cut into the rim's round alone, between
//! two of the sections the rollover is proposed from. The wall's foot rounded past `A` rolls
//! its rail onto the rim's round, and there the rail crosses the notch.

#![allow(clippy::disallowed_methods)] // closed-form oracle, not ops geometry
#![allow(clippy::unwrap_used, clippy::panic)] // test

#[path = "../../solidcore/tests/support/solidcraft_fixes.rs"]
mod solidcraft_fixes;

mod common;

use std::f64::consts::PI;

use common::edge_at;
use solidcore_ops::blend::{blend, Blend, Corners};
use solidcore_ops::boolean::boolean;
use solidcore_ops::{make_box, session, Body, BooleanOp, CheckLevel, Error, RoomReason};

const LENGTH: f64 = 10.0;
const W: f64 = 3.0;
const R1: f64 = 2.0;
const A: f64 = W - R1;

/// The step with its rim rounded and the notch cut, and its volume before the foot's round.
fn notched_step() -> (Body, f64) {
    let base = make_box([-10.0, -5.0, 0.0], [10.0 + W, 5.0, LENGTH]).unwrap();
    let wall = make_box([-10.0, 0.0, 0.0], [10.0, 10.0, LENGTH]).unwrap();
    let b = boolean(base, wall, BooleanOp::Union).unwrap().unwrap();
    let rim = edge_at(&b, [W, 0.0, LENGTH / 2.0]);
    blend(&b, Blend::Round, &[rim], &[R1], &[], Corners::Filled).unwrap();
    // x 1.2 to 1.9 lies on the rim's round only (the flat ends at A = 1); z 5.26 to 5.36 lies
    // between the sections at 5 and 5.625
    let notch = make_box([1.2, -0.6, 5.26], [0.7, 1.1, 0.1]).unwrap();
    let b = boolean(b, notch, BooleanOp::Subtract).unwrap().unwrap();
    assert!(b.check(CheckLevel::All).unwrap().is_valid());
    let v = b.volume(1e-9).unwrap();
    (b, v)
}

/// SolidCraft's fix set (`solidcraft_fixes.rs`), or none, solidcore's default.
fn fixes(corpus: bool) {
    if corpus {
        session::set_thread_fixes(solidcraft_fixes::solidcraft_fix_names()).unwrap();
    } else {
        session::set_thread_fixes(std::iter::empty::<&str>()).unwrap();
    }
}

fn round_foot(b: &Body, r: f64) -> Result<(), Error> {
    let foot = edge_at(b, [0.0, 0.0, LENGTH / 2.0]);
    blend(b, Blend::Round, &[foot], &[r], &[], Corners::Filled).map(|_| ())
}

/// Rolled onto the rim's round, the rail crosses the notch, so it is refused as its rail
/// leaving its face, naming the largest radius whose rails stay on their own faces: the flat's
/// width `A`, less the fit margin. That radius builds, the ball on the flat alone, adding its
/// quarter-square spandrel along the wall. With SolidCraft's fix set and with none.
#[test]
fn a_rolled_rail_not_on_the_face_beyond_names_the_size_that_fits() {
    for (corpus, r) in [(true, 1.5), (true, 2.0), (true, 2.5), (false, 2.0)] {
        fixes(corpus);
        let (b, _) = notched_step();
        let size = match round_foot(&b, r) {
            Err(Error::TooLarge {
                size,
                why: Some(RoomReason::RailLeavesFace),
                ..
            }) => size,
            other => panic!("corpus {corpus} r {r}: {other:?}"),
        };
        assert!(size > A - 1e-3 && size < A, "corpus {corpus} r {r}: named {size}");
        let (b, before) = notched_step();
        round_foot(&b, size).unwrap_or_else(|err| panic!("corpus {corpus} r {r} at {size}: {err:?}"));
        let report = b.check(CheckLevel::All).unwrap();
        assert!(report.is_valid(), "corpus {corpus} r {r} at {size}: {report}");
        let expected = before + LENGTH * size * size * (1.0 - PI / 4.0);
        let v = b.volume(1e-9).unwrap();
        assert!(
            (v - expected).abs() < 1e-6,
            "corpus {corpus} r {r} at {size}: volume {v}, expected {expected}"
        );
    }
}

#[test]
fn probe_20018() {
    for corpus in [true, false] {
        for r in [0.9, 1.5, 2.0, 2.5] {
            fixes(corpus);
            let (b, _) = notched_step();
            let got = round_foot(&b, r);
            let valid = got.is_ok() && b.check(CheckLevel::All).unwrap().is_valid();
            eprintln!("PROBE20018 corpus {corpus} r {r}: {got:?} valid {valid}");
        }
    }
}

fn wedge() -> Body {
    let b = make_box([-4.0, -10.0, 0.0], [14.0, 20.0, 5.0]).unwrap();
    let e = edge_at(&b, [-4.0, 0.0, 5.0]);
    blend(&b, Blend::Round, &[e], &[4.0], &[], Corners::Filled).unwrap();
    let cut = make_box([-5.0, -11.0, -1.0], [2.0, 22.0, 7.0]).unwrap();
    let b = boolean(b, cut, BooleanOp::Subtract).unwrap().unwrap();
    let s = 0.5_f64.sqrt();
    let tool = make_box([0.0, -20.0, -1.0], [20.0, 21.0, 7.0]).unwrap();
    tool.transform(&[
        [s, -s, 0.0, 0.0],
        [s, s, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ])
    .unwrap();
    let b = boolean(b, tool, BooleanOp::Subtract).unwrap().unwrap();
    assert!(b.check(CheckLevel::All).unwrap().is_valid());
    b
}

fn wedge_edges(b: &Body, with_e0: bool) -> Vec<usize> {
    let mut picks = vec![
        [0.35355339059327373, 0.35355339059327373, 5.0],
        [4.242640687119285, -2.8284271247461903, 5.0],
    ];
    if with_e0 {
        picks.insert(0, [-1.5, -1.5, 1.0 + 13.75_f64.sqrt()]);
    }
    picks.iter().map(|&p| edge_at_within(b, p)).collect()
}

fn edge_at_within(b: &Body, p: [f64; 3]) -> usize {
    use solidcore::query::api_queries::edge_closest_point;
    let (k, brep) = common::kernel_copy(b);
    let q = solidcore::Vec3::new(p[0], p[1], p[2]);
    brep.edge_list()
        .iter()
        .position(|&e| edge_closest_point(&k, &brep, e, q).unwrap().closest.distance < 1e-6)
        .unwrap_or_else(|| panic!("no edge at {p:?}"))
}

#[test]
fn probe_20018_wedge() {
    for corpus in [true, false] {
        for with_e0 in [true, false] {
            for r in [0.9, 1.2, 1.5] {
                fixes(corpus);
                let b = wedge();
                let edges = wedge_edges(&b, with_e0);
                let got = blend(&b, Blend::Round, &edges, &vec![r; edges.len()], &[], Corners::Filled)
                    .map(|_| ());
                let valid = got.is_ok() && b.check(CheckLevel::All).unwrap().is_valid();
                eprintln!("WEDGE corpus {corpus} e0 {with_e0} r {r}: {got:?} valid {valid}");
            }
        }
    }
}

fn tilted_cap(ls: f64, m: f64) -> Body {
    let b = make_box([-4.0, -10.0, 0.0], [4.0 + ls, 10.0, 20.0]).unwrap();
    let e = edge_at(&b, [-4.0, 0.0, 5.0]);
    blend(&b, Blend::Round, &[e], &[4.0], &[], Corners::Filled).unwrap();
    let cut = make_box([-5.0, -11.0, -1.0], [2.0, 12.0, 22.0]).unwrap();
    let b = boolean(b, cut, BooleanOp::Subtract).unwrap().unwrap();
    let n = (1.0 + m * m).sqrt();
    let tool = make_box([-30.0, -30.0, 0.0], [60.0, 60.0, 30.0]).unwrap();
    tool.transform(&[
        [1.0 / n, 0.0, -m / n, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [m / n, 0.0, 1.0 / n, 0.0],
        [0.0, 0.0, 8.0, 1.0],
    ])
    .unwrap();
    let b = boolean(b, tool, BooleanOp::Subtract).unwrap().unwrap();
    assert!(b.check(CheckLevel::All).unwrap().is_valid());
    b
}

#[test]
fn probe_20018_tilted_cap() {
    let (ls, m): (f64, f64) = (1.0, 1.0);
    let onset = ls * (1.0 + m * m).sqrt() / m;
    let fs = [ls / 2.0, 0.0, 8.0 - m * ls / 2.0];
    let fp = [ls, -5.0, 8.0 - m * ls];
    let fc = [-1.5, -4.0 + 13.75_f64.sqrt(), 8.0 + 1.5 * m];
    for corpus in [true, false] {
        for (name, picks) in [
            ("fs", vec![fs]),
            ("fc+fs", vec![fc, fs]),
            ("fs+fp", vec![fs, fp]),
            ("fc+fs+fp", vec![fc, fs, fp]),
        ] {
            for f in [0.7, 1.15, 1.4] {
                let r = onset * f;
                fixes(corpus);
                let b = tilted_cap(ls, m);
                let edges: Vec<usize> = picks.iter().map(|&p| edge_at_within(&b, p)).collect();
                let got = blend(&b, Blend::Round, &edges, &vec![r; edges.len()], &[], Corners::Filled)
                    .map(|_| ());
                let valid = got.is_ok() && b.check(CheckLevel::All).unwrap().is_valid();
                eprintln!("TILT corpus {corpus} {name} r {r:.4} ({f}x onset): {got:?} valid {valid}");
            }
        }
    }
}

fn cut_half_space(b: Body, at: [f64; 3], n: [f64; 3]) -> Body {
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let n = [n[0] / l, n[1] / l, n[2] / l];
    let a = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let d = a[0] * n[0] + a[1] * n[1] + a[2] * n[2];
    let u = [a[0] - d * n[0], a[1] - d * n[1], a[2] - d * n[2]];
    let ul = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
    let u = [u[0] / ul, u[1] / ul, u[2] / ul];
    let v = [
        n[1] * u[2] - n[2] * u[1],
        n[2] * u[0] - n[0] * u[2],
        n[0] * u[1] - n[1] * u[0],
    ];
    let tool = make_box([-200.0, -200.0, 0.0], [400.0, 400.0, 200.0]).unwrap();
    tool.transform(&[
        [u[0], u[1], u[2], 0.0],
        [v[0], v[1], v[2], 0.0],
        [n[0], n[1], n[2], 0.0],
        [at[0], at[1], at[2], 1.0],
    ])
    .unwrap();
    boolean(b, tool, BooleanOp::Subtract).unwrap().unwrap()
}

fn round_at(b: &Body, p: [f64; 3], r: f64) {
    let e = edge_at_within(b, p);
    blend(b, Blend::Round, &[e], &[r], &[], Corners::Filled).unwrap();
}

/// A block whose corner strip S (a plane) runs on tangentially into a round C, and whose cap's
/// edge with the strip is rounded R15 into a sloped face, so the cap's rim crosses S obliquely.
fn strip_and_rounded_cap(c_r: f64, zc: f64) -> Body {
    let b = make_box([-30.0, 0.0, -50.0], [60.0, 20.0, 100.0]).unwrap();
    let b = cut_half_space(b, [22.0, 0.0, 50.0], [4.5, 0.0, 8.0]);
    let b = cut_half_space(b, [0.0, 0.0, zc], [0.0, -3.0, 1.0]);
    round_at(&b, [0.0, 0.0, zc], 15.0);
    round_at(&b, [22.0, 10.0, 50.0], 2.0);
    round_at(&b, [30.0, 10.0, 45.5], c_r);
    assert!(b.check(CheckLevel::All).unwrap().is_valid());
    b
}

#[test]
fn probe_20018_strip_cap() {
    for (c_r, zc) in [(12.0, 46.6), (12.0, 46.77), (12.0, 46.9)] {
        fixes(true);
        let b = strip_and_rounded_cap(c_r, zc);
        let seed = edge_at_within(&b, [30.0, 0.0, 0.0]);
        let chain = solidcore_ops::tangent_chain(&b, None, &[seed], &[], 0.5_f64.to_radians()).unwrap();
        eprintln!("STRIP c_r {c_r} chain {} edges", chain.members.len());
        for corpus in [true] {
            for r in [0.8, 1.0, 1.2, 1.4, 1.7, 2.0, 2.5] {
                fixes(corpus);
                let b = strip_and_rounded_cap(c_r, zc);
                let seed = edge_at_within(&b, [30.0, 0.0, 0.0]);
                let chain =
                    solidcore_ops::tangent_chain(&b, None, &[seed], &[], 0.5_f64.to_radians()).unwrap();
                let n = chain.members.len();
                let got = blend(&b, Blend::Round, &chain.members, &vec![r; n], &[], Corners::Filled)
                    .map(|_| ());
                let valid = got.is_ok() && b.check(CheckLevel::All).unwrap().is_valid();
                eprintln!("STRIP c_r {c_r} zc {zc} corpus {corpus} r {r}: {got:?} valid {valid}");
            }
        }
    }
}
