//! The partway roll-over producer: where the rollover recovery split a geometry because one
//! rail crossed a tangent edge partway along, the `Switch` onto the face beyond.
//!
//! Upstream: none (solidcore's; the blend track, BT-11).
//!
//! Reads the `FilletGeomType::TangentRollover` geometries the recovery
//! (`fillet_solver/p5/recovery.rs`, `FilletSolver::split_fillet_geom_at_side_edge`) leaves on
//! each solver: the rail it rolled names the face beyond (`FilletEdge::orig_face`), and the rail
//! vertex where it split the geometry names the side edge crossed (its point class object).
//! Writes, at each crossing, a `Switch` across that `Border::Smooth` with `SwitchChoice::Next`.
//!
//! Deviations: not ported. The trace has already made one piece per geometry, so the crossing
//! is the boundary between the two pieces the split left; the switch lies there, its point the
//! crossing vertex's. Where the rolled piece comes after the crossing (in the track's
//! direction) it is recorded with `TrackBuilder::switch` at that piece's start, with the
//! piece's own support and rails, which appends the border to its `across`. Where the rolled
//! piece comes first, the foot rolls back off the face beyond: the event is recorded alone,
//! with the face after it as `beyond`, and the rolled piece's `across` stays as the trace made
//! it (a builder cannot append to an earlier piece). `FilletEdgeType::{OnEdge, OnExtendEdge}`
//! are not read: a tangent crossing types no edge so (`OnExtendEdge` is a cliff's support edge,
//! the crease's). A geometry's rails beyond its first (`other_rails1`, `other_rails2`) are not
//! read, as in the trace.

use crate::blend::fillet_geom::p1::FilletGeomType;
use crate::blend::ids::FilletGeomId;
use crate::blend::plan::event::{EventKind, EventSource, Place, Resolution, SwitchChoice};
use crate::blend::plan::piece::{Rail, SpineRange};
use crate::blend::plan::produce::trace::edge_arc;
use crate::blend::plan::produce::{Claimed, ProduceCx};
use crate::blend::plan::support::{Side, Support};
use crate::blend::plan::track::{Chain, TrackBuilder};
use crate::error::EntityRef;
use crate::geom::extent1d::Extent1d;
use crate::math::Point3;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::query::api_queries::curve_closest_point;
use crate::query::border::Border;
use crate::query::faces_continue::{faces_continue, Continues};
use crate::topology::edgeuse::p1 as eu;
use crate::topology::{edge, Brep, EdgeId, EdgeuseId, FaceId, VertexId};
use crate::{Result, SolidError};

const OP: &str = "blend::plan::produce::rollover_partway";

/// One crossing the recovery made: where, of which side, across which edge, from which face
/// onto which.
struct Crossing {
    side: Side,
    point: Point3,
    /// The track parameter of the crossing, read on its chain edge.
    t: f64,
    /// The track parameter of the rolled rail's other end: past `t` when the rolled piece
    /// comes after the crossing.
    t_far: f64,
    edge: EdgeId,
    rolled: FaceId,
    before: FaceId,
    /// The rolled geometry's rails in side order, as the trace made them.
    rails: [Rail; 2],
}

/// Where one solver lies on the chain: its chain edge, whether its second edge use is side A,
/// its edge uses' faces in side order and its geometries.
struct OnChain<'a> {
    at: usize,
    flip: bool,
    faces: [FaceId; 2],
    geoms: &'a [FilletGeomId],
}

