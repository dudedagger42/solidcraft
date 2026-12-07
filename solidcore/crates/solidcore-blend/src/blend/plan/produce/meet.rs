//! The meet producer: where the bands of two chains meet on a face both roll on, one `Meet`
//! event on each track.
//!
//! Upstream: none (solidcore's; the blend track, BT-18).
//!
//! Reads what `session/touching_rails.rs` reads (`split_touching_rails`): the rails of every
//! default solver geometry in the session's pseudo B-rep, pairwise, where both lie on one
//! original face, and the contacts `curve_contacts` finds between two of them within the
//! solvers' tolerance. Writes `EventKind::Meet`, on the track being produced, naming the other
//! track.
//!
//! Deviations: not ported. `bands_crossing_past_ends`, `bands_meeting_at_free_ends` and
//! `run_ons_along_rails` are lists the session keeps and the producer's context does not
//! carry; they are the band check's view of the same meetings, so the producer finds them from
//! the rails. It reads the rails as they are when it runs (before `split_touching_rails` cuts
//! them), and rebuilds the session's chains from the picks of the plan's input to name the
//! other track and to place the meeting on it; a chain that comes out differently is an error,
//! not a guess. A meeting is:
//! - `Touch` where two rails run together along a stretch (the ranges are that stretch: the
//!   bands share its line, and the band check passed them), or meet at a point with tangents
//!   within the solvers' angular tolerance;
//! - `Cross` where they meet at a point transversally (bands crossing past free ends, #22798).
//!
//! `Overlap` is not recorded: bands that overlap by more than the tolerance are refused by the
//! band check, and the rails of a refused size meet in no contact. A meeting at an end of both
//! rails (a corner's) is not a meet, as in `split_touching_rails`, and nor is a contact of a
//! chain's rails with its own. A rail whose convex hull is not certain is tried against every
//! rail on its face. `margin` is `0.0`. The track parameter of a point is its closest point on
//! the solver's chain edge, as the trace producer takes it.

use crate::blend::fillet_corner::p1::test_g1_continuity;
use crate::blend::fillet_geom::p1::{FilletEdgeType, FilletGeomType};
use crate::blend::plan::event::{EventKind, EventSource, MeetContact, Place, Resolution};
use crate::blend::plan::piece::SpineRange;
use crate::blend::plan::produce::trace::edge_arc;
use crate::blend::plan::produce::{Claimed, ProduceCx};
use crate::blend::plan::track::{Chain, ChainEdge, TrackBuilder, TrackId};
use crate::curve::curve::Curve;
use crate::geom::extent1d::Extent1d;
use crate::intersect::api_intersectors::curve_contacts;
use crate::kernel::Kernel;
use crate::math::{Point3, Vec3};
use crate::query::api_queries::curve_closest_point;
use crate::topology::edgeuse::p1 as eu;
use crate::topology::{edge, Brep, EdgeId, FaceId, VertexId};
use crate::{Result, SolidError};

const OP: &str = "blend::plan::produce::meet";

/// One rail of a default solver geometry, on its original face.
struct MeetRail {
    /// The chain it belongs to (its track's index).
    chain: usize,
    /// Its solver's picked edge's index in that chain.
    at: usize,
    face: FaceId,
    curve: Curve,
    interval: Extent1d,
    /// The points that end the rail (one for a closed rail).
    ends: Vec<Point3>,
    /// The corners of a box that holds the rail's curve, where its hull is certain.
    hull: Option<[[f64; 3]; 2]>,
    /// The solver's angular tolerance.
    ang_tol: f64,
}

/// What a contact is, and where: the other track, the face, the point on this track's rail.
type Where = (TrackId, FaceId, Point3);

