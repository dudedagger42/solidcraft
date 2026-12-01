//! The SolidCraft fork's capi case `round_ending_on_a_cylinder` (`ops_kernel.cpp`,
//! tangency-labs/smlib@4a58f3d), smlib#79 step 4d, tangency-labs/solidcore#2273: a round
//! ending on a cylindrical end face meets it along a certified rib (the blend corner's End,
//! brought over by #2307).
//!
//! A bar 30 x 10 x 10 (y within 5) less what lies outside the cylinder R 20 about z: its end
//! at x = sqrt(400 - y^2) is the cylinder. Its top front edge (y = -5, z = 10) rounded r 2
//! ends on that end face, and the round's end rib is where the round meets the cylinder, a
//! quartic. The round takes the section 2 - sqrt(4 - (y + 3)^2) high at y in [-5, -3], each
//! strip as long as sqrt(400 - y^2): with y = -3 - 2 sin t, the integral of
//! 4 (1 - cos t) cos t sqrt(400 - y^2) over t in [0, pi/2], 16.714055107294 (Simpson, 4000
//! intervals, as the capi sums it). It is graded as the fork grades it: the removed volume to
//! 1e-6 of that, one edge between the round and the cylinder, its largest distance from the
//! cylinder (`surface_max_distance_between` with no samples, the precise maximum) within the
//! fillet's tolerance (100 times the bar's; a rib on the plane through its ends and the vertex
//! would be 0.025 off), and SMLib's validity check at level 2. The fork prints 16.714056916
//! removed (1.1e-7) and the rib 4.22e-6 off; the port gives both to the digits printed.
//!
//! The round's end on the cylinder is the blend corner's End on its end face, which builds
//! the pinned Nx1 corner's construction (#2307 moved it unchanged).
//!
//! How this test drives the kernel differs from the capi: the edge is picked as the nearest
//! within 0.1 of the capi's point (10, -5, 10), and the round is [`fillet_edges`] (the
//! circular section, then `StitchAndOrient`).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)] // test helpers

use solidcore::blend::blend_corner::{BlendCornerEvent, BlendEnd};
use solidcore::blend::fillet_corner::p3::FilletCornerKind;
use solidcore::blend::fillet_executive::api::fillet_edges;
use solidcore::blend::fillet_executive::session::FilletSession;
use solidcore::blend::fillet_section::section::GN_THUMBWEIGHT_EQUAL_AREA;
use solidcore::blend::fillet_solver::p1::FilletSurfaceGeneratorType;
use solidcore::boolean::api_brep::{boolean_difference, boolean_intersection};
use solidcore::geom::attribute::{AttributeStore, ObjectKey};
use solidcore::kernel::UpstreamFixes;
use solidcore::mass::integrator::properties::{brep_volume, PropertyAttributes};
use solidcore::math::det;
use solidcore::math::{Point3, PI};
use solidcore::primitive::api_primitives::{create_box, create_cylinder};
use solidcore::query::api_queries::edge_closest_point;
use solidcore::surface::surface::p2::{CYLINDER_TYPE, PLANE_TYPE};
use solidcore::topology::brep::p2::is_manifold_solid;
use solidcore::topology::brep::p5::{stitch_and_orient, StitchAndOrientOptions};
use solidcore::topology::brep::validation::{check_brep, CheckLevel};
use solidcore::topology::edge;
use solidcore::topology::face::p2 as face;
use solidcore::topology::{vertex, EdgeId};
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

