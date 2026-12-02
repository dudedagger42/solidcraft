//! The band's room through ops (SolidCraft's taper cases): a wedge whose top face closes to a
//! point, from either end; the kernel's refusals as [`Error`]s; a radius law wider than its
//! band's room built over the face's far edge, and one whose balls fold refused, alike by each
//! variable-round call.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)] // test helpers

mod common;

use solidcore::curve::curve::Curve;
use solidcore::primitive::api_curves::create_line_segment;
use solidcore::sweep::api_brep::create_taper_extrude;
use solidcore::Vec3;

use common::*;
use solidcore_ops::*;

/// The prism of the polygon `pts` (in xy, counter-clockwise) from z = 0 to `h`.
fn prism(pts: &[(f64, f64)], h: f64) -> Body {
    let pts = pts.to_vec();
    built(move |k| {
        let n = pts.len();
        let mut curves = Vec::new();
        for i in 0..n {
            let (a, c) = (pts[i], pts[(i + 1) % n]);
            curves.push(Curve::from(create_line_segment(
                Vec3::new(a.0, a.1, 0.0),
                Vec3::new(c.0, c.1, 0.0),
            )?));
        }
        let refs: Vec<Option<&Curve>> = curves.iter().map(Some).collect();
        create_taper_extrude(k, &refs, h, 0.0, 3, false)
    })
}

fn wedge() -> Body {
    prism(&[(0.0, 0.0), (40.0, 0.0), (0.0, 20.0)], 15.0)
}

fn holds(r: Room, exact: f64) {
    assert!(
        r.lower <= exact && exact <= r.upper && r.upper - r.lower < 1e-11,
        "{r:?} vs {exact}"
    );
}

/// The wedge's top front edge: the top face 20 (1 - x / 40) wide, the front 15 high, at
/// right angles: the room min(20 (1 - x / 40), 15), square (15) at x = 0, closing at x = 40;
/// the same from either end.
#[test]
fn the_room_along_a_wedge_from_either_end() {
    all_fixes();
    let b = wedge();
    let e = edge_at(&b, [20.0, 0.0, 15.0]);
    let (origin, tip) = (
        vertex_at(&b, [0.0, 0.0, 15.0]),
        vertex_at(&b, [40.0, 0.0, 15.0]),
    );
    let r = band_room(&b, e, origin, &[0.25, 0.5, 0.75]).unwrap();
    assert_eq!(r.at_end, EndRoom::ClosesToPoint);
    let EndRoom::Square(s) = r.at_start else {
        panic!("{r:?}")
    };
    holds(s, 15.0);
    for (room, x) in r.stations.iter().zip([10.0_f64, 20.0, 30.0]) {
        holds(*room, (20.0 * (1.0 - x / 40.0)).min(15.0));
    }
    let back = band_room(&b, e, tip, &[0.25, 0.5, 0.75]).unwrap();
    assert_eq!(back.at_start, EndRoom::ClosesToPoint);
    assert_eq!(back.at_end, r.at_start);
    for (room, x) in back.stations.iter().zip([30.0_f64, 20.0, 10.0]) {
        holds(*room, (20.0 * (1.0 - x / 40.0)).min(15.0));
    }
    assert_eq!(band_room(&b, e, origin, &[0.0]), Err(Error::Argument));
    assert_eq!(band_room(&b, 999, origin, &[0.5]), Err(Error::Argument));
}

/// The wedge's slanted top edge closes at both ends; a trapezoid's top back edge leans out
/// 10 past both its ends (refused at the vertex named as the start).
#[test]
fn rooms_the_kernel_refuses() {
    all_fixes();
    let b = wedge();
    let e = edge_at(&b, [20.0, 10.0, 15.0]);
    let v = vertex_at(&b, [40.0, 0.0, 15.0]);
    assert_eq!(
        band_room(&b, e, v, &[0.5]),
        Err(Error::FacesCloseAtBothEnds)
    );
    let t = prism(&[(0.0, 0.0), (40.0, 0.0), (30.0, 20.0), (10.0, 20.0)], 15.0);
    let e = edge_at(&t, [20.0, 20.0, 15.0]);
    let ends = [
        vertex_at(&t, [10.0, 20.0, 15.0]),
        vertex_at(&t, [30.0, 20.0, 15.0]),
    ];
    match band_room(&t, e, ends[0], &[0.5]) {
        Err(Error::TaperEndUnsupported {
            vertex,
            lean: Some(lean),
        }) => {
            assert!(ends.contains(&vertex), "{vertex}");
            assert!((lean - 10.0).abs() < 1e-12, "{lean}");
        }
        other => panic!("{other:?}"),
    }
}

