//! The crease producer: where a foot runs off its face across a cliff and the blend is kept on
//! the face's continuation, to be trimmed at its crease (the cliff overflow).
//!
//! Upstream: none (solidcore's; the blend track, BT-13).
//!
//! Reads what the cliff overflow (`session/cliff_overflow.rs`, `session/trim_at_creases.rs`)
//! leaves at the classification: each solver geometry's rails, which in a cliff overflow run on
//! past the sharp edges of their faces, on the faces' surfaces. Writes, at each place a rail
//! leaves its face across a sharp edge, a `Switch` with `SwitchChoice::Continue` onto
//! `Support::Continued` past that border.
//!
//! Deviations: not ported.
//! - Recorded at `PlanStage::Classified` only: the executive accepts the overflow after the
//!   trace (`choose_cliff_overflow`), and a session that reaches the classification with a rail
//!   off its face is a cliff overflow. At `Failed` the choice is not known (the overflow-first
//!   stop and the overflow refusals fail there too), and nothing is recorded.
//! - The places are where a rail meets an edge of its face (`curve_contacts` within the
//!   solver's 3D tolerance), told leaving or coming back by the rail's direction against the
//!   edge's binormal into the face. A rail along an edge leaves at the start of the stretch.
//!   Tangent edges (the rollovers'), seams, the chain's own edges and a rail's ends are not
//!   crossings. The edge queries that make UV trim curves on demand run on a copy of the body
//!   (`Brep::clone_standing_for_self`), made at the first place found, so the body is left as
//!   it was.
//! - A rail that comes back onto its face writes a `Switch` with `SwitchChoice::Next` onto
//!   `Support::Face` of that face, the border typed from the face as at the leave (the contract
//!   has no choice for a return). A rail whose first place comes back onto its face was off it
//!   from its piece's start: a `Continue` there, across the same border.
//! - The border is `Concave` where `is_concave_edge` says so, else `Convex`: typed per edge, not
//!   at the place (the border walker, BT-08, types at the place).
//! - The later part's rails are the geometry's rails from the place on (on the other side,
//!   from the point nearest it), in the direction the track runs.
//! - The legacy full rollover's split rails (`FilletGeomType::CliffRollover`,
//!   `FilletEdgeType::CliffRail`) are not read: the trace reads a geometry's first rails only,
//!   and these end at the cliff.

use crate::blend::fillet_geom::p1::FilletGeom;
use crate::blend::fillet_solver::p5::is_concave_edge;
use crate::blend::plan::blend_plan::PlanStage;
use crate::blend::plan::event::{Place, SwitchChoice};
use crate::blend::plan::piece::Rail;
use crate::blend::plan::produce::trace::edge_arc;
use crate::blend::plan::produce::{Claimed, ProduceCx};
use crate::blend::plan::support::{Side, Support};
use crate::blend::plan::track::{Chain, TrackBuilder};
use crate::geom::extent1d::Extent1d;
use crate::intersect::api_intersectors::curve_contacts;
use crate::kernel::Kernel;
use crate::math::{Point3, EFF_ZERO};
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::query::api_queries::curve_closest_point;
use crate::query::border::Border;
use crate::topology::edgeuse::p1 as eu;
use crate::topology::edgeuse::p3::{evaluate_binormal, BinormalOptions};
use crate::topology::topology_traverser::face_edges;
use crate::topology::{edge, Brep, EdgeId, EdgeuseId, FaceId};
use crate::{Result, SolidError};

const OP: &str = "blend::plan::produce::crease";

/// The angle within which an edge is tangent (degrees), as the corners' classification
/// (`blend_corner`) and the fillet removal's chains take it.
const TANGENT_DEG: f64 = 2.0;

/// One place a rail meets a sharp edge of its face.
struct Crossing {
    t: f64,
    side: Side,
    point: Point3,
    border: Border,
    face: FaceId,
    leaves: bool,
    rails: [Rail; 2],
}

