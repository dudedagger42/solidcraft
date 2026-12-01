//! #20018: a round whose rail is rolled over a smooth edge of its face, the whole length of its
//! edge, and then comes back over that edge past the edge's end, is refused as larger than its
//! faces allow. The refusal named no size, so the app could not say which radius fits.
//!
//! The body is a block whose corner is cut to a strip S, the strip run on tangentially into a
//! round C (radius 12) along a smooth edge T. The cap's edge is cut to a 1:3 slope and rounded
//! R15, so the cap's rim crosses S obliquely next to T. The cap's rim is then rounded along its
//! tangent chain. Its short edge between S and the cap's round starts at T's end: past a radius
//! the ball's contact lies over T on all of it, and the rail is rolled onto C; past the edge's
//! far end the rail comes back over T onto S.

#![allow(clippy::unwrap_used, clippy::panic)] // test

#[path = "../../solidcore/tests/support/solidcraft_fixes.rs"]
mod solidcraft_fixes;

mod common;

use solidcore::query::api_queries::edge_closest_point;
use solidcore_ops::blend::{blend, Blend, Corners};
use solidcore_ops::boolean::boolean;
use solidcore_ops::{
    make_box, session, tangent_chain, Body, BooleanOp, CheckLevel, Error, RoomReason,
};

/// SolidCraft's fix set (`solidcraft_fixes.rs`), or none, solidcore's default.
fn fixes(corpus: bool) {
    if corpus {
        session::set_thread_fixes(solidcraft_fixes::solidcraft_fix_names()).unwrap();
    } else {
        session::set_thread_fixes(std::iter::empty::<&str>()).unwrap();
    }
}

fn edge_near(b: &Body, p: [f64; 3]) -> usize {
    let (k, brep) = common::kernel_copy(b);
    let q = solidcore::Vec3::new(p[0], p[1], p[2]);
    brep.edge_list()
        .iter()
        .position(|&e| edge_closest_point(&k, &brep, e, q).unwrap().closest.distance < 1e-6)
        .unwrap_or_else(|| panic!("no edge at {p:?}"))
}

/// `b` less the half-space past the plane through `at` with normal `n`.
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
    let e = edge_near(b, p);
    blend(b, Blend::Round, &[e], &[r], &[], Corners::Filled).unwrap();
}

/// The block, with the cap's slope starting at z = 46.9 on the cap y = 0.
fn strip_and_rounded_cap() -> Body {
    let b = make_box([-30.0, 0.0, -50.0], [60.0, 20.0, 100.0]).unwrap();
    let b = cut_half_space(b, [22.0, 0.0, 50.0], [4.5, 0.0, 8.0]);
    let b = cut_half_space(b, [0.0, 0.0, 46.9], [0.0, -3.0, 1.0]);
    round_at(&b, [0.0, 0.0, 46.9], 15.0);
    round_at(&b, [22.0, 10.0, 50.0], 2.0);
    round_at(&b, [30.0, 10.0, 45.5], 12.0);
    assert!(b.check(CheckLevel::All).unwrap().is_valid());
    b
}

/// The cap's rim, rounded `r` along its tangent chain.
fn round_rim(b: &Body, r: f64) -> Result<(), Error> {
    let seed = edge_near(b, [30.0, 0.0, 0.0]);
    let chain = tangent_chain(b, None, &[seed], &[], 0.5_f64.to_radians()).unwrap();
    let n = chain.members.len();
    blend(b, Blend::Round, &chain.members, &vec![r; n], &[], Corners::Filled).map(|_| ())
}

/// Past the radius at which the rail is rolled whole, every radius asked is refused as its rail
/// leaving its face, naming the same size: the largest at which the rail is not rolled whole,
/// less the fit margin. That size builds a valid body, as does one 0.05 below it.
#[test]
fn a_rail_rolled_whole_that_comes_back_names_the_radius_where_the_roll_starts() {
    for corpus in [true, false] {
        let mut named: Option<f64> = None;
        for r in [1.0, 1.05, 1.1, 1.15, 1.2, 1.5] {
            fixes(corpus);
            let b = strip_and_rounded_cap();
            let size = match round_rim(&b, r) {
                Err(Error::TooLarge {
                    size,
                    why: Some(RoomReason::RailLeavesFace),
                    ..
                }) => size,
                other => panic!("corpus {corpus} r {r}: {other:?}"),
            };
            assert!(size > 0.8 && size < 1.0, "corpus {corpus} r {r}: named {size}");
            match named {
                None => named = Some(size),
                Some(first) => assert!(
                    (size - first).abs() < 1e-9,
                    "corpus {corpus} r {r}: named {size}, {first} before"
                ),
            }
        }
        let size = named.unwrap();
        for s in [size, size - 0.05] {
            fixes(corpus);
            let b = strip_and_rounded_cap();
            round_rim(&b, s).unwrap_or_else(|err| panic!("corpus {corpus} at {s}: {err:?}"));
            let report = b.check(CheckLevel::All).unwrap();
            assert!(report.is_valid(), "corpus {corpus} at {s}: {report}");
        }
    }
}

/// Below the roll the rim's round builds as before.
#[test]
fn the_rim_round_below_the_roll_builds() {
    for corpus in [true, false] {
        fixes(corpus);
        let b = strip_and_rounded_cap();
        round_rim(&b, 0.8).unwrap_or_else(|err| panic!("corpus {corpus}: {err:?}"));
        assert!(b.check(CheckLevel::All).unwrap().is_valid(), "corpus {corpus}");
    }
}

#[test]
fn g0_probe() {
    for corpus in [true, false] {
        for i in 0..=20 {
            let r = 0.80 + 0.02 * f64::from(i);
            fixes(corpus);
            let b = strip_and_rounded_cap();
            let got = round_rim(&b, r);
            let valid = got.is_ok() && b.check(CheckLevel::All).unwrap().is_valid();
            eprintln!("G0B corpus {corpus} r {r:.2}: {got:?} valid {valid}");
        }
    }
}