/// The meet producer ([`crate::blend::plan::produce::ProduceFn`]).
///
/// # Errors
/// A query on the body or the session's pseudo B-rep fails; the picks do not make the chain
/// being produced.
pub fn produce(cx: &mut ProduceCx<'_>, chain: &Chain, out: &mut TrackBuilder) -> Result<Claimed> {
    let chains = chains_of(cx)?;
    let Some(me) = chains.iter().position(|c| same_chain(c, chain)) else {
        return Err(SolidError::invalid_input(
            OP,
            "the picks do not make the chain being produced",
        ));
    };
    if chains.len() < 2 {
        return Ok(Claimed::Nothing);
    }
    let (rails, tol) = gather(cx, &chains)?;
    if tol.partial_cmp(&0.0) != Some(core::cmp::Ordering::Greater) {
        return Ok(Claimed::Nothing);
    }
    // a meeting that close to a rail's end is at that end (`split_touching_rails`)
    let one_point = 2.0 * tol;
    let mut claimed = Claimed::Nothing;
    for a in rails.iter().filter(|r| r.chain == me) {
        for b in rails.iter().filter(|r| r.chain != me && r.face == a.face) {
            if let (Some(ha), Some(hb)) = (&a.hull, &b.hull) {
                if apart(ha, hb, tol) {
                    continue;
                }
            }
            let contacts = curve_contacts(cx.k, &a.curve, &a.interval, &b.curve, &b.interval, tol)?;
            let track = TrackId(u32::try_from(b.chain).unwrap_or(u32::MAX));
            for [(s1, s2), (e1, e2)] in contacts.stretches {
                let at = a.curve.evaluate_point(cx.k, s1)?;
                let ranges = (
                    on_track(cx, &chains, a, [s1, e1])?,
                    on_track(cx, &chains, b, [s2, e2])?,
                );
                record(cx, out, (track, a.face, at), ranges, MeetContact::Touch);
                claimed = Claimed::Recorded;
            }
            for (ta, tb) in contacts.points {
                let (pa, pb) = (
                    a.curve.evaluate_point(cx.k, ta)?,
                    b.curve.evaluate_point(cx.k, tb)?,
                );
                let near_end =
                    |r: &MeetRail, p: Point3| r.ends.iter().any(|e| e.distance(p) <= one_point);
                if near_end(a, pa) && near_end(b, pb) {
                    continue;
                }
                let contact = if tangent(cx.k, a, ta, b, tb)? {
                    MeetContact::Touch
                } else {
                    MeetContact::Cross
                };
                let ranges = (
                    on_track(cx, &chains, a, [ta, ta])?,
                    on_track(cx, &chains, b, [tb, tb])?,
                );
                record(cx, out, (track, a.face, pa), ranges, contact);
                claimed = Claimed::Recorded;
            }
        }
    }
    Ok(claimed)
}

/// Writes the `Meet` of the track being produced, at the start of its range.
fn record(
    cx: &ProduceCx<'_>,
    out: &mut TrackBuilder,
    (other, on, point): Where,
    (range, other_range): (SpineRange, SpineRange),
    contact: MeetContact,
) {
    out.event(
        Place { t: range.t0, point },
        EventKind::Meet {
            other,
            on,
            range,
            other_range,
            contact,
        },
        EventSource::Trace,
        0.0,
        Resolution::Continues,
        cx.tol,
    );
}

/// Whether two boxes lie further apart than `tol`.
fn apart(a: &[[f64; 3]; 2], b: &[[f64; 3]; 2], tol: f64) -> bool {
    (0..3).any(|i| a[0][i] > b[1][i] + tol || b[0][i] > a[1][i] + tol)
}

/// Whether rails `a` (at `ta`) and `b` (at `tb`) run along each other there: tangents within
/// the solvers' angular tolerance of parallel.
fn tangent(k: &Kernel, a: &MeetRail, ta: f64, b: &MeetRail, tb: f64) -> Result<bool> {
    let slope = |r: &MeetRail, t: f64| -> Result<Option<Vec3>> {
        Ok(r.curve.evaluate(k, t, 1, false, true)?.get(1).copied())
    };
    let (Some(da), Some(db)) = (slope(a, ta)?, slope(b, tb)?) else {
        return Ok(false);
    };
    let angle = da.cross(db).length().atan2(da.dot(db));
    let tol = a.ang_tol.max(b.ang_tol);
    Ok(angle <= tol || core::f64::consts::PI - angle <= tol)
}

