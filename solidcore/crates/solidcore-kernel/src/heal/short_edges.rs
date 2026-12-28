//! Not upstream: the short edges of an imported B-rep that [`super::tolerance_defects`] would make a
//! vertex, but for an edge beside them that holds too little ([`short_edges`]). The check refuses an
//! edge shorter than its tolerance (`SmEdge` test #7): past that size it has no meaning of its own
//! (`docs/validity-and-tolerances.md` §8). Squeezing it moves the end of every edge beside it, by
//! half its length or so, and the heal grows no tolerance: where such an edge already lies off a face
//! by its own gap, the two together can pass what it holds, and the short edge stays.
//!
//! Both are the file's own, so a tolerance may grow to cover them (§8), with a proved bound: this
//! module works out what each edge at the short edge's ends needs. It writes nothing, and what the
//! wider tubes and balls reach is asked of the healed B-rep ([`super::narrow_sides::stay_clear`]).

use crate::error::Result;
use crate::kernel::Kernel;
use crate::math::Point3;
use crate::topology::brep::p1;
use crate::topology::face::p4 as face4;
use crate::topology::{edge, vertex, Brep, EdgeId, VertexId};

use super::narrow_sides::{chord, edge_gap, two_ends, GAP_SHARE, MOST_TO_THE_BODY};
use super::stitch::bounds;
use super::tolerance_defects::{
    b_spline_of, curve_of, face_gaps, midpoint, re_ended_ends, short_edge_bound, squeeze_targets,
    within,
};
use crate::query::curve_surface_gap::curve_face_gap_bound_within;

const OP: &str = "heal::short_edges";

/// The fewest edges of a face that keeps its shape without one of them.
const FEWEST_EDGES: usize = 4;

/// What an edge is given, over twice its gap and its end's move. The heal proves the moved curve's gap
/// anew, and its bound can pass the sum of these two by rounding, so some room is needed; one per cent is
/// a choice, far more than rounding takes. It accepts nothing: the heal's own proof does.
const ROOM_FOR_THE_PROOF: f64 = 1.01;

/// A short edge that can become a vertex once the edges beside it hold what they need.
#[derive(Clone, Debug, PartialEq)]
pub struct ShortEdge {
    /// The edge.
    pub edge: EdgeId,
    /// Where its two ends are.
    pub points: [Point3; 2],
    /// A bound of how long it is, mm: twice how far it reaches from its middle.
    pub length: f64,
    /// A bound of how far an edge at its ends lies off a face it bounds, mm.
    pub gap: f64,
    /// Each edge at its ends with the tolerance it needs, mm.
    pub edges: Vec<(EdgeId, f64)>,
    /// The largest of those.
    pub tolerance: f64,
}

/// The edges of `b` among those `refused` tells, which the check refuses for being shorter than their
/// tolerance, that some edge beside them keeps from becoming a vertex; in the order of `b`'s edges.
///
/// Each edge at the short one's ends needs twice the sum of its own proved gap and how far its end
/// moves ([`GAP_SHARE`]), and a hundredth more ([`ROOM_FOR_THE_PROOF`]). The move is from where its curve
/// ends, which can lie off the vertex, and counts as no less than the short edge reaches from its middle.
/// A short edge is left out where every edge beside it holds that already (then
/// something else is in the way), where a gap is not proved, where a tolerance would pass `most` or
/// [`MOST_TO_THE_BODY`], where it would reach another vertex or the whole of an edge beside it, and
/// where a face on it has fewer than four edges and would lose its shape.
///
/// # Errors
///
/// [`crate::error::SolidError::Cancelled`]; those of the topology read and of the gap bound.
pub fn short_edges(
    k: &Kernel,
    b: &Brep,
    refused: &dyn Fn(EdgeId) -> bool,
    most: f64,
) -> Result<Vec<ShortEdge>> {
    let most = most.min(MOST_TO_THE_BODY * b.tolerance());
    let vertices = p1::vertices(b, None)?;
    measure_all(k, b, refused);
    let mut out = Vec::new();
    for e in p1::edges(b, None)? {
        k.check_cancelled(OP)?;
        if refused(e) {
            out.extend(short_at(k, b, e, most, &vertices)?);
        }
    }
    Ok(out)
}

/// Scratch, not for a PR: one `[debug measure]` line per refused edge, and one per edge beside it.
fn measure_all(k: &Kernel, b: &Brep, refused: &dyn Fn(EdgeId) -> bool) {
    let targets = match squeeze_targets(k, b) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("[debug measure] no clusters: {e}");
            return;
        }
    };
    let Ok(edges) = p1::edges(b, None) else {
        return;
    };
    eprintln!(
        "[debug measure] body: {} edges, {} refused, tolerance {:e}",
        edges.len(),
        edges.iter().filter(|&&e| refused(e)).count(),
        b.tolerance()
    );
    for e in edges {
        if refused(e) {
            if let Err(why) = measure(k, b, e, &targets) {
                eprintln!(
                    "[debug measure] tiny edge #{} not measured: {why}",
                    e.index()
                );
            }
        }
    }
}

