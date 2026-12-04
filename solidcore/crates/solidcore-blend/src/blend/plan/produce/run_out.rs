//! The run-out producer: where the blend's caller carries an equal chamfer or a constant round
//! on past its edges' ends (`run_out::plan`), the `End` at each end of the chain, on the faces
//! the run-out prism crosses there.
//!
//! Upstream: none (solidcore's; the blend track, BT-15).
//!
//! Reads `run_out::plan` on the session's body, picks and sizes, as the caller does once the
//! session has failed. Writes, at each end of an open chain, an `End` on the faces the run-out's
//! section crosses past the end vertex: the vertex's faces between the end edge's two, from side
//! A to side B, then each face beyond one of those across an edge that meets the section past
//! the vertex, in the order the walk reaches them; `across` holds the edges walked, typed.
//!
//! Deviations: not ported. The run-out is not the session's: its caller runs it after the
//! session refused or failed, so it is reported at `PlanStage::Failed` only. An edge meets the
//! section where, as a line, its stretch past the vertex enters the section's region (the
//! chamfer's triangle, or a round's corner between the edge and its arc), within the body's
//! tolerance; an edge that is not a line is tested at its two vertices only. The borders are
//! typed at a vertex of their edge with `query::faces_continue` and `query::edge_turn::convex_at`
//! until the border walker (BT-08) types them. Its `BlendEnd` is `OnEndFace`: the blend ends on
//! the faces it leaves the part through.

use crate::blend::blend_corner::BlendEnd;
use crate::blend::fillet_executive::session::SolverObject;
use crate::blend::fillet_solver::p1::FilletSurfaceGenerator;
use crate::blend::plan::blend_plan::PlanStage;
use crate::blend::plan::event::{EventKind, EventSource, Place, Resolution};
use crate::blend::plan::produce::{Claimed, ProduceCx};
use crate::blend::plan::track::{Chain, ChainEdge, TrackBuilder};
use crate::blend::run_out::{plan, RunOut, RunOutKind, RunOutSection};
use crate::curve::curve::CurveKind;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::query::border::Border;
use crate::query::edge_turn::convex_at;
use crate::query::faces_continue::{faces_continue, Continues};
use crate::surface::procedural_blend::chamfer::ChamferSize;
use crate::topology::edgeuse::p1 as eu;
use crate::topology::topology_traverser::face_edges;
use crate::topology::{edge, vertex, Brep, EdgeId, FaceId, VertexId};
use crate::{Point3, Result, SolidError, Vec3};

const OP: &str = "blend::plan::produce::run_out";

/// The run-out producer ([`crate::blend::plan::produce::ProduceFn`]).
///
/// # Errors
/// A query on the body fails, or `run_out::plan` does.
pub fn produce(cx: &mut ProduceCx<'_>, chain: &Chain, out: &mut TrackBuilder) -> Result<Claimed> {
    if cx.stage != PlanStage::Failed || chain.closed {
        return Ok(Claimed::Nothing);
    }
    let Some((kind, each, smooth)) = asked(cx)? else {
        return Ok(Claimed::Nothing);
    };
    let Some(plans) = plan(cx.k, cx.target, &cx.input.picks, kind, &each)? else {
        return Ok(Claimed::Nothing);
    };
    let (Some(first), Some(last)) = (chain.edges.first(), chain.edges.last()) else {
        return Ok(Claimed::Nothing);
    };
    let Some(along) = side_a_orientation(cx, first)? else {
        return Ok(Claimed::Nothing);
    };
    // an open chain's ends lie where its pieces end (a corner sets them back from the vertex)
    let spines = out.spines();
    let t_first = spines
        .iter()
        .map(|s| s.t0)
        .reduce(f64::min)
        .unwrap_or(first.t0);
    let t_last = spines
        .iter()
        .map(|s| s.t1)
        .reduce(f64::max)
        .unwrap_or(last.t1);
    // the walk past an end stays off every picked edge and its faces: two picks on one line
    // carry one prism, and the band past one is the other's
    let mut picked_faces = Vec::new();
    for &e in &cx.input.picks {
        for f in edge::faces(&*cx.target, e, None)? {
            if !picked_faces.contains(&f) {
                picked_faces.push(f);
            }
        }
    }
    let mut recorded = false;
    for (ce, at_start, t) in [(first, true, t_first), (last, false, t_last)] {
        let Some(run) = cx
            .input
            .picks
            .iter()
            .position(|&p| p == ce.edge)
            .and_then(|i| plans.get(i))
        else {
            continue;
        };
        let b: &Brep = cx.target;
        let [s, z] = [
            edge::start_vertex(b, ce.edge)?,
            edge::end_vertex(b, ce.edge)?,
        ];
        let (v, other) = if at_start == ce.reversed {
            (z, s)
        } else {
            (s, z)
        };
        let (Some(v), Some(other)) = (v, other) else {
            continue;
        };
        let [fa, fb] = side_faces(cx, ce, along)?;
        let b: &Brep = cx.target;
        let Some((mut on, mut walked)) = fan(b, v, ce.edge, fa, fb)? else {
            continue;
        };
        if on.is_empty() {
            continue;
        }
        let band = Band::new(run, b.vertex(v)?.point, b.vertex(other)?.point, cx.tol);
        beyond_fan(cx, &band, &picked_faces, &mut on, &mut walked)?;
        let mut across = Vec::new();
        for (from, beyond, e) in walked {
            across.push(border(cx, from, beyond, e, &band, smooth)?);
        }
        let point = cx.target.vertex(v)?.point;
        out.event(
            Place { t, point },
            EventKind::End {
                end: BlendEnd::OnEndFace,
                vertex: Some(v),
                on,
                across,
            },
            EventSource::Topology,
            0.0,
            Resolution::Continues,
            cx.tol,
        );
        recorded = true;
    }
    Ok(if recorded {
        Claimed::Recorded
    } else {
        Claimed::Nothing
    })
}

