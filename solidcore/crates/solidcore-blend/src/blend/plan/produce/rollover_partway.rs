//! The partway roll-over producer: where the rollover recovery left a rail crossing a smooth
//! edge of its face partway along the chain, the `Switch` onto the face beyond.
//!
//! Upstream: none (solidcore's; the blend track, BT-11).
//!
//! Reads what the recovery (`fillet_solver/p5/recovery.rs`: `ProcessRollOver`, its retrace up
//! to an End at a smooth vertex, `FilletSolver::split_fillet_geom_at_side_edge`) leaves on the
//! solvers: two geometries whose rails of one side meet at a vertex on a smooth side edge
//! between two faces (the vertex's point class object names the edge; the faces are the rails'
//! `FilletEdge::orig_face`), at a place strictly inside a chain edge. Writes there a `Switch`
//! across that `Border::Smooth` with `SwitchChoice::Next`.
//!
//! Deviations: not ported. The geometries are found by their rails, not by their type: at
//! `PlanStage::Classified` a geometry the recovery traced on past a smooth vertex onto the
//! next chain edge (#15767) is `FilletGeomType::Default`, like the one beside it, and
//! `FilletEdgeType::{OnEdge, OnExtendEdge}` mark no tangent crossing (`OnExtendEdge` is a
//! cliff's support edge, the crease's). Smooth means tangent at the crossing
//! (`test_manifold_tangent_rollover_at`, the solver's tangency tolerance); a crossing that is
//! not, or that `faces_continue` proves a split (the trace's), is not this producer's.
//!
//! Where the trace's two pieces meet at the crossing (one solver's geometry split there), the
//! switch lies at their boundary: with `TrackBuilder::switch` when the piece after it is the
//! rolled one (its own support and rails; the border goes to its `across`), else as an event
//! alone, the rolled piece before it keeping its `across` as the trace made it (a builder
//! cannot append to an earlier piece). Where the geometry runs on past a chain vertex, the
//! trace placed it on its own chain edge only (BT-03); this producer adds the piece of its run
//! past the vertex, up to the crossing: its rails cut where they cross the next edge's normal
//! plane at the vertex (bisection), its rolled side's `across` that border. The trace's piece
//! of that geometry keeps its whole rails. A geometry's rails beyond its first
//! (`other_rails1`, `other_rails2`) are not read, as in the trace.

use crate::blend::fillet_geom::p1::FilletSolverId;
use crate::blend::fillet_solver::p1::test_manifold_tangent_rollover_at;
use crate::blend::ids::FilletGeomId;
use crate::blend::plan::event::{EventKind, EventSource, Place, Resolution, SwitchChoice};
use crate::blend::plan::piece::{Enclosure, Rail, SpineRange};
use crate::blend::plan::produce::trace::edge_arc;
use crate::blend::plan::produce::{Claimed, ProduceCx};
use crate::blend::plan::support::{Side, Support};
use crate::blend::plan::track::{Chain, PieceDraft, TrackBuilder};
use crate::error::EntityRef;
use crate::geom::extent1d::Extent1d;
use crate::math::{Point3, Vec3};
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::query::api_queries::curve_closest_point;
use crate::query::border::Border;
use crate::query::faces_continue::{faces_continue, Continues};
use crate::topology::edgeuse::p1 as eu;
use crate::topology::{edge, Brep, EdgeId, EdgeuseId, FaceId, VertexId};
use crate::{Result, SolidError};

const OP: &str = "blend::plan::produce::rollover_partway";

/// Halvings of a rail's parameter stretch to find where it crosses a vertex's normal plane.
const BISECTIONS: usize = 64;

/// One solver geometry as the trace reads it: its chain edge, its edge uses' faces and its
/// rails in side order, and the face each rail runs on.
struct Geo {
    at: usize,
    solver: FilletSolverId,
    geom: FilletGeomId,
    beside: [FaceId; 2],
    rails: [EdgeId; 2],
    on: [FaceId; 2],
    exact: bool,
    deviations: [f64; 2],
    tangency: f64,
}

/// A crossing: side `side`'s rails of `before` and `after` meet at `point` (`t`) on `edge`.
struct Crossing {
    side: Side,
    point: Point3,
    t: f64,
    edge: EdgeId,
    before: usize,
    after: usize,
    /// The geometry whose chain edge holds the crossing inside it (`before` or `after`).
    home: usize,
}

