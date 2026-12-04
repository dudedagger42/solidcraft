//! The plain trace producer: one piece per solver geometry, its rails the geometry's, each
//! foot on the face beside the picked edge.
//!
//! Upstream: none (solidcore's; the blend track, BT-03).
//!
//! Reads each solver's `FilletGeom` (`rails`, `exact_class`, `deviations`) and
//! `FilletSolver::edgeuses`. Writes one piece per solver geometry with `Support::Face` on both
//! sides (the face a rail's pseudo-B-rep edge names, else the edge use's), placed on the track
//! by the ends of its rails, each taken to the picked edge's closest point. Where one side's
//! face changes from one piece to the next across an edge that only splits one surface, it
//! writes that `Switch` (a representation border). Where two pieces on the same faces meet at
//! a vertex the seam of a side's face arrives at, it writes a `Switch` across that seam.
//!
//! Deviations: not ported. Side A of each chain edge is the edge use whose orientation, taken
//! the way the chain runs over that edge, is that of the first chain edge's first edge use (on a consistently
//! oriented body the face on one side of the run is always on the same side); each rail goes
//! to the side of the face its pseudo-B-rep edge names (`FilletEdge::orig_face`). A border is
//! written only where `query::faces_continue` proves it a split; any other change of face at
//! a vertex is left to the vertex's own event (the vertex region producer, BT-16). A rail of
//! a geometry that is not its first (`other_rails1`, `other_rails2`) is not read.

use crate::blend::fillet_geom::p1::{FilletGeom, FilletSolverId};
use crate::blend::ids::FilletGeomId;
use crate::blend::plan::event::{EventKind, EventSource, Place, Resolution, SwitchChoice};
use crate::blend::plan::piece::{Enclosure, Rail, SpineRange};
use crate::blend::plan::produce::{Claimed, ProduceCx};
use crate::blend::plan::support::{Side, Support};
use crate::blend::plan::track::{Chain, PieceDraft, TrackBuilder};
use crate::geom::extent1d::Extent1d;
use crate::kernel::Kernel;
use crate::math::Point3;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::query::api_queries::curve_closest_point;
use crate::query::border::Border;
use crate::query::faces_continue::{faces_continue, Continues};
use crate::topology::edgeuse::p1 as eu;
use crate::topology::topology_traverser::face_edges;
use crate::topology::{edge, vertex, Brep, EdgeId, EdgeuseId, FaceId};
use crate::{Result, SolidError};

const OP: &str = "blend::plan::produce::trace";

/// Where one solver lies on the chain: its chain edge, its edge uses in side order, their
/// faces and its id.
struct OnChain {
    at: usize,
    /// The solver's second edge use is side A.
    flip: bool,
    faces: [FaceId; 2],
    solver: FilletSolverId,
}