/// The kind and blend event of the corner at `p` when the edge `e` is rounded r 2, as
/// `CreateFilletCorners` makes it.
fn corner_at(
    k: &mut Kernel,
    b: &Brep,
    e: EdgeId,
    p: Point3,
) -> (FilletCornerKind, Option<(BlendCornerEvent, BlendEnd)>) {
    let mut b = b.clone_standing_for_self().unwrap();
    let mut s = FilletSession::new(k, &mut b).unwrap();
    s.prepare_per_edge_constant_radius(
        k,
        &[e],
        &[2.0],
        &[FilletSurfaceGeneratorType::Circular],
        1,
        1.0,
    )
    .unwrap();
    s.create_corners(k, None).unwrap();
    for id in s.fillet_corners().unwrap() {
        let c = s.corner(id).unwrap();
        let v = c.filleted_vertex().unwrap();
        if vertex::point(s.target(), v).unwrap().distance(p) < 1e-6 {
            return (c.kind, c.blend.map(|bc| (bc.event, bc.end)));
        }
    }
    panic!("no corner at {p:?}");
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

/// The section's integral: Simpson's rule on 4000 intervals of t in [0, pi/2].
fn removed_closed_form() -> f64 {
    let n = 4000;
    let h = 0.5 * PI / f64::from(n);
    let mut removed = 0.0;
    for i in 0..=n {
        let t = f64::from(i) * h;
        let y = -3.0 - 2.0 * det::sin(t);
        let f = 4.0 * (1.0 - det::cos(t)) * det::cos(t) * (400.0 - y * y).sqrt();
        let w = if i == 0 || i == n {
            1.0
        } else if i % 2 == 1 {
            4.0
        } else {
            2.0
        };
        removed += w * f;
    }
    removed * h / 3.0
}

/// The edges between the round (a face on neither a plane nor a cylinder) and the
/// cylinder's face, each with its largest distance from the cylinder.
fn ribs(k: &Kernel, b: &Brep) -> Vec<f64> {
    let mut out = Vec::new();
    for &e in b.edge_list() {
        let mut cylinder = None;
        let mut on_round = false;
        for f in edge::faces(b, e, None).unwrap() {
            let s = face::surface(b, f).unwrap().unwrap();
            let is_cylinder = s.is_kind_of(CYLINDER_TYPE).unwrap();
            if is_cylinder {
                cylinder = Some(f);
            }
            on_round = on_round || (!is_cylinder && !s.is_kind_of(PLANE_TYPE).unwrap());
        }
        let Some(cylinder) = cylinder else { continue };
        if !on_round {
            continue;
        }
        let c = edge::curve(b, e).unwrap().unwrap();
        let gap = c
            .surface_max_distance_between(
                k,
                &edge::interval(b, e).unwrap(),
                face::surface(b, cylinder).unwrap().unwrap(),
                &face::uv_domain(b, cylinder).unwrap(),
                0,
                None,
            )
            .unwrap();
        out.push(gap.max_distance);
    }
    out
}

/// 4a58f3d: the bar's top front edge rounded r 2 ends on the cylinder along one rib within
/// the fillet's tolerance of it, and removes the section's integral.
#[test]
fn a_round_ending_on_a_cylinder_meets_it_along_a_certified_rib() {
    let want = removed_closed_form();
    assert!((want - 16.714055107294).abs() <= 1e-12, "{want}");
    // the edge's end on the cylinder, (sqrt 375, -5, 10)
    let end = Point3::new(375.0_f64.sqrt(), -5.0, 10.0);
    let mut k = all_fixes();
    let bx = create_box(&mut k, Point3::new(0.0, -5.0, 0.0), 30.0, 10.0, 10.0).unwrap();
    let cyl = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 20.0, 10.0).unwrap();
    let mut b = boolean_intersection(&mut k, bx, cyl).unwrap();
    let v0 = volume(&k, &mut b);
    let tol = 100.0 * b.tolerance();
    let e = pick(&k, &b, [10.0, -5.0, 10.0]);
    let (kind, event) = corner_at(&mut k, &b, e, end);
    assert_eq!(kind, FilletCornerKind::NByOne);
    assert_eq!(event, Some((BlendCornerEvent::End, BlendEnd::OnEndFace)));
    fillet_edges(&mut k, &mut b, &[e], 2.0, 1, 1, 0.0).unwrap();
    let removed = v0 - volume(&k, &mut b);
    let off = ribs(&k, &b);
    eprintln!(
        "removed {removed:.12} want {want:.12} (rel {:.3e}); ribs {off:?} \
         (allowed {tol:.3e})",
        (removed - want).abs() / want
    );
    let lines = check_brep(&mut k, &mut b, CheckLevel::Level2)
        .unwrap()
        .lines();
    assert!(lines.is_empty(), "{lines:?}");
    assert!((removed - want).abs() <= 1e-6 * want, "{removed} vs {want}");
    assert_eq!(off.len(), 1, "{off:?}");
    assert!(off[0] <= tol, "{off:?} vs {tol}");
    // The fork printed 16.714056916, which this pinned to its last digit until
    // `brep_volume` closed the tolerant edges' gaps (#16735): the fork's integrator, as the
    // old one here, leaked through them, 1.8e-6 over the closed form. The removed volume is
    // now the section's integral to 4.2e-12 (MEASURED: the body is a fit, its rib 4.22e-6
    // off, so this is a measured margin, not a bound the integral proves), held to 1e-11, and
    // pinned to its last digits. Since the trim pieces integrate by Gauss-Kronrod (#14460):
    // with Runge-Kutta trim pieces at this accuracy it was 16.71405529192498, 1.85e-7 over
    // the integral; forced to accuracy 1e-12 both integrators give 16.71405510728937
    // (Gauss-Kronrod to 2.3e-16 relative).
    assert!((removed - want).abs() <= 1e-11, "{removed} vs {want}");
    assert!(
        (removed - 16.714_055_107_289_37).abs() <= 1e-12,
        "{removed}"
    );
    assert!((off[0] - 4.22e-6).abs() <= 5e-9, "{off:?}");
}