/// [`measure_all`]'s lines for `short`.
fn measure(k: &Kernel, b: &Brep, short: EdgeId, targets: &[(VertexId, Point3)]) -> Result<()> {
    let Some([v, w]) = two_ends(b, short)? else {
        eprintln!("[debug measure] tiny edge #{} closed", short.index());
        return Ok(());
    };
    let (at_v, at_w) = (vertex::point(b, v)?, vertex::point(b, w)?);
    let middle = midpoint(at_v, at_w);
    let of = |x: VertexId| targets.iter().find(|t| t.0 == x).map(|t| t.1);
    let (cluster, size) = match (of(v), of(w)) {
        (Some(p), Some(q)) if p == q => (p, targets.iter().filter(|t| t.1 == p).count()),
        // (never tried by the usual repair: its vertices are too far apart)
        _ => (middle, 0),
    };
    let range = edge::interval(b, short)?;
    let along = curve_of(b, short)?
        .approximate_length(k, &range, 5, false)?
        .0;
    let reach = |p: Point3| match short_edge_bound(b, short, Some(p)) {
        Ok(Ok(r)) => r,
        _ => f64::NAN,
    };
    eprintln!(
        "[debug measure] tiny edge #{}: along {:e}, vertices apart {:e}, holds {:e}, vertices hold {:e} {:e}, cluster of {}, reach own {:e}, reach cluster {:e}",
        short.index(), along, at_v.distance(at_w), edge::tolerance(b, short)?,
        vertex::tolerance(b, v)?, vertex::tolerance(b, w)?, size, reach(middle), reach(cluster)
    );
    for x in [v, w] {
        for e in vertex::edges(b, x, None)?
            .into_iter()
            .filter(|&e| e != short)
        {
            let (s, t) = edge::start_end_vertices(b, e)?;
            let starts = s == Some(x);
            if s == t || [s, t] == [Some(v), Some(w)] || [s, t] == [Some(w), Some(v)] {
                eprintln!(
                    "[debug measure] tiny edge #{} beside #{}: closed or parallel",
                    short.index(),
                    e.index()
                );
                continue;
            }
            let range = edge::interval(b, e)?;
            let end = if starts { range.min() } else { range.max() };
            let moves = |p: Point3| {
                curve_of(b, e)
                    .and_then(|c| bounds::point_at_curve(p, c, end))
                    .unwrap_or(f64::NAN)
            };
            eprintln!(
                "[debug measure] tiny edge #{} beside #{}: holds {:e}, chord {:e}, moves own {:e}, moves cluster {:e}, faces own [{}], faces cluster [{}]",
                short.index(), e.index(), edge::tolerance(b, e)?, chord(b, e)?, moves(middle), moves(cluster),
                off_faces(k, b, e, starts, middle), if size > 2 { off_faces(k, b, e, starts, cluster) } else { "same".to_string() }
            );
        }
    }
    Ok(())
}

/// How far edge `e`, re-ended at `p`, is off its faces: `ok`, or for the first face that is not proved
/// near enough the kind of its surface, what the repair saw and the bound without its limit.
fn off_faces(k: &Kernel, b: &Brep, e: EdgeId, starts: bool, p: Point3) -> String {
    let ends = (starts.then_some(p), (!starts).then_some(p));
    let c = match re_ended_ends(k, b, e, ends.0, ends.1) {
        Ok(Some(c)) => c,
        Ok(None) => return "cannot be re-ended".into(),
        Err(why) => return format!("not re-ended: {why}"),
    };
    let (f, saw) = match face_gaps(k, b, e, &c) {
        Ok(Ok(_)) => return "ok".into(),
        Ok(Err(first)) => first,
        Err(why) => return format!("no gaps: {why}"),
    };
    let real = || -> Result<Option<f64>> {
        let tolerance = edge::tolerance(b, e)?;
        let Some(s) = b_spline_of(&c) else {
            return Ok(None);
        };
        let r = c.natural_interval();
        let within = [0.5 * tolerance, f64::INFINITY];
        curve_face_gap_bound_within(k, b, f, s, [r.min(), r.max()], tolerance / 100.0, within)
    };
    let kind = (b.face(f).ok())
        .and_then(|f| f.surface.as_ref())
        .map(|s| std::mem::discriminant(s.kind()));
    format!(
        "face #{} {kind:?} saw {saw:?} real {:?}",
        f.index(),
        real().ok().flatten()
    )
}