/// Whether solver `index` is one the executive builds from.
fn live(cx: &ProduceCx<'_>, index: usize) -> bool {
    cx.active.is_empty()
        || cx
            .active
            .iter()
            .any(|id| usize::try_from(id.0).ok() == Some(index))
}

/// The live solver whose first edge use is on `e`.
fn solver_of<'s>(cx: &'s ProduceCx<'_>, e: EdgeId) -> Result<Option<&'s SolverObject>> {
    for (index, solver) in cx.solvers.iter().enumerate() {
        let Some(solver) = solver else { continue };
        if !live(cx, index) {
            continue;
        }
        if let Some(u0) = solver.base().edgeuses[0] {
            if eu::edge(&*cx.target, u0)? == Some(e) {
                return Ok(Some(solver));
            }
        }
    }
    Ok(None)
}

/// What the caller's run-out is asked for: an equal chamfer's distance or a constant round's
/// radius for each pick, in the picks' order, and the solvers' smooth angle. `None` for any
/// other blend, a pick no live solver blends, or picks of two kinds.
fn asked(cx: &ProduceCx<'_>) -> Result<Option<(RunOutKind, Vec<f64>, f64)>> {
    let mut kind = None;
    let mut each = Vec::new();
    let mut smooth = f64::NAN;
    for &pick in &cx.input.picks {
        let Some(solver) = solver_of(cx, pick)? else {
            return Ok(None);
        };
        let Some((k, size)) = size_of(solver) else {
            return Ok(None);
        };
        if kind.is_some_and(|known| known != k) {
            return Ok(None);
        }
        kind = Some(k);
        each.push(size);
        smooth = solver.base().ang_tol_rad;
    }
    Ok(kind.map(|k| (k, each, smooth)))
}

/// The run-out kind and size of a solver: an equal chamfer's distance, a constant round's
/// radius; `None` for any other.
fn size_of(solver: &SolverObject) -> Option<(RunOutKind, f64)> {
    let base = solver.base();
    if let Some(chamfer) = &base.chamfer {
        return match chamfer.size {
            ChamferSize::Distances([a, b]) if a == b => Some((RunOutKind::Chamfer, a)),
            _ => None,
        };
    }
    if matches!(base.fsg, Some(FilletSurfaceGenerator::GnSection(_))) {
        return None;
    }
    match solver {
        SolverObject::ConstantRadius(s) => {
            s.fillet_radii.first().map(|r| (RunOutKind::Round, r.abs()))
        }
        _ => None,
    }
}

/// Side A's orientation (design §2.3), as the trace takes it: the first chain edge's first
/// edge use's orientation, run the chain's way. `None` where no live solver blends it.
fn side_a_orientation(cx: &ProduceCx<'_>, first: &ChainEdge) -> Result<Option<bool>> {
    let Some(solver) = solver_of(cx, first.edge)? else {
        return Ok(None);
    };
    let Some(u0) = solver.base().edgeuses[0] else {
        return Ok(None);
    };
    let same = eu::orientation(&*cx.target, u0)? == OrientType::Same;
    Ok(Some(same != first.reversed))
}

