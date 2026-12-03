//! The band's room through ops (SolidCraft's taper cases): a wedge whose top face closes to a
//! point, from either end; the kernel's refusals as [`Error`]s; a radius law wider than its
//! band's room built over the face's far edge, and one whose balls fold refused, alike by each
//! variable-round call.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)] // test helpers

mod common;
#[path = "../../solidcore/tests/support/solidcraft_fixes.rs"]
mod solidcraft_fixes;

use solidcore::curve::curve::Curve;
use solidcore::math::det;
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

/// tangency-labs/solidcraft#3462's part: a 16 x 5 x 8 box with a 3 x 5 x 2.5 riser on its top,
/// the riser's foot facing -x rounded 2 (concave, from x = -10), then a slot cut open to the
/// front face (y = 48) whose wall x = -10.4505 leaves a flat strip of top 0.4505 wide before
/// that round. With `square_foot` the foot is left sharp, so the strip runs on flat to x = -8.
fn slot_beside_a_rounded_riser(square_foot: bool) -> Body {
    let b = make_box([-16.0, 43.0, 0.0], [16.0, 5.0, 8.0]).unwrap();
    let riser = make_box([-8.0, 43.0, 8.0], [3.0, 5.0, 2.5]).unwrap();
    let b = boolean::boolean(b, riser, BooleanOp::Union)
        .unwrap()
        .unwrap();
    if !square_foot {
        let foot = edge_at(&b, [-8.0, 45.5, 8.0]);
        blend(&b, Blend::Round, &[foot], &[2.0], &[], Corners::Filled).unwrap();
    }
    let slot = make_box([-12.4505, 45.5, -1.0], [2.0, 3.5, 10.0]).unwrap();
    boolean::boolean(b, slot, BooleanOp::Subtract)
        .unwrap()
        .unwrap()
}

/// The slot wall's front edge (x = -10.4505, y = 48, z 0 to 8) rounded `r`.
fn round_slot_front_edge(b: &Body, r: f64) -> Result<Blended> {
    let e = edge_at(b, [-10.4505, 48.0, 4.0]);
    blend(b, Blend::Round, &[e], &[r], &[], Corners::Filled)
}

/// tangency-labs/solidcraft#3462: the round's top End sits on the strip of flat top, whose
/// edge on the front face is 0.4505 long and ends where the strip runs on smoothly into the
/// concave round rising over it. Past a radius of 0.4505 the front rail passes that end and
/// stops on the edge's line continued, inside the front face, short of the round's arc, and
/// the global merge left the front face uncut (status 1001, `trim_leaks`). An end across the
/// strip and the round is not built yet, so with the app's fixes the round is refused as too
/// large, naming the side edge's length less the fit margin (a thousand edge tolerances, 0.01),
/// which builds; the body is left as it was. Without fixes the End takes no global merge and
/// 0.5 and 1 build as before. 0.45 builds either way, and with the riser's foot left square (no
/// rising face) 0.5 and 1 build, each to the convex round's volume.
#[test]
fn a_round_whose_end_rail_stops_short_of_its_face_is_refused_by_size() {
    let removed = |r: f64| (1.0 - std::f64::consts::FRAC_PI_4) * r * r * 8.0;
    for rig in [false, true] {
        if rig {
            session::set_thread_fixes(solidcraft_fixes::solidcraft_fix_names()).unwrap();
        } else {
            session::set_thread_fixes([]).unwrap();
        }
        let b = slot_beside_a_rounded_riser(false);
        let before = b.volume(1e-12).unwrap();
        round_slot_front_edge(&b, 0.45).unwrap();
        assert!(b.check(CheckLevel::All).unwrap().is_valid(), "rig {rig}");
        let v = b.volume(1e-12).unwrap();
        assert!(rel(v, before - removed(0.45)) < 1e-9, "rig {rig}: {v}");
        for r in [0.5, 1.0] {
            let b = slot_beside_a_rounded_riser(true);
            let before = b.volume(1e-12).unwrap();
            round_slot_front_edge(&b, r).unwrap();
            assert!(
                b.check(CheckLevel::All).unwrap().is_valid(),
                "rig {rig} r {r}"
            );
            let v = b.volume(1e-12).unwrap();
            assert!(rel(v, before - removed(r)) < 1e-9, "rig {rig} r {r}: {v}");
            let b = slot_beside_a_rounded_riser(false);
            let before = b.volume(1e-12).unwrap();
            if !rig {
                round_slot_front_edge(&b, r).unwrap();
                assert!(b.check(CheckLevel::All).unwrap().is_valid(), "r {r}");
                assert_eq!(b.solid_count().unwrap(), 1, "r {r}");
                assert!(b.volume(1e-12).unwrap() < before, "r {r}");
                continue;
            }
            let size = match round_slot_front_edge(&b, r) {
                Err(Error::TooLarge {
                    size,
                    kind: FitKind::Radius,
                    why: Some(RoomReason::RailLeavesFace),
                    ..
                }) => size,
                other => panic!("r {r}: not the sized refusal: {other:?}"),
            };
            assert!(size > 0.4395 && size < 0.4505, "r {r}: {size}");
            assert_eq!(
                b.volume(1e-12).unwrap().to_bits(),
                before.to_bits(),
                "r {r}"
            );
            round_slot_front_edge(&b, size).unwrap();
            assert!(b.check(CheckLevel::All).unwrap().is_valid(), "r {r}");
            assert_eq!(b.solid_count().unwrap(), 1, "r {r}");
        }
    }
}

