//! The carried face producer: where a flat face beside a straight concave chain edge is one a
//! blend can be carried on past (`carried_face::carried_faces`), the `Smooth` borders of that
//! face the band crosses between the edge and the foot.
//!
//! Upstream: none (solidcore's; the blend track, BT-14).
//!
//! Reads `carried_face::carried_faces`. Writes, on each piece over such an edge whose foot rests
//! on a carried face, or on the face beyond one of its `Smooth` borders (the session rolled it
//! over), the `Smooth` borders of that face that lie nearer the edge than the foot's rail, in
//! that side's `across`, nearest the edge first, with no event and no change of support.
//!
//! Deviations: not ported. The reach `carried_faces` is asked with is the application's: a
//! round's radius, a chord, a chamfer's larger distance or its distance by an angle; a variable
//! radius carries nothing. A border lies inside the band where its edge comes nearer the chain
//! edge than the middle of the piece's rail lies from the edge's line. An edge is smooth by
//! `test_manifold_tangent_rollover` at the solver's tangency tolerance, as for the whole
//! roll-over producer, and `same_surface` where `faces_continue` proves a split. The application
//! carries a face only for a single pick after the plain blend is refused; this records it on
//! every chain edge of every session. A border is judged at the rail's middle, so one crossed
//! partway is recorded on the whole piece (a partway switch is BT-11's). The border's nearness
//! is the least 3D distance between its edge and the chain edge.

use crate::blend::carried_face::{carried_faces, CarriedFace};
use crate::blend::fillet_executive::session::SolverObject;
use crate::blend::fillet_solver::p1::test_manifold_tangent_rollover;
use crate::blend::plan::produce::{Claimed, ProduceCx};
use crate::blend::plan::support::{of_side, Side, Support};
use crate::blend::plan::track::{Chain, ChainEdge, PieceId, TrackBuilder};
use crate::curve::curve::p9::CurveSolveOptions;
use crate::geom::global_solver::{SolutionRequested, SolverOperation};
use crate::math::Point3;
use crate::query::border::Border;
use crate::query::faces_continue::{faces_continue, Continues};
use crate::surface::procedural_blend::chamfer::ChamferSize;
use crate::surface::surface::p4::NoObject;
use crate::topology::face::p4 as face_p4;
use crate::topology::{edge, Brep, EdgeId, FaceId};
use crate::Result;

/// A foot over a chain edge: its piece, side and support, and the middle of its rail.
type Foot = (PieceId, Side, Support, Point3);

/// The carried face producer ([`crate::blend::plan::produce::ProduceFn`]).
///
/// # Errors
/// A query on the body fails.
pub fn produce(cx: &mut ProduceCx<'_>, chain: &Chain, out: &mut TrackBuilder) -> Result<Claimed> {
    let mut claimed = Claimed::Nothing;
    for link in &chain.edges {
        let Some((solver, feet)) = feet_over(cx, link, out)? else {
            continue;
        };
        let tangency = solver.base().tangency_tolerance;
        let Some(reach) = reach(solver).filter(|r| r.is_finite() && *r > 0.0) else {
            continue;
        };
        for carried in carried_faces(cx.k, cx.target, link.edge, reach)? {
            let borders = smooth_borders(cx, carried.face, link.edge, tangency)?;
            let on_side = |f: FaceId| {
                f == carried.face
                    || borders
                        .iter()
                        .any(|(_, b)| b.beyond().is_some_and(|x| x == f))
            };
            let on = feet.iter().filter(|(_, _, support, _)| match *support {
                Support::Face { face } | Support::Continued { face, .. } => on_side(face),
                Support::EdgePipe { .. } | Support::Blend { .. } => false,
            });
            for &(piece, side, support, middle) in on {
                let foot = off_line(&carried, middle);
                for (gap, border) in &borders {
                    if *gap < foot - cx.tol {
                        out.rest(piece, side, support, *border)?;
                        claimed = Claimed::Recorded;
                    }
                }
            }
        }
    }
    Ok(claimed)
}