/// The order-2 section of radius `r` between two square planes at thumbweight `w`
/// (`docs/generic-blend.md` §2.2), at `t`: its distances from the two planes, `r` from the
/// edge at its rails.
fn gn_section(r: f64, w: f64, t: f64) -> (f64, f64) {
    let f = (1.0 - t).powi(3) / ((1.0 - t).powi(3) + t.powi(3));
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

/// tangency-labs/solidcraft#21178: a curvature round of a notch's inside edge in a cylinder of
/// radius 9.5, which ends on the cylinder. The end rib runs outside the cylinder's face, across
/// the notch, and leaves the face's boundary at each rail along it to the fourth order, so it
/// stays within its tolerance of the boundary for its first 0.05 (r 1). `SectorClassifyCurveOn`
/// took the side of the first point more than the edge's tolerance off it, where the rib, good
/// only to its own, ran 1.1e-5 inside the face: it was imprinted into the face, and the body
/// did not close (r 0.9, 1, 1.5, 2.5 and 3). It now takes the side of a point more than the
/// two tolerances together off.
///
/// The volume is the cylinder's less the notch's circular segment and the integral of the
/// order-2 section times the cylinder's chord at each X. The bound is absolute (MEASURED:
/// the largest difference is 1.6e-9).
#[test]
fn a_curvature_round_of_a_notch_s_edge_ends_on_the_cylinder() {
    const R: f64 = 9.5;
    let w = equal_area_thumbweight();
    let segment = R * R * (5.0 / R).acos() - 5.0 * (R * R - 25.0).sqrt();
    for foot in [false, true] {
        for r in [0.9, 1.0, 1.1, 1.5, 2.5, 3.0] {
            let case = format!("notch at foot {foot}, r {r}");
            let mut k = all_fixes();
            let cyl = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), R, 30.0).unwrap();
            let z = if foot { -2.0 } else { 26.0 };
            let notch = create_box(&mut k, Point3::new(5.0, -10.0, z), 8.0, 20.0, 6.0).unwrap();
            let mut b = boolean_difference(&mut k, cyl, notch).unwrap();
            let e = pick(&k, &b, [5.0, 0.0, if foot { 4.0 } else { 26.0 }]);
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
            assert!(is_manifold_solid(&b).unwrap(), "{case}");
            let lines = check_brep(&mut k, &mut b, CheckLevel::Level2)
                .unwrap()
                .lines();
            assert!(lines.is_empty(), "{case}: {lines:?}");
            let want = PI * R * R * 30.0 - 4.0 * segment
                + under_gn_section(r, w, 20_000, |x| {
                    2.0 * (R * R - (5.0 + x) * (5.0 + x)).sqrt()
                });
            let got = volume(&k, &mut b);
            eprintln!("{case}: {got:.12} want {want:.12} ({:.2e})", got - want);
            assert!((got - want).abs() <= 1e-6, "{case}: {got} vs {want}");
        }
    }
}