/// #19967's knee (case 3): the side silhouette, in (y, z), extruded along x from 0 to 5,
/// counterclockwise.
const KNEE_SIDE: [[f64; 2]; 8] = [
    [0.0, 0.0],
    [10.0, 0.0],
    [10.0, 1.0],
    [9.531_835_411_215_479, 1.675_561_720_794_196],
    [6.0, 3.0],
    [4.0, 3.0],
    [0.468_164_588_784_522_3, 1.675_561_720_794_196],
    [0.0, 1.0],
];

/// #19967's knee (case 3): the outline, in (x, y), extruded along z from -1 to 4,
/// counterclockwise.
const KNEE_OUTLINE: [[f64; 2]; 12] = [
    [1.5, 0.0],
    [3.5, 0.0],
    [4.121_267_812_518_166, 0.485_071_250_072_665_94],
    [5.0, 4.0],
    [5.0, 6.0],
    [4.121_267_812_518_166, 9.514_928_749_927_334],
    [3.5, 10.0],
    [1.5, 10.0],
    [0.878_732_187_481_833_5, 9.514_928_749_927_334],
    [0.0, 6.0],
    [0.0, 4.0],
    [0.878_732_187_481_833_5, 0.485_071_250_072_665_94],
];

/// The knee: the silhouette's prism along x and the outline's along z, intersected. Each of
/// its four sloped edges (outline wall against the upper silhouette slope) ends at an outline
/// corner where the upper slope is only 0.017 wide before it creases down onto the lower one.
fn knee() -> Body {
    use solidcore::boolean::api_brep::boolean_intersection;
    use solidcore::kernel::Kernel;
    built(|k| {
        let polygon = |pts: Vec<Vec3>| -> Vec<Curve> {
            (0..pts.len())
                .map(|i| {
                    Curve::from(create_line_segment(pts[i], pts[(i + 1) % pts.len()]).unwrap())
                })
                .collect()
        };
        let extrude = |k: &mut Kernel, curves: &[Curve], h: f64| {
            let refs: Vec<Option<&Curve>> = curves.iter().map(Some).collect();
            create_taper_extrude(k, &refs, h, 0.0, 3, false)
        };
        let side = polygon(
            KNEE_SIDE
                .iter()
                .map(|p| Vec3::new(0.0, p[0], p[1]))
                .collect(),
        );
        let side = extrude(k, &side, 5.0)?;
        let outline = polygon(
            KNEE_OUTLINE
                .iter()
                .map(|p| Vec3::new(p[0], p[1], -1.0))
                .collect(),
        );
        let outline = extrude(k, &outline, 5.0)?;
        boolean_intersection(k, side, outline)
    })
}

/// A half-space `n . p <= c`, `n` a unit vector.
type Half = ([f64; 3], f64);

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: [f64; 3]) -> [f64; 3] {
    let l = det::sqrt(dot(a, a));
    [a[0] / l, a[1] / l, a[2] / l]
}

fn add(a: [f64; 3], b: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s]
}

/// The half-spaces of a counterclockwise polygon's prism, in the plane of axes `u` and `v`.
fn polygon_halves(pts: &[[f64; 2]], u: usize, v: usize) -> Vec<Half> {
    (0..pts.len())
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            let mut n = [0.0; 3];
            n[u] = b[1] - a[1];
            n[v] = a[0] - b[0];
            let n = unit(n);
            let mut at = [0.0; 3];
            at[u] = a[0];
            at[v] = a[1];
            (n, dot(n, at))
        })
        .collect()
}