/// The crease producer ([`crate::blend::plan::produce::ProduceFn`]).
///
/// # Errors
/// A query on the body or the session's pseudo B-rep fails; a switch has no piece to hold it.
pub fn produce(cx: &mut ProduceCx<'_>, chain: &Chain, out: &mut TrackBuilder) -> Result<Claimed> {
    if cx.stage != PlanStage::Classified {
        return Ok(Claimed::Nothing);
    }
    let Some(first) = chain.edges.first() else {
        return Ok(Claimed::Nothing);
    };
    let Some(reference) = first_use_of(cx, first.edge)? else {
        return Ok(Claimed::Nothing);
    };
    // side A as the trace takes it (design §2.3, §2.11)
    let along = (eu::orientation(&*cx.target, reference)? == OrientType::Same) != first.reversed;
    let (solvers, pseudo) = (cx.solvers, cx.pseudo);
    // the edge queries make UV trim curves on demand: they run on a copy, so the producer
    // leaves the body as it found it
    let mut scratch = None;
    let mut found = Vec::new();
    for (at, ce) in chain.edges.iter().enumerate() {
        for (index, solver) in solvers.iter().enumerate() {
            if !is_live(cx, index) {
                continue;
            }
            let Some(solver) = solver else {
                continue;
            };
            let base = solver.base();
            let [Some(u0), Some(u1)] = base.edgeuses else {
                continue;
            };
            if eu::edge(&*cx.target, u0)? != Some(ce.edge) {
                continue;
            }
            let same = (eu::orientation(&*cx.target, u0)? == OrientType::Same) != ce.reversed;
            let flip = same != along;
            let [ua, ub] = if flip { [u1, u0] } else { [u0, u1] };
            let faces = [face_of(&*cx.target, ua)?, face_of(&*cx.target, ub)?];
            let tol = base.approx_tol_3d.max(cx.tol);
            for &g in &base.fillet_geoms {
                let geom = pseudo.geom(g)?;
                crossings(
                    cx,
                    &mut scratch,
                    chain,
                    at,
                    geom,
                    faces,
                    flip,
                    tol,
                    &mut found,
                )?;
            }
        }
    }
    if found.is_empty() {
        return Ok(Claimed::Nothing);
    }
    found.sort_by(|a, b| a.t.total_cmp(&b.t));
    for c in found {
        let (choice, to) = if c.leaves {
            (
                SwitchChoice::Continue,
                Support::Continued {
                    face: c.face,
                    past: c.border,
                },
            )
        } else {
            (SwitchChoice::Next, Support::Face { face: c.face })
        };
        out.switch(
            c.side,
            Place {
                t: c.t,
                point: c.point,
            },
            c.border,
            choice,
            to,
            c.rails,
            0.0,
            cx.tol,
        )?;
    }
    Ok(Claimed::Recorded)
}

/// Whether solver `index` is one the executive builds from.
fn is_live(cx: &ProduceCx<'_>, index: usize) -> bool {
    cx.active.is_empty()
        || cx
            .active
            .iter()
            .any(|id| usize::try_from(id.0).ok() == Some(index))
}

