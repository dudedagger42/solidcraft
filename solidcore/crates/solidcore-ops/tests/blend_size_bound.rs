//! A round on a cross hole's opening through a pin whose wall beside the hole is thin
//! (solidcore#3459, defect B): the largest radius that builds is one number for the edge, the
//! least radius at which the rolling ball first stops being regular anywhere along it, whatever
//! radius is asked and wherever the faces' seams lie. A radius under it builds; every radius over
//! it is refused naming it (less the fit margin).
//!
//! The stand-in: a 40 x 40 x 10 plate, a pin r 2.5 along -Y from (20, 0, 5) joined, a vertical
//! through hole r 1.02 at (20 + `dx`, -10) cut, `dx` +-0.6 (the wall beside the hole 0.88 thick
//! at its thinnest). The bound is the closed form of the round's spine (the two offsets'
//! intersection) below, not a number read from a run.
#![allow(
    clippy::disallowed_methods, // closed-form placements, not ops geometry
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::expect_used
)] // test helpers

mod common;

use common::*;

use solidcore::topology::edge;
use solidcore_ops::affine::{rotation, then, translation};
use solidcore_ops::boolean::boolean;
use solidcore_ops::{
    blend, make_box, make_cylinder, Blend, Body, BooleanOp, CheckLevel, Corners, Error,
};

/// The pin's radius.
const PIN: f64 = 2.5;
/// The hole's radius.
const HOLE: f64 = 1.02;
/// The fit margin a refusal names its size under (`FilletSolver`'s fit margin).
const MARGIN: f64 = 0.01;

/// The angle in degrees about +Z of the middle of `b`'s seam edge (a cylinder made about +Z).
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

/// A cylinder of `radius` and `height` about +Z at the origin, spun so its seam is at `seam`
/// degrees about +Z from +X.
fn spun_cylinder(radius: f64, height: f64, seam: f64) -> Body {
    let c = make_cylinder([0.0; 3], radius, height).unwrap();
    let turn = (seam - seam_angle(&c)).to_radians();
    c.transform(&rotation([0.0; 3], [0.0, 0.0, 1.0], turn).unwrap())
        .unwrap();
    c
}

