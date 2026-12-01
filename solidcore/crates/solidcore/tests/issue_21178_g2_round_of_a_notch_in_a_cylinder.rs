//! tangency-labs/solidcraft#21178: a curvature (G2, order-2 section) round of a notch's inside
//! edge in a cylinder, which ends on the cylinder. Its end rib leaves the face's boundary at
//! each rail along it to a high order and is good only to its own tolerance, so the sector
//! classifier's loop-containment retry (`query::face::p3::sector_classify_curve_on`) read a
//! point 1.1e-5 off the boundary, inside the rib's tolerance, as proof of which side the rib
//! took. One rib end was read inside, without doubt, the rib was imprinted into the face, and
//! the body did not close (the issue's r 0.9, 1, 1.5, 2.5 and 3; ours r 1 and 1.5).
//!
//! Each volume is graded against the closed form: the cylinder's, less the circular segment
//! the notch takes over its height, plus the integral of the order-2 section times the
//! cylinder's chord at each distance from the notch's wall.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)] // test helpers

use solidcore::blend::fillet_executive::session::FilletSession;
use solidcore::blend::fillet_section::section::GN_THUMBWEIGHT_EQUAL_AREA;
use solidcore::blend::fillet_solver::p1::FilletSurfaceGeneratorType;
use solidcore::boolean::api_brep::boolean_difference;
use solidcore::geom::attribute::{AttributeStore, ObjectKey};
use solidcore::kernel::UpstreamFixes;
use solidcore::mass::integrator::properties::{brep_volume, PropertyAttributes};
use solidcore::math::{det, Point3, PI};
use solidcore::primitive::api_primitives::{create_box, create_cylinder};
use solidcore::query::api_queries::edge_closest_point;
use solidcore::topology::brep::p2::is_manifold_solid;
use solidcore::topology::brep::p5::{stitch_and_orient, StitchAndOrientOptions};
use solidcore::topology::brep::validation::{check_brep, CheckLevel};
use solidcore::topology::EdgeId;
use solidcore::{Brep, Kernel};

/// Every fix (as `wr697_end_and_join.rs`).
fn all_fixes() -> Kernel {
    let mut k = Kernel::default();
    let mut f = UpstreamFixes::default();
    for &name in UpstreamFixes::NAMES {
        *f.flag_mut(name).unwrap() = true;
    }
    k.fixes = f;
    k
}

/// The edge nearest `p`, within 0.1.
fn pick(k: &Kernel, b: &Brep, p: [f64; 3]) -> EdgeId {
    let q = Point3::new(p[0], p[1], p[2]);
    let mut best = (0.1f64, None);
    for &e in b.edge_list() {
        if let Ok(c) = edge_closest_point(k, b, e, q) {
            if c.closest.distance <= best.0 {
                best = (c.closest.distance, Some(e));
            }
        }
    }
    best.1.unwrap_or_else(|| panic!("no edge near {p:?}"))
}

/// The volume at the capi's accuracy (`volume_of`).
fn volume(k: &Kernel, b: &mut Brep) -> f64 {
    let store = AttributeStore::default();
    let attrs = PropertyAttributes {
        store: &store,
        key_of: &|_| ObjectKey(0),
    };
    brep_volume(k, b, 1e-7, &attrs).unwrap()
}

/// The order-2 section of radius `r` between two square planes at thumbweight `w`
/// (`docs/generic-blend.md` §2.2), at `t`: its distances from the two planes, `r` from the
/// edge at its rails.
fn gn_section(r: f64, w: f64, t: f64) -> (f64, f64) {
    let f = det::powi(1.0 - t, 3) / (det::powi(1.0 - t, 3) + det::powi(t, 3));
    let p1 = t / (1.0 - w + w * t);
    let p2 = t * (1.0 - w) / (1.0 - w * t);
    (f * r * (1.0 - p1), (1.0 - f) * r * p2)
}

/// The integral of `weight(x)` over the area between that section and the planes, by
/// Simpson in t (the derivative of x by central differences of the closed form).
fn under_gn_section(r: f64, w: f64, n: u32, weight: impl Fn(f64) -> f64) -> f64 {
    const D: f64 = 1e-5;
    let h = 1.0 / f64::from(n);
    let mut sum = 0.0;
    for i in 0..=n {
        let t = f64::from(i) * h;
        let (a, b) = ((t - D).max(0.0), (t + D).min(1.0));
        let dx = (gn_section(r, w, b).0 - gn_section(r, w, a).0) / (b - a);
        let (x, z) = gn_section(r, w, t);
        let c = if i == 0 || i == n {
            1.0
        } else if i % 2 == 1 {
            4.0
        } else {
            2.0
        };
        sum -= c * z * weight(x) * dx;
    }
    sum * h / 3.0
}