/// The knee's half-spaces: the silhouette's (in y, z) then the outline's (in x, y).
fn knee_halves() -> Vec<Half> {
    let mut h = polygon_halves(&KNEE_SIDE, 1, 2);
    h.extend(polygon_halves(&KNEE_OUTLINE, 0, 1));
    h
}

/// The volume of the convex polytope `halves` bound, in closed form: its vertices where three
/// planes meet within the rest, each face's polygon about its centroid, and the cones from the
/// polytope's centroid over the faces. A plane given twice counts once.
fn polytope_volume(given: &[Half]) -> f64 {
    let mut halves: Vec<Half> = Vec::new();
    for &(m, d) in given {
        let twice = halves
            .iter()
            .any(|&(n, e)| dot(add(m, n, -1.0), add(m, n, -1.0)) < 1e-24 && (d - e).abs() < 1e-12);
        if !twice {
            halves.push((m, d));
        }
    }
    let n = halves.len();
    let mut on: Vec<Vec<[f64; 3]>> = vec![Vec::new(); n];
    for i in 0..n {
        for j in i + 1..n {
            for l in j + 1..n {
                let [(a, ca), (b, cb), (c, cc)] = [halves[i], halves[j], halves[l]];
                let det = dot(a, cross(b, c));
                if det.abs() < 1e-12 {
                    continue;
                }
                let p = add(
                    add(cross(b, c).map(|x| x * ca / det), cross(c, a), cb / det),
                    cross(a, b),
                    cc / det,
                );
                if halves.iter().all(|&(m, d)| dot(m, p) <= d + 1e-9) {
                    for f in [i, j, l] {
                        if !on[f]
                            .iter()
                            .any(|q| dot(add(*q, p, -1.0), add(*q, p, -1.0)) < 1e-18)
                        {
                            on[f].push(p);
                        }
                    }
                }
            }
        }
    }
    let all: Vec<[f64; 3]> = on.iter().flatten().copied().collect();
    let g = all
        .iter()
        .fold([0.0; 3], |s, p| add(s, *p, 1.0 / all.len() as f64));
    let mut volume = 0.0;
    for (f, pts) in on.iter().enumerate() {
        if pts.len() < 3 {
            continue;
        }
        let (m, d) = halves[f];
        let c = pts
            .iter()
            .fold([0.0; 3], |s, p| add(s, *p, 1.0 / pts.len() as f64));
        let x = unit(add(pts[0], c, -1.0));
        let y = cross(m, x);
        let mut ring = pts.clone();
        // counterclockwise about `m` from `x`: by half turn, then by the turn between them
        ring.sort_by(|p, q| {
            let at = |p: &[f64; 3]| {
                let r = add(*p, c, -1.0);
                let (u, v) = (dot(r, x), dot(r, y));
                (u32::from(v < 0.0 || (v == 0.0 && u < 0.0)), u, v)
            };
            let ((hp, up, vp), (hq, uq, vq)) = (at(p), at(q));
            hp.cmp(&hq).then((uq * vp).total_cmp(&(up * vq)))
        });
        let mut area = 0.0;
        for i in 0..ring.len() {
            area += dot(cross(ring[i], ring[(i + 1) % ring.len()]), m) / 2.0;
        }
        volume += area * (d - dot(m, g)) / 3.0;
    }
    volume
}

/// The half-space an equal chamfer of `d` keeps of the convex edge through `p` between the
/// planes of `a` and `b`: behind the plane through both contact lines.
fn chamfer_half(a: Half, b: Half, p: [f64; 3], d: f64) -> Half {
    let along = unit(cross(a.0, b.0));
    let into = |n: [f64; 3], other: [f64; 3]| {
        let i = unit(cross(n, along));
        if dot(i, other) > 0.0 {
            i.map(|x| -x)
        } else {
            i
        }
    };
    let (ia, ib) = (into(a.0, b.0), into(b.0, a.0));
    let m = unit(add(ia, ib, 1.0)).map(|x| -x);
    (m, dot(m, add(p, ia, d)))
}

/// The knee's four sloped edges, each a point on it and its two faces' half-spaces (outline
/// wall, upper silhouette slope) among [`knee_halves`].
fn knee_slopes() -> [([f64; 3], usize, usize); 4] {
    let wall = |i: usize| 8 + i;
    [
        ([4.5, 2.0, 2.25], wall(2), 5),
        ([4.5, 8.0, 2.25], wall(4), 3),
        ([0.5, 8.0, 2.25], wall(8), 3),
        ([0.5, 2.0, 2.25], wall(10), 5),
    ]
}

