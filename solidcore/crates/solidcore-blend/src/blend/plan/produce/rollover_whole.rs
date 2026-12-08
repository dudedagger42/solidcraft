//! The whole roll-over producer: where the session rolled a rail over a smooth far edge of its
//! face before the trace, the whole length, that side's foot rests on the face beyond across
//! that edge on every piece the solver filled.
//!
//! Upstream: none (solidcore's; the blend track, BT-10).
//!
//! Reads `FilletSolver::rolled_faces` and `rolled_edges` (`fillet_tangent_rollover.rs`,
//! `session/tangent_rollover.rs`). Writes, on each piece of a rolled solver, the face beyond as
//! that side's support and the `Smooth` border to it in that side's `across`, with no event.
//!
//! Deviations: not ported. A rail rolled onto a sharp edge (`rolled_edges`) is the edge pipe
//! producer's (BT-12). The side is the one whose support the trace named as the face rolled off
//! or the face beyond. The border's edge is the edge the two faces share that
//! `test_manifold_tangent_rollover` finds tangent, nearest the middle of the piece's rail (as
//! `rolled_edge_point` seeds the section); it is `same_surface` where `faces_continue` proves a
//! split. `rollover_proof` is not read: proved after the trace or in closed form, the solver
//! rolls on the face beyond from the start, and a rollover the proof refuses leaves the plan of
//! the failure (`PlanStage::Failed`). The border's edge is measured from where the picked edge's
//! rail left the face rolled off (as `rolled_edge_point` seeds it), not from the rail on the face
//! beyond, so two shared seams choose the one the band crossed. Tangency probes build trims, so
//! they run on one copy of the body made at the first rolled rail.
//!
//! No test has two tangent seams between the faces (two half cylinders); the seed point is the
//! old mechanism's, so that case follows it by construction.
//!
//! Threshold: the producer picks the border's edge with the solver's own `tangency_tolerance`
//! (the old mechanism's test), not `border_at`'s 0.5 degrees. An edge between the two is `Smooth`
//! here and `Convex` or `Concave` to the border walker: a threshold difference, not a defect.

use crate::blend::fillet_geom::p1::FilletSolverId;
use crate::blend::fillet_solver::p1::test_manifold_tangent_rollover;
use crate::blend::plan::produce::{Claimed, ProduceCx};
use crate::blend::plan::support::{of_side, Side, Support};
use crate::blend::plan::track::{Chain, TrackBuilder};
use crate::geom::global_solver::SolverOperation;
use crate::kernel::Kernel;
use crate::math::{Point3, BIG_DOUBLE};
use crate::query::border::Border;
use crate::query::faces_continue::{faces_continue, Continues};
use crate::topology::edgeuse::p1 as eu;
use crate::topology::face::p4 as face_p4;
use crate::topology::{edge, Brep, EdgeId, FaceId};
use crate::{Result, SolidError};

const OP: &str = "blend::plan::produce::rollover_whole";

/// The whole roll-over producer ([`crate::blend::plan::produce::ProduceFn`]).
///
/// # Errors
/// A query on the body fails; a rolled rail's faces share no smooth edge.
pub fn produce(cx: &mut ProduceCx<'_>, _chain: &Chain, out: &mut TrackBuilder) -> Result<Claimed> {
    let mut claimed = Claimed::Nothing;
    let mut copy: Option<Brep> = None;
    let (solvers, active) = (cx.solvers, cx.active);
    for (index, solver) in solvers.iter().enumerate() {
        let Some(solver) = solver else { continue };
        let id = FilletSolverId(u32::try_from(index).unwrap_or(u32::MAX));
        if !active.is_empty() && !active.contains(&id) {
            continue;
        }
        let base = solver.base();
        for rail in 0..2 {
            let (Some(Some(onto)), Some(None)) =
                (base.rolled_faces.get(rail), base.rolled_edges.get(rail))
            else {
                continue;
            };
            let onto = *onto;
            let Some(own) = base.edgeuse(rail)? else {
                continue;
            };
            let Some(from) = eu::face(&*cx.target, own)? else {
                continue;
            };
            let mut rests = Vec::new();
            for (piece, draft) in out.drafts() {
                if draft.solver != Some(id) {
                    continue;
                }
                let Some(side) = [Side::A, Side::B].into_iter().find(|&s| {
                    matches!(*of_side(&draft.support, s), Support::Face { face } if face == onto || face == from)
                }) else {
                    continue;
                };
                let r = of_side(&draft.rails, side);
                let middle = r
                    .curve
                    .evaluate_point(cx.k, 0.5 * (r.range[0] + r.range[1]))?;
                rests.push((*piece, side, middle));
            }
            for (piece, side, middle) in rests {
                if copy.is_none() {
                    copy = Some(cx.target.clone_standing_for_self()?);
                }
                let Some(b) = copy.as_mut() else { continue };
                let seed = match eu::edge(b, own)? {
                    Some(picked) => closest_on_edge(cx.k, b, picked, middle)?.map(|(p, _)| p),
                    None => None,
                };
                let border = far_border(
                    cx.k,
                    b,
                    from,
                    onto,
                    seed.unwrap_or(middle),
                    base.tangency_tolerance,
                )?;
                out.rest(piece, side, Support::Face { face: onto }, border)?;
                claimed = Claimed::Recorded;
            }
        }
    }
    Ok(claimed)
}

/// The `Smooth` border between `from` and `onto` that a rail left `from` near `near` rolled
/// over: of the edges they share that meet tangentially within `tangency_tol_rad`, the one
/// nearest `near`. Probes run on `b`, a copy, so the blend's own body is untouched.
fn far_border(
    k: &Kernel,
    b: &mut Brep,
    from: FaceId,
    onto: FaceId,
    near: Point3,
    tangency_tol_rad: f64,
) -> Result<Border> {
    let mut best: Option<(EdgeId, f64)> = None;
    for e in face_p4::edges(b, onto, None, false, None)? {
        if !edge::faces(b, e, None)?.contains(&from)
            || !test_manifold_tangent_rollover(k, b, e, tangency_tol_rad)?.0
        {
            continue;
        }
        let Some((_, distance)) = closest_on_edge(k, b, e, near)? else {
            continue;
        };
        if best.is_none_or(|(_, d)| distance < d) {
            best = Some((e, distance));
        }
    }
    let (e, _) = best.ok_or_else(|| {
        SolidError::invalid_input(OP, "a rolled rail's faces share no smooth edge")
    })?;
    Ok(Border::Smooth {
        edge: e,
        beyond: onto,
        same_surface: faces_continue(b, from, onto, e)? == Continues::Proved,
    })
}

/// The point of edge `e` nearest `p`, found over the edge's own interval, and its distance.
fn closest_on_edge(k: &Kernel, b: &Brep, e: EdgeId, p: Point3) -> Result<Option<(Point3, f64)>> {
    let Some(curve) = edge::curve(b, e)?.cloned() else {
        return Ok(None);
    };
    let interval = edge::interval(b, e)?;
    let dropped = curve.drop_point(
        k,
        &interval,
        p,
        None,
        BIG_DOUBLE,
        None,
        SolverOperation::Minimize,
    )?;
    if !dropped.success {
        return Ok(None);
    }
    let on = curve.evaluate_point(k, dropped.parameter)?;
    Ok(Some((on, (on - p).length())))
}