/// The partway roll-over producer ([`crate::blend::plan::produce::ProduceFn`]).
///
/// # Errors
/// A query on the body or the session's pseudo B-rep fails; a rolled geometry's crossing
/// vertex names no side edge between the faces it rolls across; no two pieces meet to hold a
/// crossing.
pub fn produce(cx: &mut ProduceCx<'_>, chain: &Chain, out: &mut TrackBuilder) -> Result<Claimed> {
    let Some(first) = chain.edges.first() else {
        return Ok(Claimed::Nothing);
    };
    let Some(reference) = first_use_of(cx, first.edge)? else {
        return Ok(Claimed::Nothing);
    };
    // side A is the first chain edge's first edge use's, taken the way the chain runs
    let along = (eu::orientation(&*cx.target, reference)? == OrientType::Same) != first.reversed;
    let mut crossings = Vec::new();
    for (at, ce) in chain.edges.iter().enumerate() {
        for (index, solver) in cx.solvers.iter().enumerate() {
            let Some(solver) = solver else { continue };
            if !is_active(cx, index) {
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
            let on = OnChain {
                at,
                flip,
                faces: sided([face_of(cx.target, u0)?, face_of(cx.target, u1)?], flip),
                geoms: &base.fillet_geoms,
            };
            for &g in on.geoms {
                {
                    let gg = cx.pseudo.geom(g)?;
                    let mut info = Vec::new();
                    for r in gg.rails.into_iter().flatten() {
                        let pb = cx.pseudo.brep();
                        let vs = [edge::start_vertex(pb, r)?, edge::end_vertex(pb, r)?];
                        let mut pts = Vec::new();
                        for v in vs.into_iter().flatten() {
                            pts.push((cx.pseudo.vertex_point(v)?, cx.pseudo.fillet_vertex(v)?.point_class_object(), v));
                        }
                        info.push((r, cx.pseudo.fillet_edge(r)?.original_face(), pts));
                    }
                    eprintln!("BT11 at {at} solver {index} geom {g:?} type {:?} faces {:?} flip {flip} rails {info:?}", gg.fillet_geom_type(), on.faces);
                }
                if cx.pseudo.geom(g)?.fillet_geom_type() == FilletGeomType::TangentRollover {
                    crossings.extend(crossings_of(cx, chain, &on, g)?);
                }
            }
        }
    }
    if crossings.is_empty() {
        eprintln!("BT11 no crossings; spines {:?} stage {:?}", out.spines(), cx.stage);
        return Ok(Claimed::Nothing);
    }
    let boundaries = boundaries(&out.spines(), cx.tol);
    eprintln!("BT11 spines {:?} boundaries {boundaries:?} crossings {:?}", out.spines(), crossings.iter().map(|c| (c.side, c.t, c.t_far, c.edge, c.rolled, c.before)).collect::<Vec<_>>());
    for c in crossings {
        let t = boundaries
            .iter()
            .copied()
            .min_by(|a, b| (a - c.t).abs().total_cmp(&(b - c.t).abs()))
            .ok_or_else(|| {
                SolidError::invalid_input(OP, "no two pieces meet to hold a partway crossing")
            })?;
        let at = Place { t, point: c.point };
        let same_surface =
            faces_continue(&*cx.target, c.before, c.rolled, c.edge)? == Continues::Proved;
        if c.t_far > c.t {
            out.switch(
                c.side,
                at,
                Border::Smooth {
                    edge: c.edge,
                    beyond: c.rolled,
                    same_surface,
                },
                SwitchChoice::Next,
                Support::Face { face: c.rolled },
                c.rails,
                0.0,
                cx.tol,
            )?;
        } else {
            out.event(
                at,
                EventKind::Switch {
                    side: c.side,
                    border: Border::Smooth {
                        edge: c.edge,
                        beyond: c.before,
                        same_surface,
                    },
                    choice: SwitchChoice::Next,
                },
                EventSource::Trace,
                0.0,
                Resolution::Continues,
                cx.tol,
            );
        }
    }
    Ok(Claimed::Recorded)
}

/// The crossings of the rolled geometry `g` of the solver `on`: each end of a rail on a face
/// other than its side's that another geometry of the solver reaches with a rail on another
/// face.
fn crossings_of(
    cx: &ProduceCx<'_>,
    chain: &Chain,
    on: &OnChain<'_>,
    g: FilletGeomId,
) -> Result<Vec<Crossing>> {
    let [Some(mut r0), Some(mut r1)] = sided(cx.pseudo.geom(g)?.rails, on.flip) else {
        return Ok(Vec::new());
    };
    let on_face =
        |r: EdgeId| -> Result<Option<FaceId>> { Ok(cx.pseudo.fillet_edge(r)?.original_face()) };
    let [fa, fb] = on.faces;
    // the rails name their faces: they win over the edge uses' orientation (as in the trace)
    if on_face(r0)? == Some(fb) || on_face(r1)? == Some(fa) {
        core::mem::swap(&mut r0, &mut r1);
    }
    let pseudo = cx.pseudo.brep();
    let mut found = Vec::new();
    for (side, r, beside) in [(Side::A, r0, fa), (Side::B, r1, fb)] {
        let Some(rolled) = on_face(r)? else { continue };
        if rolled == beside {
            continue;
        }
        let ends = [edge::start_vertex(pseudo, r)?, edge::end_vertex(pseudo, r)?];
        for (v, far) in [(ends[0], ends[1]), (ends[1], ends[0])] {
            let (Some(v), Some(far)) = (v, far) else {
                continue;
            };
            let point = cx.pseudo.vertex_point(v)?;
            let Some((before, w)) = neighbour(cx, on.geoms, g, rolled, point)? else {
                continue;
            };
            found.push(Crossing {
                side,
                point,
                t: t_of(cx, chain, on.at, point)?,
                t_far: t_of(cx, chain, on.at, cx.pseudo.vertex_point(far)?)?,
                edge: side_edge(cx, [v, w], rolled, before)?,
                rolled,
                before,
                rails: [rail(cx, r0)?, rail(cx, r1)?],
            });
        }
    }
    Ok(found)
}

/// A geometry of `geoms` other than `g` whose rail on a face other than `rolled` has an end at
/// `point`: that face and that end.
fn neighbour(
    cx: &ProduceCx<'_>,
    geoms: &[FilletGeomId],
    g: FilletGeomId,
    rolled: FaceId,
    point: Point3,
) -> Result<Option<(FaceId, VertexId)>> {
    let pseudo = cx.pseudo.brep();
    for &other in geoms {
        if other == g {
            continue;
        }
        for r in cx.pseudo.geom(other)?.rails.into_iter().flatten() {
            let Some(face) = cx.pseudo.fillet_edge(r)?.original_face() else {
                continue;
            };
            if face == rolled {
                continue;
            }
            for v in [edge::start_vertex(pseudo, r)?, edge::end_vertex(pseudo, r)?]
                .into_iter()
                .flatten()
            {
                if cx.pseudo.vertex_point(v)?.distance(point) <= cx.tol {
                    return Ok(Some((face, v)));
                }
            }
        }
    }
    Ok(None)
}

/// The side edge the recovery recorded on the crossing's vertices (their point class object),
/// one that bounds both `rolled` and `before`.
fn side_edge(
    cx: &ProduceCx<'_>,
    vertices: [VertexId; 2],
    rolled: FaceId,
    before: FaceId,
) -> Result<EdgeId> {
    let b: &Brep = cx.target;
    for v in vertices {
        let e = match cx.pseudo.fillet_vertex(v)?.point_class_object() {
            Some(EntityRef::Edge(e)) => Some(e),
            Some(EntityRef::Edgeuse(u)) => eu::edge(b, u)?,
            _ => None,
        };
        if let Some(e) = e {
            let faces = edge::faces(b, e, None)?;
            if faces.contains(&rolled) && faces.contains(&before) {
                return Ok(e);
            }
        }
    }
    Err(SolidError::invalid_input(
        OP,
        "a partway crossing names no side edge between the faces it rolls across",
    ))
}

/// The places where one piece ends and another starts (within `tol`).
fn boundaries(spines: &[SpineRange], tol: f64) -> Vec<f64> {
    spines
        .iter()
        .enumerate()
        .filter(|(i, a)| {
            spines
                .iter()
                .enumerate()
                .any(|(j, b)| j != *i && (b.t0 - a.t1).abs() <= tol)
        })
        .map(|(_, a)| a.t1)
        .collect()
}

fn is_active(cx: &ProduceCx<'_>, index: usize) -> bool {
    cx.active.is_empty()
        || cx
            .active
            .iter()
            .any(|id| usize::try_from(id.0).ok() == Some(index))
}

/// The first edge use of the active solver on `e`, if one blends it.
fn first_use_of(cx: &ProduceCx<'_>, e: EdgeId) -> Result<Option<EdgeuseId>> {
    for (index, solver) in cx.solvers.iter().enumerate() {
        let Some(solver) = solver else { continue };
        if !is_active(cx, index) {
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

/// `pair` in side order: swapped when `flip`.
const fn sided<T: Copy>(pair: [T; 2], flip: bool) -> [T; 2] {
    let [a, b] = pair;
    if flip {
        [b, a]
    } else {
        [a, b]
    }
}

fn face_of(b: &Brep, u: EdgeuseId) -> Result<FaceId> {
    eu::face(b, u)?.ok_or_else(|| SolidError::invalid_input(OP, "a solver's edge use has no face"))
}

/// The rail edge `e` of the pseudo B-rep as a rail, its stretch between its edge's vertices
/// (as the trace reads it).
fn rail(cx: &ProduceCx<'_>, e: EdgeId) -> Result<Rail> {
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

/// The track parameter of `p`: its closest point on chain edge `own`, as arc length along the
/// chain from the end the chain reaches the edge by. It picks the piece boundary that holds a
/// crossing; the switch lies at that boundary.
fn t_of(cx: &ProduceCx<'_>, chain: &Chain, own: usize, p: Point3) -> Result<f64> {
    let b: &Brep = cx.target;
    let Some(ce) = chain.edges.get(own) else {
        return Err(SolidError::invalid_input(OP, "a solver off its chain"));
    };
    let curve = edge::curve(b, ce.edge)?
        .ok_or_else(|| SolidError::invalid_input(OP, "a picked edge has no curve"))?;
    let interval = edge::interval(b, ce.edge)?;
    let mut u = curve_closest_point(cx.k, curve, p)?.parameter;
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
            curve.evaluate_point(cx.k, interval.min())?.distance(at)
                <= curve.evaluate_point(cx.k, interval.max())?.distance(at)
        }
        None => !ce.reversed,
    };
    let stretch = if low_first {
        Extent1d::from_min_max(interval.min(), u)
    } else {
        Extent1d::from_min_max(u, interval.max())
    };
    Ok(ce.t0 + edge_arc(cx.k, b, ce.edge, &stretch, cx.tol)?)
}