/// The solver of the first piece of `out` over the chain edge `link` (longer than the
/// tolerance in common) that names one, and every foot of those pieces.
fn feet_over<'a>(
    cx: &ProduceCx<'a>,
    link: &ChainEdge,
    out: &TrackBuilder,
) -> Result<Option<(&'a SolverObject, Vec<Foot>)>> {
    let solvers: &'a [Option<SolverObject>] = cx.solvers;
    let mut solver = None;
    let mut feet = Vec::new();
    for (id, draft) in out.drafts() {
        let common = draft.spine.t1.min(link.t1) - draft.spine.t0.max(link.t0);
        if common <= cx.tol {
            continue;
        }
        if solver.is_none() {
            solver = draft
                .solver
                .and_then(|s| solvers.get(usize::try_from(s.0).ok()?)?.as_ref());
        }
        for side in [Side::A, Side::B] {
            let r = of_side(&draft.rails, side);
            let middle = r
                .curve
                .evaluate_point(cx.k, 0.5 * (r.range[0] + r.range[1]))?;
            feet.push((*id, side, *of_side(&draft.support, side), middle));
        }
    }
    Ok(solver.map(|s| (s, feet)))
}

/// How far a blend of `solver` reaches from its edge, as the application asks
/// `carried_faces`: `None` for a variable radius.
fn reach(solver: &SolverObject) -> Option<f64> {
    if let Some(chamfer) = &solver.base().chamfer {
        return Some(match chamfer.size {
            ChamferSize::Distances([a, b]) => a.max(b),
            ChamferSize::DistanceAngle { distance, .. } | ChamferSize::Chord(distance) => distance,
        });
    }
    match solver {
        SolverObject::ConstantRadius(s) => Some(s.fillet_radii[0].abs()),
        SolverObject::SurfaceSurface(s) => Some(s.base.fillet_radii[0].abs()),
        SolverObject::ConstantDistance(s) => Some(s.distance),
        SolverObject::VariableRadius(_) => None,
    }
}

/// The distance of `p` from the line of the carried face's edge.
fn off_line(carried: &CarriedFace, p: Point3) -> f64 {
    let v = p - carried.origin;
    (v - carried.along * v.dot(carried.along)).length()
}

/// The `Smooth` borders of `face` other than `along`, each with how near its edge comes to
/// `along`, nearest first.
fn smooth_borders(
    cx: &mut ProduceCx<'_>,
    face: FaceId,
    along: EdgeId,
    tangency_tol_rad: f64,
) -> Result<Vec<(f64, Border)>> {
    let mut found: Vec<(f64, Border)> = Vec::new();
    for e in face_p4::edges(&*cx.target, face, None, false, None)? {
        if e == along {
            continue;
        }
        let Some(beyond) = edge::faces(&*cx.target, e, None)?
            .into_iter()
            .find(|&f| f != face)
        else {
            continue;
        };
        if !test_manifold_tangent_rollover(cx.k, cx.target, e, tangency_tol_rad)?.0 {
            continue;
        }
        let b: &Brep = cx.target;
        let Some(gap) = gap(cx, b, e, along)? else {
            continue;
        };
        let border = Border::Smooth {
            edge: e,
            beyond,
            same_surface: faces_continue(b, face, beyond, e)? == Continues::Proved,
        };
        if !found.iter().any(|(_, x)| *x == border) {
            found.push((gap, border));
        }
    }
    found.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    Ok(found)
}

/// The least distance between the edges `a` and `b` over their intervals.
fn gap(cx: &ProduceCx<'_>, body: &Brep, a: EdgeId, b: EdgeId) -> Result<Option<f64>> {
    let (Some(ca), Some(cb)) = (edge::curve(body, a)?, edge::curve(body, b)?) else {
        return Ok(None);
    };
    let solutions = ca.global_curve_solve::<NoObject>(
        cx.k,
        &edge::interval(body, a)?,
        cb,
        &edge::interval(body, b)?,
        SolverOperation::Minimize,
        cx.tol,
        &CurveSolveOptions::default(),
        SolutionRequested::Single,
    )?;
    let Some(s) = solutions.get(0) else {
        return Ok(None);
    };
    Ok(Some(
        ca.evaluate_point(cx.k, s.start.param(0)?)?
            .distance(cb.evaluate_point(cx.k, s.start.param(1)?)?),
    ))
}