/// #19967 case 3: the knee's sloped edges end at outline corners where the upper slope runs
/// on only 0.017 before it creases down, so a chamfer wider than that cannot end there on the
/// slope. The part is convex and the edges and the faces round their ends flat, so the chamfer
/// carried on until it leaves the part takes exactly the part's material beyond its plane: the
/// knee kept within each chamfer's half-space, a convex polytope whose volume is closed form.
/// Each edge alone at 0.02 and 0.5 is built so (the run-out), valid, one solid; at 0.0169,
/// within the sliver, the blend executives build the same.
#[test]
fn a_chamfer_running_across_a_sliver_at_its_edges_end_is_carried_on() {
    all_fixes();
    let halves = knee_halves();
    let part = polytope_volume(&halves);
    let b = knee();
    assert!(rel(volume(&b), part) < 1e-9, "{} vs {part}", volume(&b));
    for (p, wall, slope) in knee_slopes() {
        for d in [0.0169, 0.02, 0.5] {
            let c = b.copy().unwrap();
            let e = edge_at(&c, p);
            let r = blend(&c, Blend::Chamfer, &[e], &[d], &[], Corners::Filled);
            assert!(r.is_ok(), "{p:?} d {d}: {r:?}");
            assert!(c.check(CheckLevel::All).unwrap().is_valid(), "{p:?} d {d}");
            assert_eq!(c.solid_count().unwrap(), 1, "{p:?} d {d}");
            let mut kept = halves.clone();
            kept.push(chamfer_half(halves[wall], halves[slope], p, d));
            let want = polytope_volume(&kept);
            let v = volume(&c);
            eprintln!("{p:?} d {d}: {v} want {want} part {part}");
            assert!(rel(v, want) < 1e-8, "{p:?} d {d}: {v} vs {want}");
        }
    }
}

/// #19967 case 3 as reported: the knee's four sloped edges in one chamfer feature. The lines
/// of the two edges on each side meet at (5.25, 5, 3.375) and (-0.25, 5, 3.375), outside the
/// part, but the edges themselves stay 2 apart, farther than both chamfers reach: one feature
/// takes what each chamfer carried on takes, the knee kept within all four half-spaces, and
/// the same as the four chamfered one after another. Too large for the faces beside the edges,
/// it is refused, the part untouched.
#[test]
fn chamfers_running_across_slivers_at_four_edges_ends_build_in_one_feature() {
    all_fixes();
    let halves = knee_halves();
    let b = knee();
    for d in [0.02, 0.5] {
        let c = b.copy().unwrap();
        let edges: Vec<usize> = knee_slopes().iter().map(|s| edge_at(&c, s.0)).collect();
        let r = blend(&c, Blend::Chamfer, &edges, &[d], &[], Corners::Filled);
        assert!(r.is_ok(), "d {d}: {r:?}");
        assert!(c.check(CheckLevel::All).unwrap().is_valid(), "d {d}");
        assert_eq!(c.solid_count().unwrap(), 1, "d {d}");
        let mut kept = halves.clone();
        for (p, wall, slope) in knee_slopes() {
            kept.push(chamfer_half(halves[wall], halves[slope], p, d));
        }
        let want = polytope_volume(&kept);
        let v = volume(&c);
        assert!(rel(v, want) < 1e-8, "d {d}: {v} vs {want}");
        let each = b.copy().unwrap();
        for (p, _, _) in knee_slopes() {
            let e = edge_at(&each, p);
            blend(&each, Blend::Chamfer, &[e], &[d], &[], Corners::Filled).unwrap();
        }
        assert!(
            rel(volume(&each), v) < 1e-9,
            "d {d}: {} vs {v}",
            volume(&each)
        );
        assert_eq!(each.counts().unwrap(), c.counts().unwrap(), "d {d}");
    }
    let c = b.copy().unwrap();
    let before = c.to_record().unwrap().0;
    let edges: Vec<usize> = knee_slopes().iter().map(|s| edge_at(&c, s.0)).collect();
    let r = blend(&c, Blend::Chamfer, &edges, &[4.0], &[], Corners::Filled);
    assert!(r.is_err(), "{r:?}");
    assert_eq!(c.to_record().unwrap().0, before);
}