/// The wedge's top front edge, from (0, 0, 15) to (40, 0, 15), as an index of the record's order,
/// with that order.
fn record_top_front(b: &Body) -> (Order, usize) {
    let (record, order) = b.to_record().unwrap();
    let at = |i: u32, x: f64| {
        let p = record.vertices[i as usize].point;
        (p[0] - x).abs() + p[1].abs() + (p[2] - 15.0).abs() < 1e-9
    };
    let e = record
        .edges
        .iter()
        .position(|e| {
            let [s, t] = e.vertices;
            (at(s, 0.0) && at(t, 40.0)) || (at(s, 40.0) && at(t, 0.0))
        })
        .unwrap();
    (order, e)
}

/// The three variable-round calls on the wedge's top front edge, the law running from its end at
/// (0, 0, 15): from that vertex, through the record's order, and from the end nearest a point.
fn each_call(degree: usize, knots: &[f64], radii: &[f64]) -> [(&'static str, Body, Result<()>); 3] {
    let origin = [0.0, 0.0, 15.0];
    let middle = [20.0, 0.0, 15.0];
    let by_vertex = wedge();
    let (e, start) = (edge_at(&by_vertex, middle), vertex_at(&by_vertex, origin));
    let r = fillet_variable(&by_vertex, e, start, degree, knots, radii);
    let ordered = wedge();
    let (order, i) = record_top_front(&ordered);
    let o = fillet_variable_ordered(&ordered, &order, i, origin, degree, knots, radii);
    let from = wedge();
    let e = edge_at(&from, middle);
    let f = fillet_variable_from(&from, e, origin, degree, knots, radii);
    [
        ("fillet_variable", by_vertex, r),
        ("fillet_variable_ordered", ordered, o),
        ("fillet_variable_from", from, f),
    ]
}

/// A round of 12 all along the wedge's top front edge is wider than the top face past x = 16
/// (20 (1 - x / 40) < 12). Each of the three variable-round calls builds it, the same body: it
/// is carried over the top face's far edge, as the kernel builds any round that overflows
/// across a cliff (none checks the law against its band's room first). Where the top is at
/// least 12 wide (x up to 16) it takes the spandrel (1 - pi/4) r^2 per unit length; past it,
/// where the top is w = 20 (1 - x / 40) wide, it takes what lies of the spandrel within w: the
/// strip of width w and height r less the part of the ball's disc over it,
/// `A(w) = r w - integral over u in [0, w] of sqrt(r^2 - (u - r)^2)`, whose integral over w in
/// [0, r] is r^3 / 6. With dx = 2 dw: 16 (1 - pi/4) r^2 + r^3 / 3 = 1070.4426315 removed, and
/// the result is a valid solid facing out. Its topology: the wedge's 5 faces, 9 edges and 6
/// vertices; the round's face added; the top front edge gone and its two vertices with it; the
/// front rail, the end curve on x = 0, the top rail up to the far edge at x = 16 and the crease
/// with the far face from there down to the tip's vertical edge added, with their vertices
/// (0, 0, 3), (0, 12, 15), (16, 12, 15) and (40, 0, 3): 6 faces, 12 edges, 8 vertices. A law
/// from 9 down to 0 at the tip, inside the room all along (9 (1 - x / 40) < 20 (1 - x / 40)),
/// builds alike by each call too.
#[test]
fn a_variable_round_wider_than_its_face_is_built_over_the_far_edge_by_each_call() {
    all_fixes();
    let r = 12.0_f64;
    let before = wedge().volume(1e-10).unwrap();
    let want = 16.0 * (1.0 - std::f64::consts::FRAC_PI_4) * r * r + r * r * r / 3.0;
    let [first, rest @ ..] = each_call(1, &[0.0, 0.0, 1.0, 1.0], &[r, r]);
    let (_, b, built) = first;
    built.unwrap();
    let removed = before - b.volume(1e-10).unwrap();
    assert!(rel(removed, want) < 1e-8, "{removed} vs {want}");
    assert!(b.check(CheckLevel::All).unwrap().is_valid());
    assert_eq!(b.check_solid(), Ok(()));
    assert_eq!(b.counts().unwrap(), [6, 12, 8]);
    let (_, made) = kernel_copy(&b);
    let rounds = made
        .face_list()
        .iter()
        .filter(|&&f| {
            let s = made.face(f).unwrap().surface.as_ref().unwrap();
            s.procedural_blend().is_some()
        })
        .count();
    assert_eq!(rounds, 1);
    let want = b.to_record().unwrap().0;
    for (call, b, built) in rest {
        built.unwrap();
        assert_eq!(b.to_record().unwrap().0, want, "{call}");
    }
    let before = wedge().to_record().unwrap().0;
    let [first, rest @ ..] = each_call(1, &[0.0, 0.0, 1.0, 1.0], &[9.0, 0.0]);
    let (_, b, built) = first;
    built.unwrap();
    assert!(b.check(CheckLevel::All).unwrap().is_valid());
    let want = b.to_record().unwrap().0;
    assert_ne!(want, before);
    for (call, b, built) in rest {
        built.unwrap();
        assert_eq!(b.to_record().unwrap().0, want, "{call}");
    }
}

/// A law the construction itself refuses: a cubic from 1 to 4 within the first 4 % of the
/// wedge's top front edge (x up to 1.6), which then stops climbing at once and stays 4 to the
/// tip. Where it climbs, the room (15, the front's height, up to x = 10) holds its balls; past
/// x = 32 it is wider than the top, as the round of 12 is past x = 16. The construction's fold
/// checks (docs/generic-blend.md §3.3) refuse it as balls that
/// fold, alike for each of the three calls, the body untouched.
#[test]
fn a_variable_round_whose_balls_fold_is_refused_by_each_call() {
    all_fixes();
    let before = wedge().to_record().unwrap().0;
    let steep = [0.0, 0.0, 0.0, 0.0, 0.02, 0.04, 1.0, 1.0, 1.0, 1.0];
    for (call, b, refused) in each_call(3, &steep, &[1.0, 1.0, 4.0, 4.0, 4.0, 4.0]) {
        assert_eq!(refused, Err(Error::NoRoom), "{call}");
        assert_eq!(b.to_record().unwrap().0, before, "{call}");
    }
}

/// PROBE lf6 F2 cause 3 (not for a PR): a prism h tall whose top outline is two arcs of
/// radius `rad` (walls bulging out, material below) meeting at K = origin with an inward kink
/// of `kink` degrees, closed by lines down to y = -30.
fn lf6_arc_kink_prism(kink: f64, rad: f64, h: f64) -> Body {
    use solidcore_ops::sweep::{extrude, Curve as SCurve, DraftCorner};
    use std::f64::consts::FRAC_PI_2;
    let k = kink.to_radians();
    let beta = 0.5;
    let c1 = [0.0, -rad];
    let t0 = FRAC_PI_2 + k;
    let c2 = [rad * k.sin(), -rad * k.cos()];
    let l = [c1[0] + rad * (FRAC_PI_2 + beta).cos(), c1[1] + rad * (FRAC_PI_2 + beta).sin()];
    let r = [c2[0] + rad * (t0 - beta).cos(), c2[1] + rad * (t0 - beta).sin()];
    let arc = |c: [f64; 2], a0: f64, a1: f64| SCurve::Arc {
        center: [c[0], c[1], 0.0],
        axis: [0.0, 0.0, 1.0],
        reference: [1.0, 0.0, 0.0],
        radius: rad,
        start: a0,
        end: a1,
    };
    let line = |a: [f64; 2], b: [f64; 2]| SCurve::Line {
        start: [a[0], a[1], 0.0],
        end: [b[0], b[1], 0.0],
    };
    let profile = vec![
        arc(c2, t0 - beta, t0),
        arc(c1, FRAC_PI_2, FRAC_PI_2 + beta),
        line(l, [l[0], -30.0]),
        line([l[0], -30.0], [r[0], -30.0]),
        line([r[0], -30.0], r),
    ];
    extrude(&profile, [0.0, 0.0, 1.0], h, 0.0, DraftCorner::default(), true).unwrap()
}

fn lf6_top_chain(b: &Body, h: f64) -> Vec<usize> {
    let (record, _order) = b.to_record().unwrap();
    let near = |i: u32| {
        let q = record.vertices[i as usize].point;
        (q[2] - h).abs() < 1e-9 && (q[0].powi(2) + q[1].powi(2)).sqrt() < 1.0
    };
    let top = |i: u32| (record.vertices[i as usize].point[2] - h).abs() < 1e-9;
    let mut out = Vec::new();
    for (i, e) in record.edges.iter().enumerate() {
        let [s, t] = e.vertices;
        if top(s) && top(t) && (near(s) || near(t)) {
            out.push(i);
        }
    }
    out
}

fn lf6_foot_chain(b: &Body) -> Vec<usize> {
    let (record, _order) = b.to_record().unwrap();
    let k = [0.0, 0.0, -2.0];
    let near = |i: u32| {
        let q = record.vertices[i as usize].point;
        (0..3).map(|j| (q[j] - k[j]).powi(2)).sum::<f64>().sqrt() < 1.0
    };
    let low = |i: u32| record.vertices[i as usize].point[2] < 5.0;
    let mut out = Vec::new();
    for (i, e) in record.edges.iter().enumerate() {
        let [s, t] = e.vertices;
        if low(s) && low(t) && (near(s) || near(t)) {
            out.push(i);
        }
    }
    out
}

#[test]
#[ignore]
fn lf6_probe_round_past_a_narrow_corner_round() {
    all_fixes();
    for foot in [true, false] {
    for kink in [3.1, 9.1] {
        for big in [1.5, 1.9, 1.99, 2.5, 5.0, 8.0] {
            let h = if foot { 20.0 } else { 12.0 };
            let b = lf6_arc_kink_prism(kink, 40.0, h);
            let b = if foot {
                b.transform(&[
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                    [0.0, 0.0, -10.0, 1.0],
                ])
                .unwrap();
                let bar = make_cylinder([0.0, 0.0, 0.0], 25.0, 100.0).unwrap();
                bar.transform(&[
                    [0.0, 0.0, -1.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0, 0.0],
                    [-50.0, -15.0, -22.0, 1.0],
                ])
                .unwrap();
                solidcore_ops::boolean::boolean(b, bar, BooleanOp::Union).unwrap().unwrap()
            } else {
                b
            };
            let before0 = volume(&b);
            let up = edge_at(&b, [0.0, 0.0, if foot { 5.0 } else { h / 2.0 }]);
            let r1 = blend(&b, Blend::Round, &[up], &[2.0], &[], Corners::Filled);
            let chain = if foot { lf6_foot_chain(&b) } else { lf6_top_chain(&b, h) };
            let before = volume(&b);
            let t0 = std::time::Instant::now();
            let (_rec, order) = b.to_record().unwrap();
            let r = blend_ordered(
                &b,
                &order,
                Blend::Round,
                &chain,
                &[big],
                &[],
                Corners::Filled,
                BlendOptions::default(),
            );
            let ms = t0.elapsed().as_millis();
            let valid = r.is_ok() && b.check(CheckLevel::All).map(|c| c.is_valid()).unwrap_or(false);
            println!(
                "LF6F2 foot={foot} kink={kink} R={big} v0={before0:.4} corner={:?} chain={} ms={ms} valid={valid} off={:.6} -> {:?}",
                r1.as_ref().map(|_| "ok").map_err(|e| format!("{e:?}")),
                chain.len(),
                before - volume(&b),
                r.map(|_| "ok")
            );
        }
    }
    }
}