/// The faces of chain edge `ce` on sides A and B, as the trace takes them: its solver's edge
/// uses, side A the one whose orientation, run the chain's way, is `along`.
fn side_faces(cx: &ProduceCx<'_>, ce: &ChainEdge, along: bool) -> Result<[FaceId; 2]> {
    let uses = solver_of(cx, ce.edge)?.map(|s| s.base().edgeuses);
    let Some([Some(u0), Some(u1)]) = uses else {
        return Err(SolidError::invalid_input(
            OP,
            "a chain edge no solver blends",
        ));
    };
    let b: &Brep = cx.target;
    let same = (eu::orientation(b, u0)? == OrientType::Same) != ce.reversed;
    let [ua, ub] = if same == along { [u0, u1] } else { [u1, u0] };
    match (eu::face(b, ua)?, eu::face(b, ub)?) {
        (Some(a), Some(z)) if a != z => Ok([a, z]),
        _ => Err(SolidError::invalid_input(
            OP,
            "a chain edge without a face on each side",
        )),
    }
}

/// An edge walked from one face to the next: the face, the face beyond, the edge.
type Walked = (FaceId, FaceId, EdgeId);

/// The faces at `v` and the edges walked between consecutive ones.
type Fan = (Vec<FaceId>, Vec<Walked>);

/// The faces round `v` from `fa` to `fb` the way that does not cross `own`, each once and
/// neither `fa` nor `fb`, with the edges between consecutive ones (a seam is passed through).
/// `None` where the walk does not reach `fb` (a face at `v` twice, an edge at `v` with nothing
/// beyond it).
fn fan(b: &Brep, v: VertexId, own: EdgeId, fa: FaceId, fb: FaceId) -> Result<Option<Fan>> {
    let all = vertex::edges(b, v, None)?;
    let mut crossed = vec![own];
    let mut on: Vec<FaceId> = Vec::new();
    let mut walked: Vec<Walked> = Vec::new();
    let mut at = fa;
    for _ in 0..=all.len() {
        let Some(next) = vertex::edges(b, v, Some(at))?
            .into_iter()
            .find(|e| !crossed.contains(e))
        else {
            return Ok(None);
        };
        crossed.push(next);
        let beyond = edge::faces(b, next, None)?
            .into_iter()
            .find(|&f| f != at)
            .unwrap_or(at);
        if beyond == fb {
            return Ok(Some((on, walked)));
        }
        if beyond == fa || (beyond != at && on.contains(&beyond)) {
            return Ok(None);
        }
        if beyond != at {
            if !on.is_empty() {
                walked.push((at, beyond, next));
            }
            on.push(beyond);
        }
        at = beyond;
    }
    Ok(None)
}

/// Adds to `on` each face beyond a face of it across an edge that meets `band`, and to
/// `walked` that edge; never a picked edge, nor one of `picked`, the picked edges' faces.
fn beyond_fan(
    cx: &ProduceCx<'_>,
    band: &Band,
    picked: &[FaceId],
    on: &mut Vec<FaceId>,
    walked: &mut Vec<Walked>,
) -> Result<()> {
    let b: &Brep = cx.target;
    let mut next = 0;
    while let Some(&f) = on.get(next) {
        next += 1;
        for e in face_edges(b, f)? {
            if cx.input.picks.contains(&e) {
                continue;
            }
            for g in edge::faces(b, e, None)? {
                if g == f || picked.contains(&g) || on.contains(&g) {
                    continue;
                }
                if band.meets(cx, e)? {
                    on.push(g);
                    walked.push((f, g, e));
                }
            }
        }
    }
    Ok(())
}

/// A run-out's section past one end of its edge: the section's frame, the end's place along
/// the edge's line and the way past it, and the body's tolerance.
struct Band {
    origin: Point3,
    x: Vec3,
    y: Vec3,
    along: Vec3,
    /// The end vertex's place along `along` from `origin`, and +1 or -1 the way past it.
    end: f64,
    past: f64,
    /// The section's corner: the edge, then its contact points on the first and second faces.
    corner: [[f64; 2]; 3],
    /// A round's arc: its centre and radius (the corner outside it is the section).
    arc: Option<([f64; 2], f64)>,
    tol: f64,
}

impl Band {
    fn new(run: &RunOut, end: Point3, other: Point3, tol: f64) -> Self {
        let along = run.x.cross(run.y);
        let along = along.length_and_unit().map_or(along, |(_, u)| u);
        let at = |p: Point3| (p - run.origin).dot(along);
        let (corner, arc) = match run.section {
            RunOutSection::Triangle(corner) => (corner, None),
            RunOutSection::Round {
                t0,
                t1,
                centre,
                radius,
                ..
            } => ([[0.0, 0.0], t0, t1], Some((centre, radius))),
        };
        Self {
            origin: run.origin,
            x: run.x,
            y: run.y,
            along,
            end: at(end),
            past: if at(end) >= at(other) { 1.0 } else { -1.0 },
            corner,
            arc,
            tol,
        }
    }

