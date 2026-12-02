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

/// PROBE lf6 F2 cause 1 (not for a PR): an End on an earlier round.
#[test]
#[ignore]
fn lf6_probe_end_on_an_earlier_round() {
    all_fixes();
    for corner in [2.0, 5.0] {
        for r in [0.5, 1.0, 1.9, 3.0] {
            let b = make_box([0.0, 0.0, 0.0], [40.0, 40.0, 20.0]).unwrap();
            let ups: Vec<usize> = [[0.0, 0.0], [40.0, 0.0], [40.0, 40.0], [0.0, 40.0]]
                .iter()
                .map(|p| edge_at(&b, [p[0], p[1], 10.0]))
                .collect();
            let c = blend(&b, Blend::Round, &ups, &[corner], &[], Corners::Filled);
            let before = volume(&b);
            let top = edge_at(&b, [20.0, 0.0, 20.0]);
            let t0 = std::time::Instant::now();
            let res = blend(&b, Blend::Round, &[top], &[r], &[], Corners::Filled);
            let ms = t0.elapsed().as_millis();
            let valid = res.is_ok() && b.check(CheckLevel::All).map(|x| x.is_valid()).unwrap_or(false);
            println!(
                "LF6C corner={corner} r={r} uprights={:?} ms={ms} valid={valid} off={:.6} -> {:?}",
                c.map(|_| "ok"),
                before - volume(&b),
                res.map(|_| "ok")
            );
        }
    }
}

/// PROBE lf6 F2 cause 1 cusp (not for a PR).
#[test]
#[ignore]
fn lf6_probe_cusp_end_on_an_earlier_round() {
    all_fixes();
    for (r0, r) in [(2.0, 1.0), (2.0, 0.5), (2.0, 1.9), (2.0, 2.5)] {
        let b = make_box([0.0, 0.0, 0.0], [40.0, 40.0, 40.0]).unwrap();
        let cut = make_box([10.0, -1.0, 20.0], [20.0, 42.0, 21.0]).unwrap();
        let b = solidcore_ops::boolean::boolean(b, cut, solidcore_ops::BooleanOp::Subtract)
            .unwrap()
            .unwrap();
        let walls = [edge_at(&b, [10.0, 0.0, 30.0]), edge_at(&b, [30.0, 0.0, 30.0])];
        let w = blend(&b, Blend::Round, &walls, &[r0], &[], Corners::Filled);
        let before = volume(&b);
        let floor = edge_at(&b, [20.0, 0.0, 20.0]);
        let res = blend(&b, Blend::Round, &[floor], &[r], &[], Corners::Filled);
        let valid = res.is_ok() && b.check(CheckLevel::All).map(|x| x.is_valid()).unwrap_or(false);
        println!(
            "LF6Q r0={r0} r={r} walls={:?} valid={valid} off={:.6} -> {:?}",
            w.map(|_| "ok"),
            before - volume(&b),
            res.map(|_| "ok")
        );
    }
}

/// PROBE lf6 F2 cause 1 sphere variant of #19788 (not for a PR).
#[test]
#[ignore]
fn lf6_probe_cusp_on_a_sphere_pocket() {
    all_fixes();
    for (r0, r) in [(2.0, 2.0), (2.0, 1.0), (2.0, 0.5)] {
        let b = make_sphere([0.0, 0.0, 0.0], 50.0).unwrap();
        let cut = make_box([-20.0, -60.0, 22.0], [40.0, 120.0, 38.0]).unwrap();
        let b = solidcore_ops::boolean::boolean(b, cut, solidcore_ops::BooleanOp::Subtract)
            .unwrap()
            .unwrap();
        let top = (2500.0f64 - 400.0).sqrt();
        let walls: Vec<usize> = [-20.0, 20.0]
            .iter()
            .map(|&x| {
                let (e, d) = lf6_nearest(&b, [x, 0.0, top]);
                assert!(d < 1e-6, "{d}");
                e
            })
            .collect();
        let w = blend(&b, Blend::Round, &walls, &[r0], &[], Corners::Filled);
        let before = volume(&b);
        let (floor, d) = lf6_nearest(&b, [0.0, (2500.0f64 - 484.0).sqrt(), 22.0]);
        let res = blend(&b, Blend::Round, &[floor], &[r], &[], Corners::Filled);
        let valid = res.is_ok() && b.check(CheckLevel::All).map(|x| x.is_valid()).unwrap_or(false);
        println!(
            "LF6S r0={r0} r={r} walls={:?} floor_d={d:.1e} valid={valid} off={:.6} -> {:?}",
            w.map(|_| "ok"),
            before - volume(&b),
            res.map(|_| "ok")
        );
    }
}