/// The stretch of the track that rail `r` covers between its curve's parameters `us`.
fn on_track(cx: &ProduceCx<'_>, chains: &[Chain], r: &MeetRail, us: [f64; 2]) -> Result<SpineRange> {
    let Some(chain) = chains.get(r.chain) else {
        return Err(SolidError::invalid_input(OP, "a rail off its chain"));
    };
    let mut ts = [0.0; 2];
    for (t, u) in ts.iter_mut().zip(us) {
        let p = r.curve.evaluate_point(cx.k, u)?;
        *t = t_of(cx.k, &*cx.target, chain, r.at, p, cx.tol)?;
    }
    Ok(SpineRange {
        t0: ts[0].min(ts[1]),
        t1: ts[0].max(ts[1]),
    })
}

/// The rails of every default geometry of every live solver, each with its chain, and the
/// largest tolerance of the solvers.
fn gather(cx: &ProduceCx<'_>, chains: &[Chain]) -> Result<(Vec<MeetRail>, f64)> {
    let pseudo = cx.pseudo.brep();
    let mut rails = Vec::new();
    let mut tol: f64 = 0.0;
    for (index, solver) in cx.solvers.iter().enumerate() {
        let Some(solver) = solver else { continue };
        if !live(cx, index) {
            continue;
        }
        let base = solver.base();
        tol = tol.max(base.approx_tol_3d);
        let Some(u0) = base.edgeuses[0] else { continue };
        let Some(picked) = eu::edge(&*cx.target, u0)? else {
            continue;
        };
        let Some((ci, at)) = chains.iter().enumerate().find_map(|(ci, c)| {
            c.edges
                .iter()
                .position(|e| e.edge == picked)
                .map(|at| (ci, at))
        }) else {
            continue;
        };
        for &g in &base.fillet_geoms {
            let geom = cx.pseudo.geom(g)?;
            if geom.fillet_geom_type() != FilletGeomType::Default {
                continue;
            }
            for side in 0..2 {
                let mut all: Vec<EdgeId> = geom.rail(side).into_iter().collect();
                all.extend_from_slice(if side == 0 {
                    &geom.other_rails1
                } else {
                    &geom.other_rails2
                });
                for rail in all {
                    let record = cx.pseudo.fillet_edge(rail)?;
                    if record.fillet_edge_type() != FilletEdgeType::Rail {
                        continue;
                    }
                    let Some(face) = record.original_face() else {
                        continue;
                    };
                    let Some(curve) = edge::curve(pseudo, rail)? else {
                        continue;
                    };
                    let mut ends = Vec::new();
                    for v in edge::vertices(pseudo, rail, None)?.into_iter().flatten() {
                        ends.push(pseudo.vertex(v)?.point);
                    }
                    let interval = curve.natural_interval();
                    rails.push(MeetRail {
                        chain: ci,
                        at,
                        face,
                        hull: hull_box(curve, &interval),
                        curve: curve.clone(),
                        interval,
                        ends,
                        ang_tol: base.ang_tol_rad,
                    });
                }
            }
        }
    }
    Ok((rails, tol))
}

/// The box of the points whose convex hull holds `curve` over `interval`, where that is
/// certain.
fn hull_box(curve: &Curve, interval: &Extent1d) -> Option<[[f64; 3]; 2]> {
    let points = curve.piece_hull_points(interval)?;
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for (p, err) in points {
        for (i, x) in [p.x, p.y, p.z].into_iter().enumerate() {
            if !x.is_finite() || !err.is_finite() {
                return None;
            }
            lo[i] = lo[i].min(x - err);
            hi[i] = hi[i].max(x + err);
        }
    }
    Some([lo, hi])
}

/// Whether solver `index` is one the executive builds from (`active` empty: every one).
fn live(cx: &ProduceCx<'_>, index: usize) -> bool {
    cx.active.is_empty()
        || cx
            .active
            .iter()
            .any(|id| usize::try_from(id.0).ok() == Some(index))
}

/// Whether `a` and `b` are one chain: the same edges the same way round.
fn same_chain(a: &Chain, b: &Chain) -> bool {
    a.closed == b.closed
        && a.edges.len() == b.edges.len()
        && a.edges
            .iter()
            .zip(&b.edges)
            .all(|(x, y)| x.edge == y.edge && x.reversed == y.reversed)
}

/// The start and end vertices of `e`.
fn ends(b: &Brep, e: EdgeId) -> Result<[Option<VertexId>; 2]> {
    Ok([edge::start_vertex(b, e)?, edge::end_vertex(b, e)?])
}