/// F10 probe (#21178), not for merging: each geometry and radius, built or not, its time and
/// volume. Asserts nothing.
#[test]
fn f10_probe_matrix() {
    // (name, cylinder radius, height, notch corner, notch size, edge point)
    let geoms: [(&str, f64, f64, [f64; 3], [f64; 3], [f64; 3]); 3] = [
        ("issue-head", 9.5, 30.0, [5.0, -10.0, 26.0], [8.0, 20.0, 6.0], [5.0, 0.0, 26.0]),
        ("issue-foot", 9.5, 30.0, [5.0, -10.0, -2.0], [8.0, 20.0, 6.0], [5.0, 0.0, 4.0]),
        ("f10-r20", 20.0, 40.0, [10.0, -25.0, 30.0], [15.0, 50.0, 20.0], [10.0, 0.0, 30.0]),
    ];
    let only = std::env::var("F10_ONLY").ok();
    for (name, rc, h, c, s, ep) in geoms {
        for r in [0.5, 1.0, 1.2, 1.5, 2.0, 2.5] {
            let case = format!("{name} r{r}");
            if !["issue-head r1", "issue-head r1.2", "f10-r20 r1"].contains(&case.as_str()) {
                continue;
            }
            if only.as_deref().is_some_and(|o| o != case) {
                continue;
            }
            eprintln!("F10CASE {case}");
            let t0 = std::time::Instant::now();
            let mut k = all_fixes();
            let cyl = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), rc, h).unwrap();
            let notch = create_box(&mut k, Point3::new(c[0], c[1], c[2]), s[0], s[1], s[2]).unwrap();
            let mut b = boolean_difference(&mut k, cyl, notch).unwrap();
            let e = pick(&k, &b, ep);
            eprintln!("F10PHASE fillet {case}");
            let built = {
                let mut ses = FilletSession::new(&mut k, &mut b).unwrap();
                ses.prepare_per_edge_constant_radius(
                    &mut k,
                    &[e],
                    &[r],
                    &[FilletSurfaceGeneratorType::BlendCurve],
                    2,
                    GN_THUMBWEIGHT_EQUAL_AREA,
                )
                .unwrap();
                ses.do_fillet(&mut k)
            };
            let verdict = match built {
                Err(err) => format!("FAIL do_fillet {err:?}"),
                Ok(_) => {
                    let st = stitch_and_orient(&mut k, &mut b, &StitchAndOrientOptions::default());
                    let man = is_manifold_solid(&b).unwrap_or(false);
                    let lines = check_brep(&mut k, &mut b, CheckLevel::Level2)
                        .map(|c| c.lines().len())
                        .unwrap_or(usize::MAX);
                    let v = if man { volume(&k, &mut b) } else { f64::NAN };
                    let ok = st.is_ok() && man && lines == 0;
                    format!(
                        "{} stitch_ok {} manifold {man} check_lines {lines} volume {v:.9}",
                        if ok { "PASS" } else { "FAIL" },
                        st.is_ok()
                    )
                }
            };
            eprintln!("F10RESULT {case}: {verdict} ({:.2} s)", t0.elapsed().as_secs_f64());
        }
    }
}