fn lf6_nearest(b: &Body, p: [f64; 3]) -> (usize, f64) {
    use solidcore::query::api_queries::edge_closest_point;
    let (k, brep) = kernel_copy(b);
    let q = solidcore::Vec3::new(p[0], p[1], p[2]);
    brep.edge_list()
        .iter()
        .enumerate()
        .map(|(i, &e)| (i, edge_closest_point(&k, &brep, e, q).unwrap().closest.distance))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
}

/// PROBE lf6 F8 stand-ins (not for a PR).
#[test]
#[ignore]
fn lf6_probe_f8_curved_edges() {
    use solidcore_ops::sweep::{revolve, Curve as SC};
    use solidcore_ops::BooleanOp;
    all_fixes();
    // A: cylinder r 15 along X crossed by cylinder r 10 along Z (core#3333's twin edges)
    for seam_down in [true, false] {
    for (kind, d) in [(Blend::Chamfer, 1.0), (Blend::Round, 1.0)] {
        for z in [15.0f64, -15.0] {
            let x = make_cylinder([0.0, 0.0, 0.0], 15.0, 60.0).unwrap();
            let rows = if seam_down {
                [[0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [-30.0, 0.0, 0.0, 1.0]]
            } else {
                [[0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [1.0, 0.0, 0.0, 0.0], [-30.0, 0.0, 0.0, 1.0]]
            };
            x.transform(&rows).unwrap();
            let zc = make_cylinder([0.0, 0.0, -30.0], 10.0, 60.0).unwrap();
            let b = solidcore_ops::boolean::boolean(x, zc, BooleanOp::Union).unwrap().unwrap();
            let v0 = volume(&b);
            let (e, dist) = lf6_nearest(&b, [75.0f64.sqrt(), 5.0, z.signum() * 200.0f64.sqrt()]);
            let r = blend(&b, kind, &[e], &[d], &[], Corners::Filled);
            let valid = r.is_ok() && b.check(CheckLevel::All).map(|c| c.is_valid()).unwrap_or(false);
            println!("LF6F8 A seam_down={seam_down} {kind:?} {d} edge z={z} dist={dist:.1e} valid={valid} dv={:.6} -> {:?}", volume(&b) - v0, r.map(|_| "ok"));
        }
    }
    }
    // B: turned roller, shoulder 10 -> 13 at z = 20 (core#3327)
    let h = std::f64::consts::FRAC_1_SQRT_2;
    for (at, r) in [([13.0 * h, 13.0 * h, 20.0], 2.0), ([10.0 * h, 10.0 * h, 20.0], 2.0), ([13.0 * h, 13.0 * h, 20.0], 0.5), ([13.0 * h, 13.0 * h, 30.0], 2.0)] {
        let p = [[0.0, 0.0], [10.0, 0.0], [10.0, 20.0], [13.0, 20.0], [13.0, 30.0], [0.0, 30.0]];
        let prof: Vec<SC> = (0..p.len())
            .map(|i| {
                let (a, c) = (p[i], p[(i + 1) % p.len()]);
                SC::Line { start: [a[0], 0.0, a[1]], end: [c[0], 0.0, c[1]] }
            })
            .collect();
        let b = revolve(&prof, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 2.0 * std::f64::consts::PI, true).unwrap();
        let v0 = volume(&b);
        let (e, dist) = lf6_nearest(&b, at);
        let res = blend(&b, Blend::Round, &[e], &[r], &[], Corners::Filled);
        let valid = res.is_ok() && b.check(CheckLevel::All).map(|c| c.is_valid()).unwrap_or(false);
        println!("LF6F8 B round {r} at {at:?} dist={dist:.1e} valid={valid} dv={:.6} -> {:?}", volume(&b) - v0, res.map(|_| "ok"));
    }
    // C: #12843, cylinder r 6.75 x 60, both end circles rounded 6.74, then cut from r 7.5
    {
        let t = make_cylinder([0.0, 0.0, 0.0], 6.75, 60.0).unwrap();
        let h = 6.75 * std::f64::consts::FRAC_1_SQRT_2;
        let ends = [lf6_nearest(&t, [h, h, 0.0]).0, lf6_nearest(&t, [h, h, 60.0]).0];
        println!("LF6F8 C ends {ends:?}");
        let res = blend(&t, Blend::Round, &ends, &[6.74], &[], Corners::Filled);
        let vt = volume(&t);
        let plain = std::f64::consts::PI * 6.75 * 6.75 * 60.0;
        let valid = res.is_ok() && t.check(CheckLevel::All).map(|c| c.is_valid()).unwrap_or(false);
        println!("LF6F8 C round 6.74 valid={valid} vol={vt:.4} plain={plain:.4} -> {:?}", res.map(|_| "ok"));
        let outer = make_cylinder([0.0, 0.0, 0.0], 7.5, 60.0).unwrap();
        let vo = volume(&outer);
        let cut = solidcore_ops::boolean::boolean(outer, t, BooleanOp::Subtract);
        match cut {
            Ok(Some(c)) => println!("LF6F8 C cut vol={:.4} want={:.4}", volume(&c), vo - vt),
            other => println!("LF6F8 C cut -> {:?}", other.map(|o| o.is_some())),
        }
    }
}

/// PROBE lf6 #18506 (not for a PR): an arc from the origin to (0, 0, 25), its centre 0.788 off
/// the axis, revolved about Z (a spindle torus), the bottom cut by a 14 x 9 slot through Y.
#[test]
#[ignore]
fn lf6_probe_18506_spindle_torus_slot() {
    use solidcore_ops::sweep::{revolve, Curve as SC};
    use solidcore_ops::BooleanOp;
    all_fixes();
    let (cx, cz) = (0.7881679963871777f64, 12.5f64);
    let rr = (cx * cx + cz * cz).sqrt();
    // the arc on the +x side, from the origin up to (0, 0, 25), about (cx, 0, cz) in the XZ plane
    let a0 = (-cz).atan2(-cx);
    let a1 = (25.0 - cz).atan2(-cx);
    let (s, e) = if a1 > a0 { (a0, a1) } else { (a0, a1 + 2.0 * std::f64::consts::PI) };
    let arc = SC::Arc { center: [cx, 0.0, cz], axis: [0.0, -1.0, 0.0], reference: [1.0, 0.0, 0.0], radius: rr, start: s, end: e };
    let line = SC::Line { start: [0.0, 0.0, 25.0], end: [0.0, 0.0, 0.0] };
    let body = revolve(&[arc, line], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 2.0 * std::f64::consts::PI, true);
    let b = match body { Ok(b) => b, Err(e) => { println!("LF6T revolve -> {e:?}"); return; } };
    println!("LF6T body vol={:.4}", volume(&b));
    let cut = make_box([-7.0, -40.0, -4.5], [14.0, 80.0, 9.0]).unwrap();
    let b = solidcore_ops::boolean::boolean(b, cut, BooleanOp::Subtract).unwrap().unwrap();
    println!("LF6T cut vol={:.4}", volume(&b));
    let all = [[-7.0, 1.651952215020458e-7, 1.6241418636143585], [7.0, -4.1292499834791005, 2.350600328901952], [7.0, 4.1292499834791005, 2.350600328901952]];
    let sets: Vec<Vec<[f64; 3]>> = vec![all.to_vec(), vec![all[0]], vec![all[1]], vec![all[1], all[2]]];
    for (si, picks) in sets.iter().enumerate() {
    for r in [2.0, 1.8, 1.6, 1.4, 1.2] {
        let c = b.copy().unwrap();
        let edges: Vec<(usize, f64)> = picks.iter().map(|p| lf6_nearest(&c, *p)).collect();
        let idx: Vec<usize> = edges.iter().map(|e| e.0).collect();
        let res = blend(&c, Blend::Round, &idx, &[r], &[], Corners::Filled);
        let valid = res.is_ok() && c.check(CheckLevel::All).map(|x| x.is_valid()).unwrap_or(false);
        println!("LF6T set={si} r={r} valid={valid} -> {:?}", res.map(|_| "ok"));
    }
    }
}