/// The chains of the picks, as the session makes them (`session/plan.rs`, `chains`): maximal
/// runs joined where they continue each other G1, in the order of each chain's first pick, a
/// closed one starting at its lowest vertex.
fn chains_of(cx: &ProduceCx<'_>) -> Result<Vec<Chain>> {
    let b: &Brep = &*cx.target;
    let picks = &cx.input.picks;
    let ang_tol_deg = cx
        .solvers
        .iter()
        .enumerate()
        .filter(|&(i, _)| live(cx, i))
        .find_map(|(_, s)| s.as_ref())
        .map_or(0.0, |s| s.base().ang_tol_rad.to_degrees());
    let mut used = vec![false; picks.len()];
    let mut chains = Vec::new();
    for first in 0..picks.len() {
        if used.get(first).copied().unwrap_or(true) {
            continue;
        }
        if let Some(u) = used.get_mut(first) {
            *u = true;
        }
        let Some(&e0) = picks.get(first) else {
            continue;
        };
        let [s0, z0] = ends(b, e0)?;
        let mut run = vec![(e0, false)];
        let mut closed = s0 == z0;
        for forward in [true, false] {
            let mut at = if forward { z0 } else { s0 };
            let mut end = e0;
            while !closed {
                let Some((i, e, reversed, next)) =
                    next_in_chain(cx.k, b, picks, &used, (end, at), forward, ang_tol_deg)?
                else {
                    break;
                };
                if let Some(u) = used.get_mut(i) {
                    *u = true;
                }
                if forward {
                    run.push((e, reversed));
                } else {
                    run.insert(0, (e, reversed));
                }
                at = next;
                end = e;
                if forward && at == s0 {
                    closed = test_g1_continuity(cx.k, b, s0, Some(e), Some(e0), ang_tol_deg)?.0;
                    break;
                }
            }
        }
        if closed && run.len() > 1 {
            let starts: Vec<Option<VertexId>> = run
                .iter()
                .map(|&(e, reversed)| ends(b, e).map(|[s, z]| if reversed { z } else { s }))
                .collect::<Result<_>>()?;
            if let Some(lowest) =
                (0..starts.len()).min_by_key(|&i| starts.get(i).copied().flatten())
            {
                run.rotate_left(lowest);
            }
        }
        let mut edges = Vec::with_capacity(run.len());
        let mut t = 0.0;
        for (e, reversed) in run {
            let length = edge_arc(cx.k, b, e, &edge::interval(b, e)?, b.tolerance())?;
            edges.push(ChainEdge {
                edge: e,
                reversed,
                t0: t,
                t1: t + length,
            });
            t += length;
        }
        chains.push(Chain { edges, closed });
    }
    Ok(chains)
}

/// The next unused pick at `at` that continues the chain's end edge `end` G1: its index among
/// the picks, its edge, whether the chain runs against it and the vertex at its other end.
/// `forward`: the chain runs on from `at`; otherwise it runs into `at`.
fn next_in_chain(
    k: &Kernel,
    b: &Brep,
    picks: &[EdgeId],
    used: &[bool],
    (end, at): (EdgeId, Option<VertexId>),
    forward: bool,
    ang_tol_deg: f64,
) -> Result<Option<(usize, EdgeId, bool, Option<VertexId>)>> {
    let Some(v) = at else { return Ok(None) };
    for (i, (&e, &u)) in picks.iter().zip(used).enumerate() {
        if u {
            continue;
        }
        let [s, z] = ends(b, e)?;
        if s != Some(v) && z != Some(v) {
            continue;
        }
        if !test_g1_continuity(k, b, Some(v), Some(end), Some(e), ang_tol_deg)?.0 {
            continue;
        }
        let starts_here = s == Some(v);
        let reversed = if forward { !starts_here } else { starts_here };
        let other = if starts_here { z } else { s };
        return Ok(Some((i, e, reversed, other)));
    }
    Ok(None)
}

/// The track parameter of `p`: its closest point on chain edge `own` of `chain`, as arc length
/// along the chain, measured from the end the chain reaches the edge by (as the trace
/// producer's).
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