/// The partway roll-over producer ([`crate::blend::plan::produce::ProduceFn`]).
///
/// # Errors
/// A query on the body or the session's pseudo B-rep fails; a geometry runs past a chain
/// vertex to a crossing on a chain edge that is not the next, or its rails do not cross that
/// edge's normal plane at the vertex.
pub fn produce(cx: &mut ProduceCx<'_>, chain: &Chain, out: &mut TrackBuilder) -> Result<Claimed> {
    let geos = geos(cx, chain)?;
    let mut crossings = Vec::new();
    for (i, g) in geos.iter().enumerate() {
        for (j, h) in geos.iter().enumerate().skip(i + 1) {
            for side in [Side::A, Side::B] {
                if let Some(c) = crossing(cx, chain, &geos, [i, j], [g, h], side)? {
                    crossings.push(c);
                }
            }
        }
    }
    if crossings.is_empty() {
        return Ok(Claimed::Nothing);
    }
    for c in crossings {
        let (Some(before), Some(after), Some(home)) =
            (geos.get(c.before), geos.get(c.after), geos.get(c.home))
        else {
            continue;
        };
        let s = c.side as usize;
        let to = of(after.on, s);
        let border = |beyond: FaceId| Border::Smooth {
            edge: c.edge,
            beyond,
            same_surface: false,
        };
        let at = Place {
            t: c.t,
            point: c.point,
        };
        let spines = out.spines();
        let held = |t: f64| {
            spines.iter().any(|p| (p.t1 - t).abs() <= cx.tol)
                && spines.iter().any(|p| (p.t0 - t).abs() <= cx.tol)
        };
        if !held(c.t) && before.at != after.at {
            // the other geometry runs on past a chain vertex to the crossing: its piece there
            let other = if c.home == c.before { after } else { before };
            out.piece(run_on(cx, chain, other, home, &c, border(of(other.on, s)))?)?;
        } else if of(after.beside, s) != to {
            out.switch(
                c.side,
                at,
                border(to),
                SwitchChoice::Next,
                Support::Face { face: to },
                [rail(cx, after.rails[0])?, rail(cx, after.rails[1])?],
                0.0,
                cx.tol,
            )?;
            continue;
        }
        out.event(
            at,
            EventKind::Switch {
                side: c.side,
                border: border(to),
                choice: SwitchChoice::Next,
            },
            EventSource::Trace,
            0.0,
            Resolution::Continues,
            cx.tol,
        );
    }
    Ok(Claimed::Recorded)
}

const fn of(pair: [FaceId; 2], side: usize) -> FaceId {
    if side == 0 {
        pair[0]
    } else {
        pair[1]
    }
}

/// Every geometry with both rails of the active solvers on the chain, as the trace reads it.
fn geos(cx: &ProduceCx<'_>, chain: &Chain) -> Result<Vec<Geo>> {
    let mut found = Vec::new();
    let Some(first) = chain.edges.first() else {
        return Ok(found);
    };
    let Some(reference) = first_use_of(cx, first.edge)? else {
        return Ok(found);
    };
    // side A is the first chain edge's first edge use's, taken the way the chain runs
    let along = (eu::orientation(&*cx.target, reference)? == OrientType::Same) != first.reversed;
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
            let beside = sided([face_of(cx.target, u0)?, face_of(cx.target, u1)?], flip);
            for &g in &base.fillet_geoms {
                let geom = cx.pseudo.geom(g)?;
                let [Some(mut r0), Some(mut r1)] = sided(geom.rails, flip) else {
                    continue;
                };
                let on_face = |r: EdgeId| -> Result<Option<FaceId>> {
                    Ok(cx.pseudo.fillet_edge(r)?.original_face())
                };
                let [fa, fb] = beside;
                // the rails name their faces: they win over the edge uses' orientation
                let swapped = on_face(r0)? == Some(fb) || on_face(r1)? == Some(fa);
                if swapped {
                    core::mem::swap(&mut r0, &mut r1);
                }
                found.push(Geo {
                    at,
                    solver: FilletSolverId(u32::try_from(index).unwrap_or(u32::MAX)),
                    geom: g,
                    beside,
                    rails: [r0, r1],
                    on: [on_face(r0)?.unwrap_or(fa), on_face(r1)?.unwrap_or(fb)],
                    exact: geom.exact_class,
                    deviations: sided(sided(geom.deviations, flip), swapped),
                    tangency: base.tangency_tolerance,
                });
            }
        }
    }
    Ok(found)
}