/// What the edges beside `short` need ([`short_edges`]).
fn short_at(
    k: &Kernel,
    b: &Brep,
    short: EdgeId,
    most: f64,
    vertices: &[VertexId],
) -> Result<Option<ShortEdge>> {
    let Some(ends) = two_ends(b, short)? else {
        eprintln!(
            "[debug repair] tiny edge #{} left by the short-edge step: closed edge",
            short.index()
        );
        return Ok(None);
    };
    let Ok(reach) = short_edge_bound(b, short, None)? else {
        eprintln!(
            "[debug repair] tiny edge #{} left by the short-edge step: no bound of its length",
            short.index()
        );
        return Ok(None);
    };
    if !within(reach, edge::tolerance(b, short)?) {
        eprintln!("[debug repair] tiny edge #{} left by the short-edge step: reaches {:e} from its middle, holds {:e}", short.index(), reach, edge::tolerance(b, short)?);
        return Ok(None);
    }
    for f in edge::faces(b, short, None)? {
        if face4::edges(b, f, None, false, None)?.len() < FEWEST_EDGES {
            eprintln!("[debug repair] tiny edge #{} left by the short-edge step: a face on it has {} edges", short.index(), face4::edges(b, f, None, false, None)?.len());
            return Ok(None);
        }
    }
    let [v, w] = ends;
    let points = [vertex::point(b, v)?, vertex::point(b, w)?];
    let [at_v, at_w] = points;
    let middle = midpoint(at_v, at_w);
    let mut beside: Vec<(EdgeId, f64)> = Vec::new();
    for x in ends {
        for e in vertex::edges(b, x, None)?
            .into_iter()
            .filter(|&e| e != short)
        {
            // Every need is at least `reach / GAP_SHARE`, and an edge must be over four times the largest
            // need long (below): one that is not even that long is refused before the costly gap proofs.
            let long = chord(b, e)? > 4.0 * reach / GAP_SHARE;
            if !long || beside.iter().any(|y| y.0 == e) {
                eprintln!("[debug repair] tiny edge #{} left by the short-edge step: edge #{} beside it is {:e} long (needs over {:e}), or joins both its ends", short.index(), e.index(), chord(b, e)?, 4.0 * reach / GAP_SHARE);
                return Ok(None);
            }
            let range = edge::interval(b, e)?;
            let starts = edge::start_end_vertices(b, e)?.0 == Some(x);
            let end = if starts { range.min() } else { range.max() };
            let Ok(moves) = bounds::point_at_curve(middle, curve_of(b, e)?, end) else {
                eprintln!("[debug repair] tiny edge #{} left by the short-edge step: no distance to the end of edge #{}", short.index(), e.index());
                return Ok(None);
            };
            beside.push((e, moves));
        }
    }
    let mut edges: Vec<(EdgeId, f64)> = Vec::new();
    let (mut gap, mut lacking) = (0.0f64, false);
    for (e, moves) in beside {
        let Some(g) = edge_gap(k, b, e)? else {
            eprintln!("[debug repair] tiny edge #{} left by the short-edge step: no proved gap of edge #{}", short.index(), e.index());
            return Ok(None);
        };
        let needs = ROOM_FOR_THE_PROOF * (g + moves.max(reach)) / GAP_SHARE;
        gap = gap.max(g);
        lacking |= needs > edge::tolerance(b, e)?;
        edges.push((e, needs));
    }
    let tolerance = edges.iter().fold(0.0, |t: f64, x| t.max(x.1));
    if !lacking || !within(tolerance, most) {
        eprintln!("[debug repair] tiny edge #{} left by the short-edge step: lacking {}, needs {:e}, most {:e}, gap {:e}, reach {:e}", short.index(), lacking, tolerance, most, gap, reach);
        return Ok(None);
    }
    for &(e, _) in &edges {
        let long = chord(b, e)? > 4.0 * tolerance;
        if !long {
            eprintln!("[debug repair] tiny edge #{} left by the short-edge step: edge #{} beside it is {:e} long, tolerance needed {:e}", short.index(), e.index(), chord(b, e)?, tolerance);
            return Ok(None);
        }
    }
    for &x in vertices.iter().filter(|x| !ends.contains(x)) {
        let at = vertex::point(b, x)?;
        let own = 2.0 * (tolerance + vertex::tolerance(b, x)?.max(tolerance));
        if !points.iter().all(|p| p.distance(at) > own) {
            eprintln!("[debug repair] tiny edge #{} left by the short-edge step: another vertex is {:e} away, needs {:e}", short.index(), points[0].distance(at).min(points[1].distance(at)), own);
            return Ok(None);
        }
    }
    Ok(Some(ShortEdge {
        edge: short,
        points,
        length: 2.0 * reach,
        gap,
        edges,
        tolerance,
    }))
}