/// The thumbweight at which the section leaves the circle's area, `1 - PI / 4` at r 1
/// (bisection: the area falls as `w` rises).
fn equal_area_thumbweight() -> f64 {
    let (mut lo, mut hi) = (-5.0, 0.9);
    for _ in 0..60 {
        let w = 0.5 * (lo + hi);
        if under_gn_section(1.0, w, 2000, |_| 1.0) > 1.0 - PI / 4.0 {
            lo = w;
        } else {
            hi = w;
        }
    }
    0.5 * (lo + hi)
}

/// The cylinder of radius `rc` and height `h` about z less the box `corner` + `size`, its
/// notch's inside edge (picked at `edge`) rounded with the order-2 section of radius `r`:
/// manifold, valid at level 2, and its volume.
fn notch_round(
    case: &str,
    rc: f64,
    h: f64,
    corner: [f64; 3],
    size: [f64; 3],
    edge: [f64; 3],
    r: f64,
) -> f64 {
    let mut k = all_fixes();
    let cyl = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), rc, h).unwrap();
    let notch = create_box(
        &mut k,
        Point3::new(corner[0], corner[1], corner[2]),
        size[0],
        size[1],
        size[2],
    )
    .unwrap();
    let mut b = boolean_difference(&mut k, cyl, notch).unwrap();
    let e = pick(&k, &b, edge);
    {
        let mut s = FilletSession::new(&mut k, &mut b).unwrap();
        s.prepare_per_edge_constant_radius(
            &mut k,
            &[e],
            &[r],
            &[FilletSurfaceGeneratorType::BlendCurve],
            2,
            GN_THUMBWEIGHT_EQUAL_AREA,
        )
        .unwrap();
        s.do_fillet(&mut k)
            .unwrap_or_else(|e| panic!("{case}: {e:?}"));
    }
    stitch_and_orient(&mut k, &mut b, &StitchAndOrientOptions::default()).unwrap();
    assert!(is_manifold_solid(&b).unwrap(), "{case}: not manifold");
    let lines = check_brep(&mut k, &mut b, CheckLevel::Level2)
        .unwrap()
        .lines();
    assert!(lines.is_empty(), "{case}: {lines:?}");
    volume(&k, &mut b)
}

/// The issue's case: a cylinder R 9.5 x 30 notched 4 deep at its head (or its foot) by a box
/// from x = 5, the notch's inside edge rounded at r 0.9 to 3. The bound is absolute
/// (MEASURED with the fix: the largest difference is 1.6e-9). The notch at the head and at
/// the foot are mirror images, so their volumes agree too.
#[test]
fn a_curvature_round_of_a_notch_s_edge_ends_on_the_cylinder() {
    const R: f64 = 9.5;
    let w = equal_area_thumbweight();
    let segment = R * R * det::acos(5.0 / R) - 5.0 * (R * R - 25.0).sqrt();
    for r in [0.9, 1.0, 1.1, 1.5, 2.5, 3.0] {
        let want = PI * R * R * 30.0 - 4.0 * segment
            + under_gn_section(r, w, 20_000, |x| {
                2.0 * (R * R - (5.0 + x) * (5.0 + x)).sqrt()
            });
        let mut got = [0.0; 2];
        for (i, foot) in [false, true].into_iter().enumerate() {
            let case = format!("notch at foot {foot}, r {r}");
            let z = if foot { -2.0 } else { 26.0 };
            let edge = [5.0, 0.0, if foot { 4.0 } else { 26.0 }];
            got[i] = notch_round(&case, R, 30.0, [5.0, -10.0, z], [8.0, 20.0, 6.0], edge, r);
            eprintln!(
                "{case}: {:.12} want {want:.12} ({:.2e})",
                got[i],
                got[i] - want
            );
            assert!(
                (got[i] - want).abs() <= 1e-6,
                "{case}: {} vs {want}",
                got[i]
            );
        }
        assert!((got[0] - got[1]).abs() <= 1e-6, "r {r}: head {got:?}");
    }
}

/// The same failure on a cylinder R 20 x 40 with a 10 x 10 notch at its head (the box from
/// x = 10, z = 30): r 1 and 1.5 did not close; r 2.5 closed before the fix and stays the
/// control. The bound is absolute, as above.
#[test]
fn a_curvature_round_of_a_wider_cylinder_s_notch_closes() {
    const R: f64 = 20.0;
    let w = equal_area_thumbweight();
    let segment = R * R * det::acos(10.0 / R) - 10.0 * (R * R - 100.0).sqrt();
    for r in [1.0, 1.5, 2.5] {
        let case = format!("R 20 notch, r {r}");
        let want = PI * R * R * 40.0 - 10.0 * segment
            + under_gn_section(r, w, 20_000, |x| {
                2.0 * (R * R - (10.0 + x) * (10.0 + x)).sqrt()
            });
        let got = notch_round(
            &case,
            R,
            40.0,
            [10.0, -25.0, 30.0],
            [15.0, 50.0, 20.0],
            [10.0, 0.0, 30.0],
            r,
        );
        eprintln!("{case}: {got:.12} want {want:.12} ({:.2e})", got - want);
        assert!((got - want).abs() <= 1e-6, "{case}: {got} vs {want}");
    }
}