/// The crossing of side `side` between the geometries `pair` (indices `ids` in `geos`): their
/// rails of that side meet on a smooth side edge between their two faces, strictly inside the
/// chain edge of one of them (or of both, one solver's geometry split there).
fn crossing(
    cx: &mut ProduceCx<'_>,
    chain: &Chain,
    geos: &[Geo],
    ids: [usize; 2],
    pair: [&Geo; 2],
    side: Side,
) -> Result<Option<Crossing>> {
    let s = side as usize;
    let [g, h] = pair;
    let (f, k) = (of(g.on, s), of(h.on, s));
    if f == k {
        return Ok(None);
    }
    let Some((v, w, point)) = meeting(cx, rail_of(g, s), rail_of(h, s))? else {
        return Ok(None);
    };
    let Some(e) = side_edge(cx, [v, w], f, k)? else {
        return Ok(None);
    };
    if faces_continue(&*cx.target, f, k, e)? == Continues::Proved {
        return Ok(None);
    }
    let curve = edge::curve(&*cx.target, e)?
        .ok_or_else(|| SolidError::invalid_input(OP, "a side edge has no curve"))?
        .clone();
    let param = curve_closest_point(cx.k, &curve, point)?.parameter;
    if !test_manifold_tangent_rollover_at(cx.k, cx.target, e, param, g.tangency)?.0 {
        return Ok(None);
    }
    let inside = |geo: &Geo| -> Result<Option<f64>> {
        let t = t_of(cx, chain, geo.at, point)?;
        Ok(chain
            .edges
            .get(geo.at)
            .filter(|ce| ce.t0 + cx.tol < t && t < ce.t1 - cx.tol)
            .map(|_| t))
    };
    let (home, t) = match (inside(g)?, inside(h)?) {
        (Some(t), _) => (0, t),
        (None, Some(t)) => (1, t),
        (None, None) => return Ok(None),
    };
    // the home geometry runs on from the crossing the way its rail's other end lies
    let home_geo = if home == 0 { g } else { h };
    let far = other_end(cx, rail_of(home_geo, s), if home == 0 { v } else { w })?;
    let far_t = t_of(cx, chain, home_geo.at, cx.pseudo.vertex_point(far)?)?;
    let [a, b] = ids;
    let home_id = if home == 0 { a } else { b };
    let other_id = if home == 0 { b } else { a };
    let (before, after) = if far_t > t {
        (other_id, home_id)
    } else {
        (home_id, other_id)
    };
    if geos.get(before).is_none() || geos.get(after).is_none() {
        return Ok(None);
    }
    Ok(Some(Crossing {
        side,
        point,
        t,
        edge: e,
        before,
        after,
        home: home_id,
    }))
}

const fn rail_of(g: &Geo, side: usize) -> EdgeId {
    if side == 0 {
        g.rails[0]
    } else {
        g.rails[1]
    }
}

/// An end of rail `r` and an end of rail `q` at one point (within the body's tolerance).
fn meeting(
    cx: &ProduceCx<'_>,
    r: EdgeId,
    q: EdgeId,
) -> Result<Option<(VertexId, VertexId, Point3)>> {
    let pseudo = cx.pseudo.brep();
    for v in [edge::start_vertex(pseudo, r)?, edge::end_vertex(pseudo, r)?]
        .into_iter()
        .flatten()
    {
        let p = cx.pseudo.vertex_point(v)?;
        for w in [edge::start_vertex(pseudo, q)?, edge::end_vertex(pseudo, q)?]
            .into_iter()
            .flatten()
        {
            if cx.pseudo.vertex_point(w)?.distance(p) <= cx.tol {
                return Ok(Some((v, w, p)));
            }
        }
    }
    Ok(None)
}

/// The end of rail `r` that is not `v`.
fn other_end(cx: &ProduceCx<'_>, r: EdgeId, v: VertexId) -> Result<VertexId> {
    let pseudo = cx.pseudo.brep();
    let ends = [edge::start_vertex(pseudo, r)?, edge::end_vertex(pseudo, r)?];
    ends.into_iter()
        .flatten()
        .find(|&x| x != v)
        .or(Some(v))
        .ok_or_else(|| SolidError::invalid_input(OP, "a rail has no end"))
}

/// The side edge the recovery recorded on the crossing's vertices (their point class object),
/// when it bounds both `f` and `g`.
fn side_edge(
    cx: &ProduceCx<'_>,
    vertices: [VertexId; 2],
    f: FaceId,
    g: FaceId,
) -> Result<Option<EdgeId>> {
    let b: &Brep = cx.target;
    for v in vertices {
        let e = match cx.pseudo.fillet_vertex(v)?.point_class_object() {
            Some(EntityRef::Edge(e)) => Some(e),
            Some(EntityRef::Edgeuse(u)) => eu::edge(b, u)?,
            _ => None,
        };
        if let Some(e) = e {
            let faces = edge::faces(b, e, None)?;
            if faces.contains(&f) && faces.contains(&g) {
                return Ok(Some(e));
            }
        }
    }
    Ok(None)
}