/// The first edge use of the live solver on `e`, if one blends it.
fn first_use_of(cx: &ProduceCx<'_>, e: EdgeId) -> Result<Option<EdgeuseId>> {
    for (index, solver) in cx.solvers.iter().enumerate() {
        let Some(solver) = solver else { continue };
        if !is_live(cx, index) {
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

/// The places each rail of `geom` meets a sharp edge of its face between its ends, pushed to
/// `found`.
#[allow(clippy::too_many_arguments)]
fn crossings(
    cx: &ProduceCx<'_>,
    scratch: &mut Option<Brep>,
    chain: &Chain,
    at: usize,
    geom: &FilletGeom,
    faces: [FaceId; 2],
    flip: bool,
    tol: f64,
    found: &mut Vec<Crossing>,
) -> Result<()> {
    let [Some(mut r0), Some(mut r1)] = (if flip {
        [geom.rails[1], geom.rails[0]]
    } else {
        geom.rails
    }) else {
        return Ok(());
    };
    let pseudo = cx.pseudo;
    let on_face =
        |r: EdgeId| -> Result<Option<FaceId>> { Ok(pseudo.fillet_edge(r)?.original_face()) };
    let [fa, fb] = faces;
    // the rails name their faces, as in the trace
    if on_face(r0)? == Some(fb) || on_face(r1)? == Some(fa) {
        core::mem::swap(&mut r0, &mut r1);
    }
    let supports = [on_face(r0)?.unwrap_or(fa), on_face(r1)?.unwrap_or(fb)];
    let rails = [rail(cx, r0)?, rail(cx, r1)?];
    for (side, (face, own)) in [Side::A, Side::B]
        .into_iter()
        .zip(supports.into_iter().zip(&rails))
    {
        let mut here: Vec<Crossing> = Vec::new();
        for e in face_edges(&*cx.target, face)? {
            if chain.edges.iter().any(|c| c.edge == e) {
                continue;
            }
            let inner: Vec<_> = contacts(cx.k, &*cx.target, own, e, tol)?
                .into_iter()
                .filter(|&(u, _, _)| own.range[0] + tol < u && u < own.range[1] - tol)
                .collect();
            if inner.is_empty() {
                continue;
            }
            if scratch.is_none() {
                *scratch = Some(cx.target.clone_standing_for_self()?);
            }
            let Some(b) = scratch.as_mut() else {
                continue;
            };
            let Some(border) = sharp_border(cx.k, b, face, e)? else {
                continue;
            };
            for (u, v, stretch) in inner {
                let leaves = if stretch {
                    true
                } else {
                    match heading(cx.k, b, own, u, e, face, v)? {
                        Some(out) => out,
                        None => continue,
                    }
                };
                let point = own.curve.evaluate_point(cx.k, u)?;
                here.push(Crossing {
                    t: t_of(cx.k, &*cx.target, chain, at, point, cx.tol)?,
                    side,
                    point,
                    border,
                    face,
                    leaves,
                    rails: later_rails(cx, chain, at, &rails, side, u, point)?,
                });
            }
        }
        here.sort_by(|a, b| a.t.total_cmp(&b.t));
        // a rail that first comes back onto its face was off it from the piece's start
        if let Some(border) = here.first().filter(|c| !c.leaves).map(|c| c.border) {
            let (t, point) = start_of(cx, chain, at, &rails, side)?;
            let leave = Crossing {
                t,
                side,
                point,
                border,
                face,
                leaves: true,
                rails: rails.clone(),
            };
            here.insert(0, leave);
        }
        found.extend(here);
    }
    Ok(())
}

/// The border `e` is to `face` when it is sharp, with a face beyond: `Concave` where the
/// body's material wedge there spans more than a half turn, else `Convex`. `None` for a seam,
/// a tangent edge or an edge with nothing beyond.
fn sharp_border(k: &Kernel, b: &mut Brep, face: FaceId, e: EdgeId) -> Result<Option<Border>> {
    let others: Vec<FaceId> = edge::faces(b, e, None)?
        .into_iter()
        .filter(|f| *f != face)
        .collect();
    let [beyond] = others[..] else {
        return Ok(None);
    };
    if edge::is_tangent_edge(k, b, e, TANGENT_DEG, false)? {
        return Ok(None);
    }
    Ok(Some(if is_concave_edge(k, b, e)? {
        Border::Concave { edge: e, beyond }
    } else {
        Border::Convex { edge: e, beyond }
    }))
}

/// Where `rail` meets edge `e` within `tol`: each place's rail and edge parameters, and
/// whether it starts a stretch along the edge.
fn contacts(
    k: &Kernel,
    b: &Brep,
    rail: &Rail,
    e: EdgeId,
    tol: f64,
) -> Result<Vec<(f64, f64, bool)>> {
    let Some(curve) = edge::curve(b, e)? else {
        return Ok(Vec::new());
    };
    let interval = edge::interval(b, e)?;
    let found = curve_contacts(
        k,
        &rail.curve,
        &Extent1d::from_min_max(rail.range[0], rail.range[1]),
        curve,
        &interval,
        tol,
    )?;
    let mut out: Vec<(f64, f64, bool)> = found.points.iter().map(|&(u, v)| (u, v, false)).collect();
    for [(u0, v0), (u1, v1)] in found.stretches {
        // the stretch's first end along the rail
        out.push(if u0 <= u1 {
            (u0, v0, true)
        } else {
            (u1, v1, true)
        });
    }
    Ok(out)
}

/// Whether `rail` heads out of `face` at its parameter `u`, where it meets edge `e` at the
/// edge's parameter `v`: `Some(true)` out, `Some(false)` in, `None` along the edge.
fn heading(
    k: &Kernel,
    b: &mut Brep,
    rail: &Rail,
    u: f64,
    e: EdgeId,
    face: FaceId,
    v: f64,
) -> Result<Option<bool>> {
    let Some(use_) = edge::edgeuse_of_face(b, e, Some(face))? else {
        return Ok(None);
    };
    let inward = evaluate_binormal(k, b, use_, v, true, &BinormalOptions::default())?.binormal;
    let derivs = rail.curve.evaluate(k, u, 1, true, false)?;
    let [_, tangent, ..] = *derivs.as_slice() else {
        return Ok(None);
    };
    let along = tangent.dot(inward);
    let scale = tangent.length() * inward.length();
    if scale.is_nan() || scale <= 0.0 || along.abs() <= EFF_ZERO * scale {
        return Ok(None);
    }
    // out of the face is against the binormal, the rail running as its parameter grows
    Ok(Some(along < 0.0))
}

/// Where the piece of `rails` starts on the track, as the trace places it (the least `t` of
/// the rails' ends), and `side`'s rail end there.
fn start_of(
    cx: &ProduceCx<'_>,
    chain: &Chain,
    at: usize,
    rails: &[Rail; 2],
    side: Side,
) -> Result<(f64, Point3)> {
    let mut t0 = f64::INFINITY;
    let mut point = None;
    for (i, r) in rails.iter().enumerate() {
        let mut ends = Vec::with_capacity(2);
        for u in r.range {
            let p = r.curve.evaluate_point(cx.k, u)?;
            let t = t_of(cx.k, &*cx.target, chain, at, p, cx.tol)?;
            t0 = t0.min(t);
            ends.push((t, p));
        }
        if i == side as usize {
            point = ends
                .into_iter()
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, p)| p);
        }
    }
    let point = point.ok_or_else(|| SolidError::invalid_input(OP, "a rail without ends"))?;
    Ok((t0, point))
}

/// The rails of the part of the piece past the place `point` (on `side`'s rail at `u`), in the
/// direction the track runs: `side`'s from `u`, the other side's from its point nearest
/// `point`.
fn later_rails(
    cx: &ProduceCx<'_>,
    chain: &Chain,
    at: usize,
    rails: &[Rail; 2],
    side: Side,
    u: f64,
    point: Point3,
) -> Result<[Rail; 2]> {
    let mut later = rails.clone();
    for (i, r) in later.iter_mut().enumerate() {
        let cut = if i == side as usize {
            u
        } else {
            curve_closest_point(cx.k, &r.curve, point)?
                .parameter
                .clamp(r.range[0], r.range[1])
        };
        let start = r.curve.evaluate_point(cx.k, r.range[0])?;
        let end = r.curve.evaluate_point(cx.k, r.range[1])?;
        let forward = t_of(cx.k, &*cx.target, chain, at, start, cx.tol)?
            <= t_of(cx.k, &*cx.target, chain, at, end, cx.tol)?;
        r.range = if forward {
            [cut, r.range[1]]
        } else {
            [r.range[0], cut]
        };
    }
    Ok(later)
}

/// The rail edge `e` of the pseudo B-rep as a rail, as the trace reads it: its curve between
/// its edge's vertices.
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

/// The track parameter of `p`, as the trace places it: its closest point on chain edge
/// `own`, as arc length along the chain from the end the chain reaches the edge by.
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
