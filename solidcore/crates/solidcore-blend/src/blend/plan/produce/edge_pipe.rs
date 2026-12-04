//! The edge pipe producer: where a round's rail rolled onto a sharp edge, the foot of that side
//! rests on the edge's pipe.
//!
//! Upstream: none (solidcore's; the blend track, BT-12).
//!
//! Reads `FilletSolver::rolled_edges` and `rolled_faces` (`edge_support.rs`,
//! `session/tangent_rollover.rs`), each solver geometry's rails and `FilletSolver::edgeuses`.
//! Writes, at the start of each piece of a solver whose rail rolled onto an edge, a `Switch`
//! of that side across `Border::Convex` (the edge, the face beyond it) with `SwitchChoice::Pipe`
//! onto `Support::EdgePipe`, the piece's rails unchanged.
//!
//! Deviations: not ported. The roll is decided before the trace for the solver's whole length,
//! so the switch lies at each of its pieces' start and the whole piece rests on the pipe. The
//! side, the rails and the piece's place are found as the trace producer finds them; the
//! switch's place is the rolled rail's end nearer the track's start (on the edge), not the
//! ball's centre.

use crate::blend::fillet_geom::p1::FilletGeom;
use crate::blend::fillet_solver::p1::RolledEdge;
use crate::blend::plan::event::{Place, SwitchChoice};
use crate::blend::plan::piece::Rail;
use crate::blend::plan::produce::trace::edge_arc;
use crate::blend::plan::produce::{Claimed, ProduceCx};
use crate::blend::plan::support::{Side, Support};
use crate::blend::plan::track::{Chain, TrackBuilder};
use crate::geom::extent1d::Extent1d;
use crate::kernel::Kernel;
use crate::math::Point3;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::query::api_queries::curve_closest_point;
use crate::query::border::Border;
use crate::topology::edgeuse::p1 as eu;
use crate::topology::{edge, Brep, EdgeId, EdgeuseId, FaceId};
use crate::{Result, SolidError};

const OP: &str = "blend::plan::produce::edge_pipe";

/// One solver on the chain: its chain edge, whether its second edge use is side A, and its
/// edge uses' faces in side order.
struct OnChain {
    at: usize,
    flip: bool,
    faces: [FaceId; 2],
}

/// One switch to write: a rolled side of one solver geometry's piece.
struct Roll {
    side: Side,
    at: Place,
    border: Border,
    pipe: Support,
    rails: [Rail; 2],
}

/// The edge pipe producer ([`crate::blend::plan::produce::ProduceFn`]).
///
/// # Errors
/// A query on the body or the session's pseudo B-rep fails, a solver's rail rolled onto an
/// edge names no face beyond it, or no piece holds a switch's place.
pub fn produce(cx: &mut ProduceCx<'_>, chain: &Chain, out: &mut TrackBuilder) -> Result<Claimed> {
    let Some(first) = chain.edges.first() else {
        return Ok(Claimed::Nothing);
    };
    let Some(reference) = first_use_of(cx, first.edge)? else {
        return Ok(Claimed::Nothing);
    };
    let along = (eu::orientation(&*cx.target, reference)? == OrientType::Same) != first.reversed;
    let mut rolls = Vec::new();
    for (at, ce) in chain.edges.iter().enumerate() {
        for (index, solver) in cx.solvers.iter().enumerate() {
            let Some(solver) = solver else { continue };
            let base = solver.base();
            if !live(cx, index) || base.rolled_edges.iter().all(Option::is_none) {
                continue;
            }
            let [Some(u0), Some(u1)] = base.edgeuses else {
                continue;
            };
            if eu::edge(&*cx.target, u0)? != Some(ce.edge) {
                continue;
            }
            let same = (eu::orientation(&*cx.target, u0)? == OrientType::Same) != ce.reversed;
            let flip = same != along;
            let on = OnChain {
                at,
                flip,
                faces: sided([face_of(&*cx.target, u0)?, face_of(&*cx.target, u1)?], flip),
            };
            for (rail, rolled) in base.rolled_edges.iter().enumerate() {
                let Some(rolled) = *rolled else { continue };
                let beyond = base
                    .rolled_faces
                    .get(rail)
                    .copied()
                    .flatten()
                    .ok_or_else(|| {
                        SolidError::invalid_input(
                            OP,
                            "a rail rolled onto an edge names no face beyond it",
                        )
                    })?;
                for &g in &base.fillet_geoms {
                    if let Some(r) =
                        roll(cx, chain, &on, cx.pseudo.geom(g)?, rail, rolled, beyond)?
                    {
                        rolls.push(r);
                    }
                }
            }
        }
    }
    if rolls.is_empty() {
        return Ok(Claimed::Nothing);
    }
    rolls.sort_by(|a, b| a.at.t.total_cmp(&b.at.t));
    for r in rolls {
        out.switch(
            r.side,
            r.at,
            r.border,
            SwitchChoice::Pipe,
            r.pipe,
            r.rails,
            0.0,
            cx.tol,
        )?;
    }
    Ok(Claimed::Recorded)
}

/// Whether solver `index` is one the executive builds from.
fn live(cx: &ProduceCx<'_>, index: usize) -> bool {
    cx.active.is_empty()
        || cx
            .active
            .iter()
            .any(|id| usize::try_from(id.0).ok() == Some(index))
}

/// `pair` in side order: swapped when `flip`.
const fn sided<T: Copy>(pair: [T; 2], flip: bool) -> [T; 2] {
    let [a, b] = pair;
    if flip {
        [b, a]
    } else {
        [a, b]
    }
}