/// The plain trace producer ([`crate::blend::plan::produce::ProduceFn`]).
///
/// # Errors
/// A query on the body or the session's pseudo B-rep fails.
pub fn produce(cx: &mut ProduceCx<'_>, chain: &Chain, out: &mut TrackBuilder) -> Result<Claimed> {
    let Some(first) = chain.edges.first() else {
        return Ok(Claimed::Nothing);
    };
    let Some(reference) = first_use_of(cx, first.edge)? else {
        return Ok(Claimed::Nothing);
    };
    // side A is the first chain edge's first edge use's (design §2.3): `along` is that use's
    // orientation run the chain's way
    let along = (eu::orientation(&*cx.target, reference)? == OrientType::Same) != first.reversed;
    let mut drafts: Vec<(usize, PieceDraft)> = Vec::new();
    for (at, ce) in chain.edges.iter().enumerate() {
        for (index, solver) in cx.solvers.iter().enumerate() {
            let Some(solver) = solver else { continue };
            let live = cx.active.is_empty()
                || cx
                    .active
                    .iter()
                    .any(|id| usize::try_from(id.0).ok() == Some(index));
            if !live {
                continue;
            }
            let base = solver.base();
            let [Some(u0), Some(u1)] = base.edgeuses else {
                continue;
            };
            if eu::edge(&*cx.target, u0)? != Some(ce.edge) {
                continue;
            }
            let same = (eu::orientation(&*cx.target, u0)? == OrientType::Same) != ce.reversed;
            let flip = same != along;
            let [ua, ub] = sided([u0, u1], flip);
            let on = OnChain {
                at,
                flip,
                faces: [face_of(&*cx.target, ua)?, face_of(&*cx.target, ub)?],
                solver: FilletSolverId(u32::try_from(index).unwrap_or(u32::MAX)),
            };
            for &g in &base.fillet_geoms {
                if let Some(d) = draft(cx, chain, &on, cx.pseudo.geom(g)?, g)? {
                    drafts.push((at, d));
                }
            }
        }
    }
    if drafts.is_empty() {
        return Ok(Claimed::Nothing);
    }
    drafts.sort_by(|(_, a), (_, b)| a.spine.t0.total_cmp(&b.spine.t0));
    for pair in drafts.windows(2) {
        if let [(i, early), (j, late)] = pair {
            if early.support == late.support {
                if i != j {
                    seams(cx, chain, *i, early, out)?;
                }
            } else {
                switches(cx, chain, early, late, out)?;
            }
        }
    }
    for (_, d) in drafts {
        out.piece(d)?;
    }
    Ok(Claimed::Recorded)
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
        if !cx.active.is_empty()
            && !cx
                .active
                .iter()
                .any(|id| usize::try_from(id.0).ok() == Some(index))
        {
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

/// The piece of one solver geometry, or `None` for a geometry without both rails.
fn draft(
    cx: &ProduceCx<'_>,
    chain: &Chain,
    on: &OnChain,
    geom: &FilletGeom,
    g: FilletGeomId,
) -> Result<Option<PieceDraft>> {
    let [Some(mut r0), Some(mut r1)] = sided(geom.rails, on.flip) else {
        return Ok(None);
    };
    let on_face =
        |r: EdgeId| -> Result<Option<FaceId>> { Ok(cx.pseudo.fillet_edge(r)?.original_face()) };
    let [fa, fb] = on.faces;
    // the rails name their faces: they win over the edge uses' orientation
    let swapped = on_face(r0)? == Some(fb) || on_face(r1)? == Some(fa);
    if swapped {
        core::mem::swap(&mut r0, &mut r1);
    }
    let rails = [rail(cx, r0)?, rail(cx, r1)?];
    // a rail on a face its geometry rolled onto past a split names that face
    let support = [on_face(r0)?.unwrap_or(fa), on_face(r1)?.unwrap_or(fb)];
    let (mut t0, mut t1) = (f64::INFINITY, f64::NEG_INFINITY);
    for r in &rails {
        for u in r.range {
            let t = t_of(
                cx.k,
                &*cx.target,
                chain,
                on.at,
                r.curve.evaluate_point(cx.k, u)?,
                cx.tol,
            )?;
            t0 = t0.min(t);
            t1 = t1.max(t);
        }
    }
    if chain.closed && chain.edges.len() == 1 && t1 - t0 <= cx.tol {
        // a rail round the whole of a closed chain starts and ends at one place
        t0 = 0.0;
        t1 = chain.edges.last().map_or(0.0, |e| e.t1);
    }
    let enclosure = if geom.exact_class {
        Enclosure::Exact
    } else {
        Enclosure::Bracketed {
            bound: sided(sided(geom.deviations, on.flip), swapped).map(|d| d.max(cx.tol)),
        }
    };
    Ok(Some(PieceDraft {
        spine: SpineRange { t0, t1 },
        support: support.map(|face| Support::Face { face }),
        across: [Vec::new(), Vec::new()],
        rails,
        enclosure,
        solver: Some(on.solver),
        geom: Some(g),
    }))
}

/// The rail edge `e` of the pseudo B-rep as a rail.
fn rail(cx: &ProduceCx<'_>, e: EdgeId) -> Result<Rail> {
    let b = cx.pseudo.brep();
    let curve = edge::curve(b, e)?
        .cloned()
        .ok_or_else(|| SolidError::invalid_input(OP, "a rail edge has no curve"))?;
    // the rail's stretch of its curve runs between its edge's vertices (a pseudo-B-rep rail
    // edge's curve and interval may reach past them); else its interval, else the curve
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

/// The track parameter of `p`: its closest point on the solver's chain edge `own`, as arc
/// length along the chain, measured from the end the chain reaches the edge by (read from the
/// points: an edge's vertices need not follow its curve's parameter).
fn t_of(k: &Kernel, b: &Brep, chain: &Chain, own: usize, p: Point3, tol: f64) -> Result<f64> {
    let Some(ce) = chain.edges.get(own) else {
        return Err(SolidError::invalid_input(OP, "a solver off its chain"));
    };
    let curve = edge::curve(b, ce.edge)?
        .ok_or_else(|| SolidError::invalid_input(OP, "a picked edge has no curve"))?;
    let interval = edge::interval(b, ce.edge)?;
    let mut u = curve_closest_point(k, curve, p)?.parameter;
    if !(interval.min()..=interval.max()).contains(&u) {
        // a closed curve's parameter may come back a period away from the edge's interval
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

/// The length of the stretch `interval` of edge `e`'s curve, with the edge's zone tolerance
/// where the edge owns the curve (as `mass::integrator::properties::edge_length`).
///
/// # Errors
/// The edge has no curve; the length integration fails.
pub(crate) fn edge_arc(
    k: &Kernel,
    b: &Brep,
    e: EdgeId,
    interval: &Extent1d,
    accuracy: f64,
) -> Result<f64> {
    let curve = edge::curve(b, e)?
        .ok_or_else(|| SolidError::invalid_input(OP, "a picked edge has no curve"))?;
    let zone = if curve.owner().is_some() {
        Some(edge::tolerance(b, e)?)
    } else {
        None
    };
    curve.length_with_zone_tol(k, interval, accuracy, zone)
}

/// The `Switch` of each side whose face changes from `early` to `late`, where the two faces
/// share an edge (not of the chain) that only splits one surface. It lies where `early`'s
/// rail of that side ends.
fn switches(
    cx: &ProduceCx<'_>,
    chain: &Chain,
    early: &PieceDraft,
    late: &PieceDraft,
    out: &mut TrackBuilder,
) -> Result<()> {
    for (side, ((from, to), (rail, next))) in [Side::A, Side::B].into_iter().zip(
        early
            .support
            .iter()
            .zip(&late.support)
            .zip(early.rails.iter().zip(&late.rails)),
    ) {
        let (Support::Face { face: from }, Support::Face { face: to }) = (*from, *to) else {
            continue;
        };
        if from == to {
            continue;
        }
        let Some(split) = splitting_edge(&*cx.target, from, to, chain)? else {
            continue;
        };
        let mut ends = Vec::with_capacity(2);
        for u in rail.range {
            ends.push(rail.curve.evaluate_point(cx.k, u)?);
        }
        let start = next.curve.evaluate_point(cx.k, next.range[0])?;
        let finish = next.curve.evaluate_point(cx.k, next.range[1])?;
        let near = |p: Point3| p.distance(start).min(p.distance(finish));
        let Some(point) = ends
            .into_iter()
            .min_by(|a, b| near(*a).total_cmp(&near(*b)))
        else {
            continue;
        };
        out.event(
            Place {
                t: early.spine.t1,
                point,
            },
            EventKind::Switch {
                side,
                border: Border::Smooth {
                    edge: split,
                    beyond: to,
                    same_surface: true,
                },
                choice: SwitchChoice::Next,
            },
            EventSource::Trace,
            0.0,
            Resolution::Continues,
            cx.tol,
        );
    }
    Ok(())
}

/// Where two pieces on the same faces meet at the vertex after chain edge `at`, the seam of
/// a side's face that arrives there: a `Switch` across that `Border::Seam` (the old pipeline
/// ends a piece at a seam's vertex; BT-19 reports it, BT-56 removes it).
fn seams(
    cx: &ProduceCx<'_>,
    chain: &Chain,
    at: usize,
    early: &PieceDraft,
    out: &mut TrackBuilder,
) -> Result<()> {
    let b: &Brep = cx.target;
    let Some(ce) = chain.edges.get(at) else {
        return Ok(());
    };
    let v = if ce.reversed {
        edge::start_vertex(b, ce.edge)?
    } else {
        edge::end_vertex(b, ce.edge)?
    };
    let Some(v) = v else { return Ok(()) };
    let point = b.vertex(v)?.point;
    for (side, support) in [Side::A, Side::B].into_iter().zip(&early.support) {
        let Support::Face { face } = *support else {
            continue;
        };
        for e in vertex::edges(b, v, Some(face))? {
            if chain.edges.iter().any(|c| c.edge == e) || !is_seam_of(b, e, face)? {
                continue;
            }
            out.event(
                Place { t: ce.t1, point },
                EventKind::Switch {
                    side,
                    border: Border::Seam { edge: e },
                    choice: SwitchChoice::Next,
                },
                EventSource::Trace,
                0.0,
                Resolution::Continues,
                cx.tol,
            );
        }
    }
    Ok(())
}

/// Whether both uses of `e` lie on `face`: a seam of its closed surface.
fn is_seam_of(b: &Brep, e: EdgeId, face: FaceId) -> Result<bool> {
    let uses = &b.edge(e)?.edgeuses;
    if uses.len() != 2 {
        return Ok(false);
    }
    for &u in uses {
        if eu::face(b, u)? != Some(face) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// An edge of both faces `f` and `g`, not of the chain, that `faces_continue` proves a split
/// of one surface.
fn splitting_edge(b: &Brep, f: FaceId, g: FaceId, chain: &Chain) -> Result<Option<EdgeId>> {
    let of_g = face_edges(b, g)?;
    for e in face_edges(b, f)? {
        if !of_g.contains(&e) || chain.edges.iter().any(|c| c.edge == e) {
            continue;
        }
        if faces_continue(b, f, g, e)? == Continues::Proved {
            return Ok(Some(e));
        }
    }
    Ok(None)
}