/// The stand-in with the hole at `dx`, the pin's seam at `pin_seam` degrees about the pin (from
/// +X toward +Z) and the hole's at `hole_seam` degrees about its axis (from +X toward +Y).
fn cross_hole(dx: f64, pin_seam: f64, hole_seam: f64) -> Body {
    let plate = make_box([0.0; 3], [40.0, 40.0, 10.0]).unwrap();
    // the pin made about +Z, laid along -Y (+Z to -Y, +X kept: its seam then `pin_seam` degrees
    // from +X toward +Z), moved to (20, 0, 5)
    let pin = spun_cylinder(PIN, 20.0, pin_seam);
    let lay = rotation([0.0; 3], [1.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2).unwrap();
    pin.transform(&then(&lay, &translation([20.0, 0.0, 5.0]).unwrap()).unwrap())
        .unwrap();
    let joined = boolean(plate, pin, BooleanOp::Union).unwrap().unwrap();
    let hole = spun_cylinder(HOLE, 20.0, hole_seam);
    hole.transform(&translation([20.0 + dx, -10.0, -5.0]).unwrap())
        .unwrap();
    boolean(joined, hole, BooleanOp::Subtract).unwrap().unwrap()
}

/// The indices of the edges of `b` on the hole's top opening (their middles on both cylinders,
/// above the pin's axis): one edge, or the pieces the seams cut it into.
fn top_opening(b: &Body, dx: f64) -> Vec<usize> {
    let (k, brep) = kernel_copy(b);
    let mut on = Vec::new();
    for (i, &e) in brep.edge_list().iter().enumerate() {
        let Some(curve) = edge::curve(&brep, e).unwrap() else {
            continue;
        };
        let interval = brep.edge(e).unwrap().interval;
        let m = curve
            .evaluate_point(&k, 0.5 * (interval.min() + interval.max()))
            .unwrap();
        let to_pin = ((m.x - 20.0).powi(2) + (m.z - 5.0).powi(2)).sqrt();
        let to_hole = ((m.x - 20.0 - dx).powi(2) + (m.y + 10.0).powi(2)).sqrt();
        if (to_pin - PIN).abs() < 1e-5 && (to_hole - HOLE).abs() < 1e-5 && m.z > 5.0 {
            on.push(i);
        }
    }
    assert!(!on.is_empty(), "no edge on the top opening");
    on
}

/// A round of `r` on the top opening of the stand-in.
fn round(b: &Body, dx: f64, r: f64) -> Result<(), Error> {
    let edges = top_opening(b, dx);
    let sizes = vec![r; edges.len()];
    blend(b, Blend::Round, &edges, &sizes, &[], Corners::Filled).map(|_| ())
}

/// The rolling ball's progress at the station `t` (radians about the hole's axis from +X) of
/// the round of `r` on the top opening of the stand-in with the hole at `dx`, in closed form:
/// `1 - r <w, k N>` least over the unit vectors `w` from the ball's centre along its section's
/// arc between its contacts, `k N` the curvature vector of its centre's path. The path is the
/// two offsets' intersection: `r` inside the pin, `r` outside the hole. `None` where it has no
/// point at `t` (the offsets pinch apart).
fn progress(dx: f64, r: f64, t: f64) -> Option<f64> {
    let (rho, a) = (HOLE + r, PIN - r);
    let (st, ct) = t.sin_cos();
    // x - 20 and z - 5 of the centre, and their derivatives along t
    let x = dx + rho * ct;
    if x.abs() >= a {
        return None;
    }
    let s = (a * a - x * x).sqrt();
    let (x1, x2) = (-rho * st, -rho * ct);
    let s1 = -x * x1 / s;
    let s2 = -(x1 * x1 + x * x2 + s1 * s1) / s;
    let c1 = [-rho * st, rho * ct, s1];
    let c2 = [-rho * ct, -rho * st, s2];
    let dot = |p: [f64; 3], q: [f64; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    let l2 = dot(c1, c1);
    let along = dot(c2, c1) / l2;
    let kn = [0, 1, 2].map(|i| (c2[i] - along * c1[i]) / l2);
    // the contacts: on the pin, away from its axis; on the hole, toward its axis
    let e1 = [x / a, 0.0, s / a];
    let wb = [-ct, -st, 0.0];
    let cos_phi = dot(wb, e1);
    let perp = [0, 1, 2].map(|i| wb[i] - cos_phi * e1[i]);
    let lp = dot(perp, perp).sqrt();
    let e2 = perp.map(|v| v / lp);
    let phi = lp.atan2(cos_phi);
    let (da, db) = (dot(e1, kn), dot(e2, kn));
    let mut most = da.max(da * phi.cos() + db * phi.sin());
    let star = db.atan2(da);
    if star > 0.0 && star < phi {
        most = (da * da + db * db).sqrt();
    }
    Some(1.0 - r * most)
}

/// The least progress of the round of `r` along the whole top opening (fine stations, the
/// symmetric ones exactly), or `None` where the offsets pinch apart somewhere.
fn least_progress(dx: f64, r: f64) -> Option<f64> {
    let n = 7200;
    let mut least = f64::MAX;
    for i in 0..n {
        let t = std::f64::consts::TAU * f64::from(i) / f64::from(n);
        least = least.min(progress(dx, r, t)?);
    }
    Some(least)
}

/// The largest radius whose ball is regular along the whole top opening: the least radius at
/// which its progress first reaches 0 anywhere, or the offsets first pinch apart, going up from
/// 0 (bisection between radii 1e-4 apart, the first of which fails).
fn largest_regular(dx: f64) -> f64 {
    let ok = |r: f64| least_progress(dx, r).is_some_and(|p| p > 0.0);
    let mut lo = 1e-3;
    assert!(ok(lo));
    let mut hi = lo;
    while ok(hi) {
        lo = hi;
        hi += 1e-4;
    }
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if ok(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// The closed form's bound lies under the pinch (the wall's half thickness, where the offsets
/// part), so the fold governs here, and is the mirror's.
#[test]
fn the_closed_form_bound_lies_under_the_walls_half_thickness() {
    let bound = largest_regular(0.6);
    let pinch = 0.5 * (PIN - HOLE - 0.6);
    assert!(
        bound > 0.35 && bound < pinch - 0.01,
        "{bound} against the pinch {pinch}"
    );
    assert!((largest_regular(-0.6) - bound).abs() < 1e-9);
}

/// Every radius in `over` is refused, naming the closed form's bound less the margin; a round
/// of 0.35 builds a valid body.
fn one_bound(dx: f64, pin_seam: f64, hole_seam: f64) {
    all_fixes();
    let want = largest_regular(dx) - MARGIN;
    let mut failed = Vec::new();
    let b = cross_hole(dx, pin_seam, hole_seam);
    match round(&b, dx, 0.35) {
        Ok(()) => {
            if !b.check(CheckLevel::All).unwrap().is_valid() {
                failed.push("0.35: built invalid".to_string());
            }
        }
        Err(e) => failed.push(format!("0.35: {e:?}")),
    }
    for r in [0.4, 0.43, 0.45, 0.5, 0.8, 1.0] {
        let b = cross_hole(dx, pin_seam, hole_seam);
        match round(&b, dx, r) {
            Err(Error::TooLarge { size, .. }) if (size - want).abs() < 1e-5 => {}
            Err(e) => failed.push(format!("{r}: {e:?}")),
            Ok(()) => failed.push(format!("{r}: built")),
        }
    }
    assert!(failed.is_empty(), "want {want}: {failed:#?}");
}

#[test]
fn rounds_on_the_opening_beside_a_thin_wall_name_one_bound() {
    one_bound(0.6, 180.0, 0.0);
}

#[test]
fn rounds_on_the_mirrored_opening_name_the_same_bound() {
    one_bound(-0.6, 180.0, 0.0);
}

#[test]
fn rounds_with_the_pins_seam_through_the_opening_name_the_same_bound() {
    one_bound(0.6, 90.0, 145.0);
}

#[test]
fn rounds_on_the_mirrored_opening_with_turned_seams_name_the_same_bound() {
    one_bound(-0.6, 90.0, 325.0);
}
