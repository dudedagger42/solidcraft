//! #13611: before many blends are built in one call, the band check tells whether a rail of
//! one lies in the band of another, pair by pair. A pair whose boxes are apart is not sampled
//! (#16645), but a hole's rim, a circle, had no box, so every pair of rims on one face was
//! sampled: 15 points of one rail, each classified on the face, for each ordered pair. The
//! rims are boxed now, and none of the pairs of rims far apart is sampled.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use solidcore::blend::fillet_executive::session::FilletSession;
use solidcore::blend::fillet_executive::NoRoomReason;
use solidcore::boolean::api_brep::boolean_difference;
use solidcore::geom::attribute::{AttributeStore, ObjectKey};
use solidcore::mass::integrator::properties::{brep_volume, PropertyAttributes};
use solidcore::math::Point3;
use solidcore::primitive::api_primitives::{create_box, create_cylinder};
use solidcore::query::api_queries::edge_closest_point;
use solidcore::topology::EdgeId;
use solidcore::{Brep, Kernel};

fn pick(k: &Kernel, b: &Brep, q: Point3) -> EdgeId {
    b.edges()
        .ids()
        .filter_map(|e| {
            edge_closest_point(k, b, e, q)
                .ok()
                .map(|c| (e, c.closest.distance))
        })
        .filter(|&(_, d)| d <= 0.1)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .expect("edge")
        .0
}

/// A `w` x `h` x `t` plate with `nx` x `ny` through holes of radius `r` at `pitch`, the first
/// at (`pitch`, `pitch`), and a point on each hole's top rim.
fn plate(
    k: &mut Kernel,
    [w, h, t]: [f64; 3],
    [nx, ny]: [u32; 2],
    r: f64,
    pitch: f64,
) -> (Brep, Vec<Point3>) {
    let mut b = create_box(k, Point3::ZERO, w, h, t).unwrap();
    let mut rims = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let (x, y) = (pitch * f64::from(i + 1), pitch * f64::from(j + 1));
            let hole = create_cylinder(k, Point3::new(x, y, -1.0), r, t + 2.0).unwrap();
            b = boolean_difference(k, b, hole).unwrap();
            rims.push(Point3::new(x + r, y, t));
        }
    }
    (b, rims)
}

/// Chamfers the edges through `rims` by `d` in one call: `None` where it builds, else the
/// reason it is refused.
fn try_chamfer(
    k: &mut Kernel,
    b: &mut Brep,
    rims: &[Point3],
    d: f64,
) -> Option<Option<NoRoomReason>> {
    let edges: Vec<EdgeId> = rims.iter().map(|&q| pick(k, b, q)).collect();
    let mut session = FilletSession::new(k, b).unwrap();
    session
        .prepare_constant_radius_edges(k, &edges, d, 0, 2, 0.0)
        .unwrap();
    let done = session.do_fillet(k);
    done.is_err().then(|| session.error_info().no_room_reason())
}

/// Chamfers the edges through `rims` by `d` in one call, which builds.
fn chamfer(k: &mut Kernel, b: &mut Brep, rims: &[Point3], d: f64) {
    assert_eq!(try_chamfer(k, b, rims, d), None, "refused");
}

/// A 39 x 39 x 10 plate with 2 x 2 holes of radius 2, 13 apart, every top rim chamfered 0.5 in
/// one call: no pair of rims is sampled (12 on main, every ordered pair), and the volume is
/// Pappus's: each rim loses the triangle of legs 0.5 at radius `2 + 0.5 / 3`.
#[test]
fn hole_rims_far_apart_are_not_sampled_in_pairs() {
    use std::f64::consts::PI;
    let mut k = Kernel::default();
    let (mut b, rims) = plate(&mut k, [39.0, 39.0, 10.0], [2, 2], 2.0, 13.0);
    k.work_counters.reset();
    chamfer(&mut k, &mut b, &rims, 0.5);
    assert_eq!(k.work_counters.band_pairs_sampled(), 0);
    let store = AttributeStore::default();
    let attrs = PropertyAttributes {
        store: &store,
        key_of: &|_| ObjectKey(0),
    };
    let v = brep_volume(&k, &mut b, 1e-7, &attrs).unwrap();
    let want = 15210.0 - 4.0 * PI * 4.0 * 10.0 - 4.0 * 0.125 * 2.0 * PI * (2.0 + 0.5 / 3.0);
    assert!((v - want).abs() <= 1e-7 * want, "{v} vs {want}");
}

/// Two holes of radius 2 whose centres are 4.6 apart, both top rims chamfered 0.5 in one call:
/// the strip of the top between them, 0.6 wide, is narrower than the two bands, so each rail
/// runs inside the other's band and the band check refuses, as on main. The rims' boxes are
/// close, so the pair is still sampled.
#[test]
fn hole_rims_whose_bands_overlap_are_sampled_and_refused() {
    let mut k = Kernel::default();
    let mut b = create_box(&mut k, Point3::ZERO, 20.0, 12.0, 10.0).unwrap();
    let mut rims = Vec::new();
    for x in [7.7, 12.3] {
        let hole = create_cylinder(&mut k, Point3::new(x, 6.0, -1.0), 2.0, 12.0).unwrap();
        b = boolean_difference(&mut k, b, hole).unwrap();
        rims.push(Point3::new(x, 8.0, 10.0));
    }
    k.work_counters.reset();
    let refused = try_chamfer(&mut k, &mut b, &rims, 0.5);
    assert_eq!(refused, Some(Some(NoRoomReason::BandsOverlap)));
    assert!(k.work_counters.band_pairs_sampled() > 0);
}

/// Not a check: #13611's pegboard, a 400 x 500 x 5.25 board with 9 x 12 holes of diameter 12,
/// 40 apart, the top rims of 9, 36 and 108 of them chamfered 1 in one call
/// (`--ignored --nocapture`).
#[test]
#[ignore = "timing harness"]
fn pegboard_timings() {
    for n in [9, 36, 108] {
        let mut k = Kernel::default();
        let (mut b, rims) = plate(&mut k, [400.0, 500.0, 5.25], [9, 12], 6.0, 40.0);
        k.work_counters.reset();
        let t0 = std::time::Instant::now();
        chamfer(&mut k, &mut b, &rims[..n], 1.0);
        eprintln!(
            "timing {n} rims chamfer 1: {:.1} ms, {} pairs sampled",
            t0.elapsed().as_secs_f64() * 1e3,
            k.work_counters.band_pairs_sampled()
        );
    }
}