    /// `p` in the section's frame, and how far past the end along the edge's line.
    fn place(&self, p: Point3) -> ([f64; 2], f64) {
        let d = p - self.origin;
        (
            [d.dot(self.x), d.dot(self.y)],
            (d.dot(self.along) - self.end) * self.past,
        )
    }

    /// Whether edge `e` meets the section past the end: as a line, the stretch of it between
    /// its vertices; otherwise at one of its vertices.
    fn meets(&self, cx: &ProduceCx<'_>, e: EdgeId) -> Result<bool> {
        let b: &Brep = cx.target;
        let (Some(s), Some(z)) = (edge::start_vertex(b, e)?, edge::end_vertex(b, e)?) else {
            return Ok(false);
        };
        let (p, q) = (b.vertex(s)?.point, b.vertex(z)?.point);
        let line = edge::curve(b, e)?.is_some_and(|c| matches!(c.kind(), CurveKind::Line(_)));
        if line {
            return Ok(self.stretch_meets(p, q));
        }
        Ok(self.stretch_meets(p, p) || self.stretch_meets(q, q))
    }

    /// Whether the segment from `p` to `q` meets the section past the end, within the
    /// tolerance: clipped to the half-spaces past the end and inside the corner's three sides,
    /// and for a round not wholly within its arc's disc.
    fn stretch_meets(&self, p: Point3, q: Point3) -> bool {
        let ((a, pa), (z, pz)) = (self.place(p), self.place(q));
        let mut lo = 0.0_f64;
        let mut hi = 1.0_f64;
        let mut keep = |f0: f64, f1: f64| {
            // f(t) = f0 + t (f1 - f0) >= 0
            let d = f1 - f0;
            if d > 0.0 {
                lo = lo.max(-f0 / d);
            } else if d < 0.0 {
                hi = hi.min(-f0 / d);
            } else if f0 < 0.0 || f0.is_nan() {
                hi = -1.0;
            }
        };
        keep(pa + self.tol, pz + self.tol);
        let [c0, c1, c2] = self.corner;
        for (u, w) in [(c0, c1), (c1, c2), (c2, c0)] {
            let side = [w[0] - u[0], w[1] - u[1]];
            let len = side[0].hypot(side[1]);
            if !(len > 0.0 && len.is_finite()) {
                return false;
            }
            let inside =
                |r: [f64; 2]| (side[0] * (r[1] - u[1]) - side[1] * (r[0] - u[0])) / len + self.tol;
            keep(inside(a), inside(z));
        }
        if lo > hi || lo.is_nan() || hi.is_nan() {
            return false;
        }
        let Some((centre, radius)) = self.arc else {
            return true;
        };
        let at = |t: f64| [a[0] + t * (z[0] - a[0]), a[1] + t * (z[1] - a[1])];
        let within = |r: [f64; 2]| (r[0] - centre[0]).hypot(r[1] - centre[1]) < radius - self.tol;
        !(within(at(lo)) && within(at(hi)))
    }
}

/// The border `e` is to a foot on `from` crossing into `beyond`, at the vertex of `e` nearer
/// the edge's line in `band`'s section: a split of one surface, a sharp edge by its convexity
/// there, else a tangent one (`smooth` the solvers' angle).
fn border(
    cx: &mut ProduceCx<'_>,
    from: FaceId,
    beyond: FaceId,
    e: EdgeId,
    band: &Band,
    smooth: f64,
) -> Result<Border> {
    if faces_continue(&*cx.target, from, beyond, e)? == Continues::Proved {
        return Ok(Border::Smooth {
            edge: e,
            beyond,
            same_surface: true,
        });
    }
    let b: &Brep = cx.target;
    let mut at = None;
    let mut nearest = f64::INFINITY;
    for v in [edge::start_vertex(b, e)?, edge::end_vertex(b, e)?]
        .into_iter()
        .flatten()
    {
        let ([x, y], _) = band.place(b.vertex(v)?.point);
        let d = x.hypot(y);
        if d < nearest {
            nearest = d;
            at = Some(v);
        }
    }
    let Some(v) = at else {
        return Err(SolidError::invalid_input(
            OP,
            "a border edge without a vertex",
        ));
    };
    let smooth = if smooth > 0.0 && smooth < core::f64::consts::FRAC_PI_2 {
        smooth
    } else {
        core::f64::consts::FRAC_PI_4
    };
    Ok(match convex_at(cx.k, cx.target, e, v, smooth)? {
        Some(true) => Border::Convex { edge: e, beyond },
        Some(false) => Border::Concave { edge: e, beyond },
        None => Border::Smooth {
            edge: e,
            beyond,
            same_surface: false,
        },
    })
}