/// The first edge use of the solver on `e`, if a solver blends it.
fn first_use_of(cx: &ProduceCx<'_>, e: EdgeId) -> Result<Option<EdgeuseId>> {
    for (index, solver) in cx.solvers.iter().enumerate() {
        let Some(solver) = solver else { continue };
        if !live(cx, index) {
            continue;
        }
        if let Some(u0) = solver.base().edgeuses[0] {
            if eu::edge(&*cx.target, u0)? == Some(e) {
                return Ok(Some(u0));
            }
        }
    }
    Ok(None)
}

fn face_of(b: &Brep, u: EdgeuseId) -> Result<FaceId> {
    eu::face(b, u)?.ok_or_else(|| SolidError::invalid_input(OP, "a solver's edge use has no face"))
}

/// The switch of solver rail `rail`, rolled onto `rolled` with `beyond` past it, on the piece
/// of the geometry `geom`; `None` for a geometry without both rails.
fn roll(
    cx: &ProduceCx<'_>,
    chain: &Chain,
    on: &OnChain,
    geom: &FilletGeom,
    rail: usize,
    rolled: RolledEdge,
    beyond: FaceId,
) -> Result<Option<Roll>> {
    let [Some(mut r0), Some(mut r1)] = sided(geom.rails, on.flip) else {
        return Ok(None);
    };
    let on_face =
        |r: EdgeId| -> Result<Option<FaceId>> { Ok(cx.pseudo.fillet_edge(r)?.original_face()) };
    let [fa, fb] = on.faces;
    // the rails name their faces: they win over the edge uses' orientation, as in the trace
    let swapped = on_face(r0)? == Some(fb) || on_face(r1)? == Some(fa);
    if swapped {
        core::mem::swap(&mut r0, &mut r1);
    }
    let side = if ((rail == 1) != on.flip) != swapped {
        Side::B
    } else {
        Side::A
    };
    let rails = [rail_of(cx, r0)?, rail_of(cx, r1)?];
    let (mut t0, mut t1) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut start = None;
    for (s, r) in rails.iter().enumerate() {
        for u in r.range {
            let p = r.curve.evaluate_point(cx.k, u)?;
            let t = t_of(cx.k, &*cx.target, chain, on.at, p, cx.tol)?;
            t0 = t0.min(t);
            t1 = t1.max(t);
            if s == side as usize && start.is_none_or(|(least, _)| t < least) {
                start = Some((t, p));
            }
        }
    }
    if chain.closed && chain.edges.len() == 1 && t1 - t0 <= cx.tol {
        t0 = 0.0;
    }
    let Some((_, point)) = start else {
        return Ok(None);
    };
    Ok(Some(Roll {
        side,
        at: Place { t: t0, point },
        border: Border::Convex {
            edge: rolled.edge,
            beyond,
        },
        pipe: Support::EdgePipe {
            edge: rolled.edge,
            fan: rolled.fan,
        },
        rails,
    }))
}

/// The rail edge `e` of the pseudo B-rep as a rail, over the stretch the trace gives it.
fn rail_of(cx: &ProduceCx<'_>, e: EdgeId) -> Result<Rail> {
    let b = cx.pseudo.brep();
    let curve = edge::curve(b, e)?
        .cloned()
        .ok_or_else(|| SolidError::invalid_input(OP, "a rail edge has no curve"))?;
    let mut range = edge::interval(b, e).map(|i| [i.min(), i.max()])?;
    if !(range[0].is_finite() && range[1].is_finite() && range[0] <= range[1]) {
        let natural = curve.natural_interval();
        range = [natural.min(), natural.max()];
    }
    if let (Some(v0), Some(v1)) = (edge::start_vertex(b, e)?, edge::end_vertex(b, e)?) {
        let at = |v| -> Result<f64> {
            Ok(curve_closest_point(cx.k, &curve, b.vertex(v)?.point)?.parameter)
        };
        let (u0, u1) = (at(v0)?, at(v1)?);
        if v0 != v1 && u0 != u1 {
            range = [u0.min(u1), u0.max(u1)];
        }
    }
    Ok(Rail {
        curve,
        range,
        pseudo_edge: Some(e),
    })
}

/// The track parameter of `p` on chain edge `own`, as the trace measures it.
fn t_of(k: &Kernel, b: &Brep, chain: &Chain, own: usize, p: Point3, tol: f64) -> Result<f64> {
    let Some(ce) = chain.edges.get(own) else {
        return Err(SolidError::invalid_input(OP, "a solver off its chain"));
    };
    let curve = edge::curve(b, ce.edge)?
        .ok_or_else(|| SolidError::invalid_input(OP, "a picked edge has no curve"))?;
    let interval = edge::interval(b, ce.edge)?;
    let mut u = curve_closest_point(k, curve, p)?.parameter;
    if !(interval.min()..=interval.max()).contains(&u) {
        let natural = curve.natural_interval();
        let period = natural.max() - natural.min();
        if period.is_finite() && period > 0.0 {
            for shifted in [u + period, u - period] {
                if (interval.min()..=interval.max()).contains(&shifted) {
                    u = shifted;
                }
            }
        }
    }
    let u = u.clamp(interval.min(), interval.max());
    let from = if ce.reversed {
        edge::end_vertex(b, ce.edge)?
    } else {
        edge::start_vertex(b, ce.edge)?
    };
    let low_first = match from {
        Some(v) => {
            let at = b.vertex(v)?.point;
            curve.evaluate_point(k, interval.min())?.distance(at)
                <= curve.evaluate_point(k, interval.max())?.distance(at)
        }
        None => !ce.reversed,
    };
    let stretch = if low_first {
        Extent1d::from_min_max(interval.min(), u)
    } else {
        Extent1d::from_min_max(u, interval.max())
    };
    Ok(ce.t0 + edge_arc(k, b, ce.edge, &stretch, tol)?)
}