/// The piece of `other`'s run past the chain vertex between its chain edge and `home`'s, up to
/// the crossing `c`: its rails from where they cross the normal plane of `home`'s chain edge
/// at that vertex, its side `c.side`'s `across` the border `rolled`.
fn run_on(
    cx: &ProduceCx<'_>,
    chain: &Chain,
    other: &Geo,
    home: &Geo,
    c: &Crossing,
    rolled: Border,
) -> Result<PieceDraft> {
    let b: &Brep = cx.target;
    let (Some(ce), true) = (chain.edges.get(home.at), other.at.abs_diff(home.at) == 1) else {
        return Err(SolidError::invalid_input(
            OP,
            "a geometry runs past a chain vertex to a crossing beyond the next chain edge",
        ));
    };
    // the vertex the run passes, and the home edge's direction into the edge there
    let from_start = other.at < home.at;
    let curve = edge::curve(b, ce.edge)?
        .ok_or_else(|| SolidError::invalid_input(OP, "a picked edge has no curve"))?;
    let interval = edge::interval(b, ce.edge)?;
    let vertex_t = if from_start { ce.t0 } else { ce.t1 };
    let vertex = t_vertex(cx, ce.edge, ce.reversed != from_start)?;
    let near = |u: f64| -> Result<f64> { Ok(curve.evaluate_point(cx.k, u)?.distance(vertex)) };
    let u = if near(interval.min())? <= near(interval.max())? {
        interval.min()
    } else {
        interval.max()
    };
    let d = curve.evaluate(cx.k, u, 1, false, true)?;
    let mut into: Vec3 = d.get(1).copied().ok_or_else(|| {
        SolidError::invalid_input(OP, "a picked edge's curve gives no tangent")
    })?;
    if u == interval.max() {
        into = -into;
    }
    let ahead = |p: Point3| (p - vertex).dot(into);
    let mut rails = [rail(cx, other.rails[0])?, rail(cx, other.rails[1])?];
    for r in &mut rails {
        let [r0, r1] = r.range;
        let (p0, p1) = (
            r.curve.evaluate_point(cx.k, r0)?,
            r.curve.evaluate_point(cx.k, r1)?,
        );
        // bisect between the end behind the plane and the end ahead of it
        let (mut behind, mut front) = if ahead(p0) <= ahead(p1) {
            (r0, r1)
        } else {
            (r1, r0)
        };
        if ahead(p0).min(ahead(p1)) > 0.0 || ahead(p0).max(ahead(p1)) <= 0.0 {
            return Err(SolidError::invalid_input(
                OP,
                "a rail run past a chain vertex does not cross its normal plane",
            ));
        }
        for _ in 0..BISECTIONS {
            let mid = 0.5 * (behind + front);
            if ahead(r.curve.evaluate_point(cx.k, mid)?) > 0.0 {
                front = mid;
            } else {
                behind = mid;
            }
        }
        let cut = 0.5 * (behind + front);
        r.range = if ahead(p1) > ahead(p0) {
            [cut, r1]
        } else {
            [r0, cut]
        };
    }
    eprintln!("BT11 other exact {} dev {:?} home exact {} dev {:?} tol {}", other.exact, other.deviations, home.exact, home.deviations, cx.tol);
    for r in [rail(cx, other.rails[0])?, rail(cx, other.rails[1])?] {
        let mut ds = Vec::new();
        for i in 0..=16 {
            let u = r.range[0] + (r.range[1] - r.range[0]) * f64::from(i) / 16.0;
            ds.push((u, r.curve.evaluate_point(cx.k, u)?));
        }
        eprintln!("BT11 full rail {:?} {:?}", r.range, ds);
    }
    for r in &rails { eprintln!("BT11 cut rail {:?}", r.range); }
    let s = c.side as usize;
    let mut across = [Vec::new(), Vec::new()];
    if let Some(slot) = across.get_mut(s) {
        slot.push(rolled);
    }
    let (t0, t1) = if from_start {
        (vertex_t, c.t)
    } else {
        (c.t, vertex_t)
    };
    Ok(PieceDraft {
        spine: SpineRange { t0, t1 },
        support: other.on.map(|face| Support::Face { face }),
        across,
        rails,
        enclosure: if other.exact {
            Enclosure::Exact
        } else {
            Enclosure::Bracketed {
                bound: other.deviations.map(|d| d.max(cx.tol)),
            }
        },
        solver: Some(other.solver),
        geom: Some(other.geom),
    })
}

/// The point of `e`'s start vertex (`start`) or end vertex.
fn t_vertex(cx: &ProduceCx<'_>, e: EdgeId, start: bool) -> Result<Point3> {
    let b: &Brep = cx.target;
    let v = if start {
        edge::start_vertex(b, e)?
    } else {
        edge::end_vertex(b, e)?
    };
    let v = v.ok_or_else(|| SolidError::invalid_input(OP, "a picked edge has no vertex"))?;
    Ok(b.vertex(v)?.point)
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
/// chain from the end the chain reaches the edge by (a point past an end of the edge is at
/// that end).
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
