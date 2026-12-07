//! What a face's boundary is to a rolling ball's foot that reaches it, typed at the place the
//! foot reaches it: the borders of the blend plan (`solidcore_blend::blend::plan`).
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! | Rust               | Upstream |
//! |--------------------|----------|
//! | [`Border`]         | none     |
//! | [`Crossing`]       | none     |
//! | [`border_at`]      | none     |
//! | [`first_crossing`] | none     |
//! | [`borders_of`]     | none     |
//!
//! The walker works in 3D on the body: it never reads a parameter-space position to decide
//! which side of a seam something is on. It classifies at the place, so an edge whose
//! convexity changes along it gives different borders at different parameters. It is
//! read-only: nothing here edits the body's topology or geometry.
//!
//! [`border_at`] reads the two faces' use normals at the place (any surface kind): within the
//! kernel's angle tolerance of each other the border is smooth, else the side the second face
//! leaves the edge on, against the first face's normal, is its convexity (as
//! [`crate::query::edge_turn::convex_at`] reads it at a vertex). A sheet's upward side stands
//! for the outside. [`first_crossing`] meets the rail with every border's curve in closed form,
//! where face, rail and edges are planes or cylinders with lines and circles: two lines, a line
//! and a circle, two circles, each solved in 3D. A meeting is a crossing where the rail leaves
//! the face: across an edge, where it heads against the edge's binormal into the face; through
//! a vertex, where it heads out of the face's corner there. Seams are passed. Its `bound` is
//! `0.0`.
//!
//! Deviations: not upstream. [`first_crossing`] refuses other face, rail and edge kinds
//! ([`SolidError::Unsupported`]). No recursion.

use crate::blend::fillet_section::interval::Ivl;
use crate::curve::curve::{Curve, CurveKind};
use crate::error::{Result, SolidError};
use crate::geom::interval_vector::{cross as cross_ivl, dot as dot_ivl, norm as norm_ivl};
use crate::kernel::Kernel;
use crate::mass::integrator::properties::region_material;
use crate::math::det;
use crate::math::{Point3, Vec3};
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::nurbs::math::UNIT;
use crate::query::face::p1::point_on_face;
use crate::query::faces_continue::{faces_continue, Continues};
use crate::query::tangent_edge::face_use_normal;
use crate::surface::implicit::AnalyticSupport;
use crate::topology::edgeuse::p1 as eu1;
use crate::topology::edgeuse::p3::{evaluate_binormal, BinormalOptions};
use crate::topology::face::p2 as face2;
use crate::topology::{edge, vertex, Brep, EdgeId, EdgeuseId, FaceId, RegionId, VertexId};

const OP_AT: &str = "query::border::border_at";
const OP_CROSSING: &str = "query::border::first_crossing";
const OP_OF: &str = "query::border::borders_of";

/// What the closed form covers.
const NOT_CLOSED_FORM: &str =
    "border walker: closed form only for a plane or cylinder face with line and circle rails and edges";

/// A dot product of two unit vectors within its rounding of zero: the rail runs along the
/// border there and does not cross it.
const ALONG: f64 = 16.0 * UNIT;

/// What a face's boundary is to a rolling ball's foot that reaches it, at one place on the
/// edge. Typed from the body, at the place, never from a whole-edge sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Border {
    /// The edge is a seam of the face's own closed surface: the face is on both sides. Not a
    /// boundary of the support. Crossing it is never an event.
    Seam {
        /// The seam edge.
        edge: EdgeId,
    },
    /// The face beyond continues this one G1 at this place (within the body's tangency
    /// tolerance). `same_surface` is true when `query::faces_continue` proves both
    /// faces lie on one surface with the same outward side: then the border has no geometric
    /// content at all (a split), and the canonical plan drops it.
    Smooth {
        /// The edge between the faces.
        edge: EdgeId,
        /// The face beyond the edge.
        beyond: FaceId,
        /// Both faces lie on one surface with the same outward side.
        same_surface: bool,
    },
    /// A sharp edge the material falls away from at this place (a rim, a cliff).
    Convex {
        /// The sharp edge.
        edge: EdgeId,
        /// The face beyond the edge.
        beyond: FaceId,
    },
    /// A sharp edge a wall rises from at this place.
    Concave {
        /// The sharp edge.
        edge: EdgeId,
        /// The face beyond the edge (the wall).
        beyond: FaceId,
    },
    /// A lamina edge: nothing beyond (an open sheet's boundary).
    Open {
        /// The lamina edge.
        edge: EdgeId,
    },
}

impl Border {
    /// The edge of the border.
    #[must_use]
    pub const fn edge(self) -> EdgeId {
        match self {
            Self::Seam { edge }
            | Self::Smooth { edge, .. }
            | Self::Convex { edge, .. }
            | Self::Concave { edge, .. }
            | Self::Open { edge } => edge,
        }
    }

    /// The face beyond, where there is one. `Seam` and `Open` give `None`.
    #[must_use]
    pub const fn beyond(self) -> Option<FaceId> {
        match self {
            Self::Smooth { beyond, .. }
            | Self::Convex { beyond, .. }
            | Self::Concave { beyond, .. } => Some(beyond),
            Self::Seam { .. } | Self::Open { .. } => None,
        }
    }

    /// True for `Seam` and for `Smooth { same_surface: true, .. }`: a representation border.
    #[must_use]
    pub const fn is_representation_only(self) -> bool {
        matches!(
            self,
            Self::Seam { .. }
                | Self::Smooth {
                    same_surface: true,
                    ..
                }
        )
    }
}

/// Where a curve on a face first reaches that face's trimmed boundary.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossing {
    /// The border reached, typed at the crossing.
    pub border: Border,
    /// The crossing point.
    pub at: Point3,
    /// The curve's parameter there.
    pub curve_t: f64,
    /// The edge's parameter there.
    pub edge_t: f64,
    /// A bound on the distance between the true crossing and `at` (`0.0` in closed form).
    pub bound: f64,
}

/// The border `edge` is to `face` at the edge's parameter `edge_t`.
///
/// `b` is `&mut` only because the tangency and seam queries it calls
/// (`topology::edge::is_tangent_edge`, `topology::edge::is_seam`) make UV trim curves on
/// demand. It changes no topology and no geometry.
///
/// The faces are smooth there when their use normals are within the kernel's angle tolerance
/// (`Tolerances::ang_tol_deg`) of each other; else the edge is convex or concave there, read
/// on the side of the material (on a sheet, below its upward side).
///
/// # Errors
/// `edge` does not bound `face`; `edge_t` is not in the edge's interval; the edge is
/// non-manifold, or has the face on both sides without being a seam of its surface; the
/// faces' normals are not proved non-zero there, or fold back on each other; a query fails.
pub fn border_at(
    k: &Kernel,
    b: &mut Brep,
    face: FaceId,
    edge: EdgeId,
    edge_t: f64,
) -> Result<Border> {
    if edge::edgeuse_of_face(b, edge, Some(face))?.is_none() {
        return Err(SolidError::invalid_input(
            OP_AT,
            "the edge does not bound the face",
        ));
    }
    let interval = edge::interval(b, edge)?;
    if !(edge_t >= interval.min() && edge_t <= interval.max()) {
        return Err(SolidError::invalid_input(OP_AT, "a parameter off the edge"));
    }
    if eu1::edge_is_lamina(b, edge)? {
        return Ok(Border::Open { edge });
    }
    let mut beyond = None;
    for f in edge::faces(b, edge, None)? {
        if f == face {
            continue;
        }
        if beyond.is_some() {
            return Err(SolidError::invalid_input(OP_AT, "a non-manifold edge"));
        }
        beyond = Some(f);
    }
    let Some(beyond) = beyond else {
        if edge::is_seam_of_surface(k, b, edge, face)? {
            return Ok(Border::Seam { edge });
        }
        return Err(SolidError::invalid_input(
            OP_AT,
            "the face is on both sides of an edge that is no seam of its surface",
        ));
    };
    Ok(match parting(k, b, face, beyond, edge, edge_t)? {
        Parting::Smooth => Border::Smooth {
            edge,
            beyond,
            same_surface: faces_continue(b, face, beyond, edge)? == Continues::Proved,
        },
        Parting::Convex => Border::Convex { edge, beyond },
        Parting::Concave => Border::Concave { edge, beyond },
    })
}

/// How two faces meet at a place on their edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Parting {
    Smooth,
    Convex,
    Concave,
}

/// How `face` and `beyond` meet across `edge` at its parameter `t`: their use normals on the
/// material's side (on a sheet, below its upward side), enclosed, read as
/// [`crate::query::edge_turn::convex_at`] reads them at a vertex.
fn parting(
    k: &Kernel,
    b: &mut Brep,
    face: FaceId,
    beyond: FaceId,
    edge: EdgeId,
    t: f64,
) -> Result<Parting> {
    let smooth = k.tolerances.ang_tol_rad();
    if !(smooth > 0.0 && smooth < std::f64::consts::FRAC_PI_2) {
        return Err(SolidError::invalid_input(
            OP_AT,
            "a kernel angle tolerance not in (0, 90) degrees",
        ));
    }
    let inner = inner_use(b, face)?;
    let mut eu0 = None;
    for eu in edge::edgeuses(b, edge, None, None)? {
        if eu1::faceuse(b, eu)? == Some(inner) {
            eu0 = Some(eu);
            break;
        }
    }
    let eu0 = eu0.ok_or(SolidError::invalid_input(
        OP_AT,
        "the face's inner use has no use of the edge",
    ))?;
    let eu_r = eu1::radial(b, eu0)?.ok_or(SolidError::invalid_input(
        OP_AT,
        "an edge use without radial partner",
    ))?;
    if eu1::face(b, eu_r)? != Some(beyond) {
        return Err(SolidError::invalid_input(
            OP_AT,
            "the radial partner is not on the face beyond",
        ));
    }
    let (Some(na), Some(nc)) = (
        face_use_normal(k, b, eu0, t)?,
        face_use_normal(k, b, eu_r, t)?,
    ) else {
        return Err(SolidError::invalid_input(
            OP_AT,
            "a face normal not proved non-zero at the place",
        ));
    };
    // within the angle of each other: smooth. They part by more only where a dot product of
    // at most 0 or |na x nc| > tan(smooth) (na . nc) is proved (as convex_at)
    let (c, d) = (norm_ivl(cross_ivl(na, nc)), dot_ivl(na, nc));
    if !(d.hi <= 0.0 || c.lo > det::tan(smooth) * (1.0 + 8.0 * UNIT) * d.hi) {
        return Ok(Parting::Smooth);
    }
    // the direction from the edge into the face beyond, square to it, against the first
    // face's normal (into the material)
    let second = evaluate_binormal(k, b, eu_r, t, false, &BinormalOptions::default())?;
    let tangent = [second.tangent.x, second.tangent.y, second.tangent.z].map(Ivl::from);
    let mut into = cross_ivl(nc, tangent);
    let along = into[0].mid() * second.binormal.x
        + into[1].mid() * second.binormal.y
        + into[2].mid() * second.binormal.z;
    if along < 0.0 {
        into = into.map(|x| Ivl::from(0.0) - x);
    }
    let side = dot_ivl(into, na);
    if side.lo > 0.0 {
        Ok(Parting::Convex)
    } else if side.hi < 0.0 {
        Ok(Parting::Concave)
    } else {
        Err(SolidError::invalid_input(
            OP_AT,
            "the faces fold back on each other at the place",
        ))
    }
}

/// Face `f`'s use on its material's side: the mate of the use that faces out (the use on the
/// void side where material is on one side only; a sheet's primary, upward, use).
fn inner_use(b: &Brep, f: FaceId) -> Result<crate::topology::FaceuseId> {
    let (Some(x), Some(y)) = face2::faceuses(b, f)? else {
        return Err(SolidError::invalid_input(
            OP_AT,
            "a face without its two uses",
        ));
    };
    let material = |r: Option<RegionId>| match r {
        Some(r) => region_material(b, r),
        None => Ok(false),
    };
    let [rx, ry] = face2::face_side_regions(b, f)?;
    match (material(rx)?, material(ry)?) {
        (true, false) => Ok(x),
        (false, _) => Ok(y),
        (true, true) => Err(SolidError::invalid_input(
            OP_AT,
            "material on both sides of the face",
        )),
    }
}

/// The first place `rail`, a 3D curve lying on `face`'s surface, leaves the trimmed face as
/// its parameter grows from `range[0]` to `range[1]`: solved on the face as it is, with no
/// surface extension. `Ok(None)`: it stays inside over the whole range. A `Seam` is passed
/// through and never returned.
///
/// Both ends count: a rail that leaves at `range[0]`, or reaches the boundary at `range[1]`
/// heading out, gives that crossing. A rail that runs along a border, or touches one and
/// stays inside, does not cross it.
///
/// # Errors
/// `rail` does not start inside `face` (within the body's tolerance) or does not lie on its
/// surface; the range is not finite and increasing; the rail passes a vertex where the face
/// meets itself; [`SolidError::Unsupported`] for a face that is not a plane or cylinder, a
/// rail or a crossed edge that is not a line or circle.
pub fn first_crossing(
    k: &Kernel,
    b: &mut Brep,
    face: FaceId,
    rail: &Curve,
    range: [f64; 2],
) -> Result<Option<Crossing>> {
    let [r0, r1] = range;
    if !(r0.is_finite() && r1.is_finite() && r0 <= r1) {
        return Err(SolidError::invalid_input(
            OP_CROSSING,
            "a range that is not finite and increasing",
        ));
    }
    let tol = b.tolerance().max(face2::tolerance(b, face)?);
    let support = face2::surface(b, face)?
        .and_then(AnalyticSupport::of)
        .ok_or(SolidError::Unsupported {
            operation: OP_CROSSING,
            reason: NOT_CLOSED_FORM,
        })?;
    let rail_form = form_of(rail).ok_or(SolidError::Unsupported {
        operation: OP_CROSSING,
        reason: NOT_CLOSED_FORM,
    })?;
    if !lies_on(rail_form, support, tol)? {
        return Err(SolidError::invalid_input(
            OP_CROSSING,
            "the rail does not lie on the face's surface",
        ));
    }
    let start = rail.evaluate_point(k, r0)?;
    let end = rail.evaluate_point(k, r1)?;
    if point_on_face(k, b, face, start, tol)?.is_none() {
        return Err(SolidError::invalid_input(
            OP_CROSSING,
            "the rail does not start inside the face",
        ));
    }

    let mut hits = Vec::new();
    for e in borders_of(b, face)? {
        if face_on_both_sides(b, face, e)? {
            continue;
        }
        let curve = edge::curve(b, e)?.ok_or(SolidError::invalid_input(
            OP_CROSSING,
            "an edge without curve",
        ))?;
        let form = form_of(curve).ok_or(SolidError::Unsupported {
            operation: OP_CROSSING,
            reason: NOT_CLOSED_FORM,
        })?;
        let interval = edge::interval(b, e)?;
        let closed = edge::is_closed(b, e)?;
        let ends = edge_end_points(b, e)?;
        for at in meet(rail_form, form, tol) {
            let t = if at.distance(start) <= tol {
                r0
            } else if at.distance(end) <= tol {
                r1
            } else {
                let t = parameter_of(k, rail, at)?;
                if !(t > r0 && t < r1) {
                    continue;
                }
                t
            };
            let s = if let Some((_, s)) = ends.iter().find(|(p, _)| at.distance(*p) <= tol) {
                *s
            } else {
                let s = parameter_of(k, curve, at)?;
                if closed {
                    // a closed edge's curve may give the point a period away from its interval
                    let (lo, hi) = (interval.min(), interval.max());
                    let period = hi - lo;
                    let s = if period > 0.0 {
                        s - period * ((s - lo) / period).floor()
                    } else {
                        s
                    };
                    s.max(lo).min(hi)
                } else if s >= interval.min() && s <= interval.max() {
                    s
                } else {
                    continue;
                }
            };
            hits.push(Hit { t, at, edge: e, s });
        }
    }
    hits.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.edge.cmp(&b.edge)));

    let mut i = 0;
    while let Some(first) = hits.get(i).copied() {
        let mut j = i + 1;
        while hits.get(j).is_some_and(|h| h.at.distance(first.at) <= tol) {
            j += 1;
        }
        if let Some((e, s)) =
            leaves_at(k, b, face, rail, first, hits.get(i..j).unwrap_or(&[]), tol)?
        {
            return Ok(Some(Crossing {
                border: border_at(k, b, face, e, s)?,
                at: first.at,
                curve_t: first.t,
                edge_t: s,
                bound: 0.0,
            }));
        }
        i = j;
    }
    Ok(None)
}

/// A place where the rail meets a border's curve.
#[derive(Debug, Clone, Copy)]
struct Hit {
    /// The rail's parameter.
    t: f64,
    /// The point.
    at: Point3,
    /// The border's edge.
    edge: EdgeId,
    /// The edge's parameter.
    s: f64,
}

/// Where the rail leaves `face` at the hits `group` (one place, `first` the earliest): the
/// border's edge and its parameter, or `None` where it stays inside (it enters, runs along a
/// border, or passes a smooth vertex of a closed edge).
fn leaves_at(
    k: &Kernel,
    b: &mut Brep,
    face: FaceId,
    rail: &Curve,
    first: Hit,
    group: &[Hit],
    tol: f64,
) -> Result<Option<(EdgeId, f64)>> {
    let heading = unit(rail_tangent(k, rail, first.t)?)?;
    // the vertex the place is at, if any (a closed edge's vertex is passed smoothly unless
    // another border of the face arrives there)
    let mut at_vertex = None;
    for h in group {
        for (v, p) in edge_vertex_points(b, h.edge)? {
            if p.distance(first.at) <= tol {
                at_vertex = Some(v);
            }
        }
    }
    if let Some(v) = at_vertex {
        let (arriving, leaving) = corner_uses(b, face, v)?;
        if let ([a], [l]) = (arriving.as_slice(), leaving.as_slice()) {
            let (ea, el) = (use_edge(b, *a)?, use_edge(b, *l)?);
            if ea != el {
                return corner_exit(k, b, *a, *l, heading);
            }
        } else {
            return Err(SolidError::invalid_input(
                OP_CROSSING,
                "the rail passes a vertex where the face meets itself",
            ));
        }
    }
    let mut out = None;
    for h in group {
        let eu = edge::edgeuse_of_face(b, h.edge, Some(face))?.ok_or(SolidError::invalid_input(
            OP_CROSSING,
            "a border without a use on the face",
        ))?;
        let into = binormal(k, b, eu, h.s)?;
        let d = heading.dot(into);
        if d < -ALONG && out.is_none_or(|(_, _, o)| d < o) {
            out = Some((h.edge, h.s, d));
        }
    }
    Ok(out.map(|(e, s, _)| (e, s)))
}

/// Whether the rail heading `heading` leaves the face at the corner between the use `a`
/// arriving at it and the use `l` leaving it, and across which edge: the one whose side the
/// rail heads out of the more steeply.
fn corner_exit(
    k: &Kernel,
    b: &mut Brep,
    a: EdgeuseId,
    l: EdgeuseId,
    heading: Vec3,
) -> Result<Option<(EdgeId, f64)>> {
    let (ea, el) = (use_edge(b, a)?, use_edge(b, l)?);
    let (sa, sl) = (
        use_end_parameter(b, a, false)?,
        use_end_parameter(b, l, true)?,
    );
    let into_a = binormal(k, b, a, sa)?;
    let leave = evaluate_binormal(k, b, l, sl, false, &BinormalOptions::default())?;
    let into_l = unit(leave.binormal)?;
    let along_l = unit(leave.tangent)?;
    let (da, dl) = (heading.dot(into_a), heading.dot(into_l));
    // a corner of less than a half turn keeps the rail only on both edges' inner sides; one of
    // more, on either's
    let convex_corner = along_l.dot(into_a) > 0.0;
    let inside = if convex_corner {
        da >= -ALONG && dl >= -ALONG
    } else {
        da >= -ALONG || dl >= -ALONG
    };
    if inside {
        return Ok(None);
    }
    Ok(Some(if da < dl || (da == dl && ea <= el) {
        (ea, sa)
    } else {
        (el, sl)
    }))
}

/// The unit binormal of `eu` at its edge's parameter `s`: from the edge into the face.
fn binormal(k: &Kernel, b: &mut Brep, eu: EdgeuseId, s: f64) -> Result<Vec3> {
    unit(evaluate_binormal(k, b, eu, s, false, &BinormalOptions::default())?.binormal)
}

/// The rail's derivative at `t`.
fn rail_tangent(k: &Kernel, rail: &Curve, t: f64) -> Result<Vec3> {
    rail.evaluate(k, t, 1, false, false)?
        .get(1)
        .copied()
        .ok_or(SolidError::invalid_input(
            OP_CROSSING,
            "a rail evaluation without its derivative",
        ))
}

/// `v` made unit.
fn unit(v: Vec3) -> Result<Vec3> {
    v.unitize()
        .map_err(|_| SolidError::invalid_input(OP_CROSSING, "a zero-length direction"))
}

/// The uses of `face`'s primary use's loops arriving at `v` and leaving it, seams left out.
fn corner_uses(b: &Brep, face: FaceId, v: VertexId) -> Result<(Vec<EdgeuseId>, Vec<EdgeuseId>)> {
    let (mut arriving, mut leaving) = (Vec::new(), Vec::new());
    for eu in primary_uses(b, face)? {
        let e = use_edge(b, eu)?;
        if face_on_both_sides(b, face, e)? {
            continue;
        }
        let (start, end) = use_vertices(b, eu)?;
        if end == Some(v) {
            arriving.push(eu);
        }
        if start == Some(v) {
            leaving.push(eu);
        }
    }
    Ok((arriving, leaving))
}

/// The edge uses of `face`'s primary use, loop by loop, in loop order.
fn primary_uses(b: &Brep, face: FaceId) -> Result<Vec<EdgeuseId>> {
    let Some(fu) = b.face(face)?.faceuse else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for lu in eu1::faceuse_loopuses(b, fu, false, None)? {
        out.extend(eu1::loopuse_edgeuses(b, lu)?);
    }
    Ok(out)
}

/// The edge of an edge use.
fn use_edge(b: &Brep, eu: EdgeuseId) -> Result<EdgeId> {
    eu1::edge(b, eu)?.ok_or(SolidError::invalid_input(
        OP_CROSSING,
        "an edge use without edge",
    ))
}

/// The start and end vertices of an edge use, the way it runs.
fn use_vertices(b: &Brep, eu: EdgeuseId) -> Result<(Option<VertexId>, Option<VertexId>)> {
    let e = use_edge(b, eu)?;
    let (s, t) = (edge::start_vertex(b, e)?, edge::end_vertex(b, e)?);
    Ok(if eu1::orientation(b, eu)? == OrientType::Opposite {
        (t, s)
    } else {
        (s, t)
    })
}

/// The edge parameter of an edge use's start (`start`) or end, the way it runs.
fn use_end_parameter(b: &Brep, eu: EdgeuseId, start: bool) -> Result<f64> {
    let ivl = edge::interval(b, use_edge(b, eu)?)?;
    let same = eu1::orientation(b, eu)? != OrientType::Opposite;
    Ok(if start == same { ivl.min() } else { ivl.max() })
}

/// An edge's vertices with their points.
fn edge_vertex_points(b: &Brep, e: EdgeId) -> Result<Vec<(VertexId, Point3)>> {
    let mut out = Vec::new();
    for v in [edge::start_vertex(b, e)?, edge::end_vertex(b, e)?]
        .into_iter()
        .flatten()
    {
        out.push((v, vertex::point(b, v)?));
    }
    Ok(out)
}

/// An edge's end points with their parameters.
fn edge_end_points(b: &Brep, e: EdgeId) -> Result<Vec<(Point3, f64)>> {
    let ivl = edge::interval(b, e)?;
    let mut out = Vec::new();
    if let Some(v) = edge::start_vertex(b, e)? {
        out.push((vertex::point(b, v)?, ivl.min()));
    }
    if let Some(v) = edge::end_vertex(b, e)? {
        out.push((vertex::point(b, v)?, ivl.max()));
    }
    Ok(out)
}

/// Whether `face` is on both sides of `e` (a seam, or a slit): no border of its support.
fn face_on_both_sides(b: &Brep, face: FaceId, e: EdgeId) -> Result<bool> {
    Ok(!eu1::edge_is_lamina(b, e)? && edge::faces(b, e, None)? == [face])
}

/// The curve's parameter at a point on it: its STEP inversion, in its own parameters.
fn parameter_of(k: &Kernel, curve: &Curve, at: Point3) -> Result<f64> {
    let step = curve.step_inversion(k, at)?;
    curve.convert_t_from_step_to_nurbs(k, step)
}

/// A line or circle, in 3D.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Form {
    /// The line through `p` along the unit `d`.
    Line { p: Point3, d: Vec3 },
    /// The circle about `c` in the plane of unit normal `n`, of radius `r`.
    Circle { c: Point3, n: Vec3, r: f64 },
}

/// A curve's closed form, where it is a line or a circle.
fn form_of(curve: &Curve) -> Option<Form> {
    match curve.kind() {
        CurveKind::Line(l) => {
            let c = l.canonical_unit();
            Some(Form::Line {
                p: c.point,
                d: c.vector,
            })
        }
        CurveKind::Ellipse(e) if e.is_circle() => Some(Form::Circle {
            c: e.position.origin(),
            n: e.position.z_axis(),
            r: e.radius_x.abs(),
        }),
        _ => None,
    }
}

/// Whether the line or circle lies on the plane or cylinder within `tol`; `Unsupported` for
/// another surface kind.
fn lies_on(form: Form, support: AnalyticSupport, tol: f64) -> Result<bool> {
    // a direction square to a unit vector within the tolerance over a unit length
    let square = |a: Vec3, b: Vec3| a.dot(b).abs() <= tol;
    let parallel = |a: Vec3, b: Vec3| a.cross(b).length() <= tol;
    Ok(match support {
        AnalyticSupport::Plane { placement, .. } => {
            let (o, n) = (placement.origin(), placement.z_axis());
            match form {
                Form::Line { p, d } => (p - o).dot(n).abs() <= tol && square(d, n),
                Form::Circle { c, n: m, .. } => (c - o).dot(n).abs() <= tol && parallel(m, n),
            }
        }
        AnalyticSupport::Cylinder { placement, radius } => {
            let (o, a) = (placement.origin(), placement.z_axis());
            let off_axis = |p: Point3| {
                let w = p - o;
                (w - a * w.dot(a)).length()
            };
            match form {
                Form::Line { p, d } => parallel(d, a) && (off_axis(p) - radius).abs() <= tol,
                Form::Circle { c, n, r } => {
                    parallel(n, a) && off_axis(c) <= tol && (r - radius).abs() <= tol
                }
            }
        }
        AnalyticSupport::Cone { .. }
        | AnalyticSupport::Sphere { .. }
        | AnalyticSupport::Torus { .. } => {
            return Err(SolidError::Unsupported {
                operation: OP_CROSSING,
                reason: NOT_CLOSED_FORM,
            })
        }
    })
}

/// Where two lines or circles cross, within `tol`: the points of the first. Curves that lie
/// on each other, or touch without crossing, give none.
fn meet(a: Form, b: Form, tol: f64) -> Vec<Point3> {
    match (a, b) {
        (Form::Line { p, d }, Form::Line { p: q, d: e }) => line_line(p, d, q, e, tol),
        (Form::Line { p, d }, Form::Circle { c, n, r }) => line_circle(p, d, c, n, r, tol),
        (Form::Circle { c, n, r }, Form::Line { p, d }) => {
            // the points of the circle: the line's points dropped onto it
            line_circle(p, d, c, n, r, tol)
                .into_iter()
                .map(|x| onto_circle(x, c, n, r))
                .collect()
        }
        (
            Form::Circle { c, n, r },
            Form::Circle {
                c: c2,
                n: n2,
                r: r2,
            },
        ) => circle_circle(c, n, r, c2, n2, r2, tol),
    }
}

/// The point of the circle nearest `x` (off its centre).
fn onto_circle(x: Point3, c: Point3, n: Vec3, r: f64) -> Point3 {
    let w = x - c;
    let w = w - n * w.dot(n);
    match w.unitize() {
        Ok(u) => c + u * r,
        Err(_) => x,
    }
}

/// Two lines' crossing: none for parallel lines (apart, or one line).
fn line_line(p: Point3, d: Vec3, q: Point3, e: Vec3, tol: f64) -> Vec<Point3> {
    let n = d.cross(e);
    let nn = n.length_squared();
    if nn == 0.0 {
        return Vec::new();
    }
    let w = q - p;
    let a = w.cross(e).dot(n) / nn;
    let s = w.cross(d).dot(n) / nn;
    let x = p + d * a;
    if x.distance(q + e * s) <= tol {
        vec![x]
    } else {
        Vec::new()
    }
}

/// A line's crossings with a circle: through its plane, the point there on the circle; in its
/// plane, the chord's ends (none where the line misses or touches it).
fn line_circle(p: Point3, d: Vec3, c: Point3, n: Vec3, r: f64, tol: f64) -> Vec<Point3> {
    let dn = d.dot(n);
    let h = (p - c).dot(n);
    // through the plane unless the line stays within the tolerance of it over the circle
    if dn.abs() * r > tol {
        let x = p - d * (h / dn);
        return if ((x - c).length() - r).abs() <= tol {
            vec![x]
        } else {
            Vec::new()
        };
    }
    if h.abs() > tol {
        return Vec::new();
    }
    // in the plane: the foot of the centre on the line, and the half chord about it
    let w = c - p;
    let foot = p + d * w.dot(d);
    let m = (c - foot).length();
    if m >= r - tol {
        return Vec::new();
    }
    let half = det::sqrt((r - m) * (r + m));
    vec![foot - d * half, foot + d * half]
}

/// Two circles' crossings: in one plane, the common chord's ends (none where they miss, touch
/// or are one circle); in planes that meet, the points of the planes' line on both circles.
fn circle_circle(
    c1: Point3,
    n1: Vec3,
    r1: f64,
    c2: Point3,
    n2: Vec3,
    r2: f64,
    tol: f64,
) -> Vec<Point3> {
    let axis = n1.cross(n2);
    let len = axis.length();
    if len <= tol {
        let h = (c2 - c1).dot(n1);
        if h.abs() > tol {
            return Vec::new();
        }
        let w = (c2 - c1) - n1 * h;
        let dd = w.length();
        if dd <= tol || dd >= r1 + r2 - tol || dd <= (r1 - r2).abs() + tol {
            return Vec::new();
        }
        let u = w * (1.0 / dd);
        let v = n1.cross(u);
        let a = (dd * dd + r1 * r1 - r2 * r2) / (2.0 * dd);
        let hgt = det::sqrt(((r1 - a) * (r1 + a)).max(0.0));
        let base = c1 + u * a;
        return vec![base - v * hgt, base + v * hgt];
    }
    // the line of the two planes: through the point of both nearest c1
    let dir = axis * (1.0 / len);
    let g = (c2 - c1).dot(n2);
    let along2 = n2 - n1 * n1.dot(n2);
    let k2 = along2.dot(n2);
    if k2.abs() <= tol {
        return Vec::new();
    }
    let p = c1 + along2 * (g / k2);
    line_circle(p, dir, c1, n1, r1, tol)
        .into_iter()
        .filter(|x| ((*x - c2).length() - r2).abs() <= tol && (*x - c2).dot(n2).abs() <= tol)
        .collect()
}

/// Every border of `face` (all loops), each edge once, in loop order. Seams included.
///
/// # Errors
/// Topology lookups.
pub fn borders_of(b: &Brep, face: FaceId) -> Result<Vec<EdgeId>> {
    let mut out = Vec::new();
    for eu in primary_uses(b, face)? {
        let e = eu1::edge(b, eu)?
            .ok_or(SolidError::invalid_input(OP_OF, "an edge use without edge"))?;
        if !out.contains(&e) {
            out.push(e);
        }
    }
    Ok(out)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;
    use crate::boolean::api_brep::boolean_union;
    use crate::nurbs::math::CPoint;
    use crate::nurbs::srf_basic::Surface as NurbSurface;
    use crate::primitive::api_curves::{create_analytic_circle, create_line_segment};
    use crate::primitive::api_primitives::{
        create_box, create_cylinder, create_plane, create_sphere,
    };
    use crate::query::api_queries::{get_edges, get_faces};
    use crate::surface::surface::p2::{Surface, SurfaceKind};
    use crate::topology::brep::p10::merge_curves_on_surface;
    use crate::topology::brep::p2::ArenaNotifyState;
    use crate::topology::brep::p4::stitch_faces;
    use crate::topology::brep::sheet::{face_on, sheet_on};
    use crate::EntityRef;

    fn e(i: u32) -> EdgeId {
        EdgeId::from_index(i)
    }

    fn f(i: u32) -> FaceId {
        FaceId::from_index(i)
    }

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    /// The one face of `b` through `at` (a point inside it, off its edges).
    fn face_at(k: &Kernel, b: &mut Brep, at: Point3) -> FaceId {
        let mut found = None;
        for g in get_faces(b).unwrap() {
            if point_on_face(k, b, g, at, 1e-7).unwrap().is_some() {
                assert!(found.is_none(), "two faces through {at:?}");
                found = Some(g);
            }
        }
        found.unwrap_or_else(|| panic!("no face through {at:?}"))
    }

    /// The edge of `b` through `at`, with its parameter there.
    fn edge_at(k: &Kernel, b: &Brep, at: Point3) -> (EdgeId, f64) {
        for g in get_edges(b).unwrap() {
            let c = edge::curve(b, g).unwrap().unwrap();
            let Ok(t) = parameter_of(k, c, at) else {
                continue;
            };
            let ivl = edge::interval(b, g).unwrap();
            let t = t.clamp(ivl.min(), ivl.max());
            if c.evaluate_point(k, t).unwrap().distance(at) <= 1e-9 {
                return (g, t);
            }
        }
        panic!("no edge through {at:?}")
    }

    /// The box `[0,0,0]`-`[40,30,20]` (the split suite's `Box`, `Corner3` and `TwoEdges`).
    fn suite_box(k: &mut Kernel) -> Brep {
        create_box(k, p(0.0, 0.0, 0.0), 40.0, 30.0, 20.0).unwrap()
    }

    /// The split suite's `CylRim`: radius 15, height 20, on the origin, along z.
    fn cyl_rim(k: &mut Kernel) -> Brep {
        create_cylinder(k, p(0.0, 0.0, 0.0), 15.0, 20.0).unwrap()
    }

    /// The split suite's `LBlock`: `[0,0,0]`-`[40,30,10]` with `[0,20,10]`-`[40,30,30]`.
    fn l_block(k: &mut Kernel) -> Brep {
        let a = create_box(k, p(0.0, 0.0, 0.0), 40.0, 30.0, 10.0).unwrap();
        let c = create_box(k, p(0.0, 20.0, 10.0), 40.0, 10.0, 20.0).unwrap();
        boolean_union(k, a, c).unwrap()
    }

    /// The split suite's `BossFoot`: `[0,0,0]`-`[60,60,10]` with a cylinder of radius 10,
    /// height 15 on `(30,30,10)`.
    fn boss_foot(k: &mut Kernel) -> Brep {
        let a = create_box(k, p(0.0, 0.0, 0.0), 60.0, 60.0, 10.0).unwrap();
        let c = create_cylinder(k, p(30.0, 30.0, 10.0), 10.0, 15.0).unwrap();
        boolean_union(k, a, c).unwrap()
    }

    /// The suite box with its top split along `y = 15` (one plane, two faces).
    fn split_box(k: &mut Kernel) -> Brep {
        let mut b = suite_box(k);
        let top = face_at(k, &mut b, p(20.0, 15.0, 20.0));
        let cut =
            Curve::from(create_line_segment(p(0.0, 15.0, 20.0), p(40.0, 15.0, 20.0)).unwrap());
        b.set_editing_enabled(true);
        let mut state = ArenaNotifyState::new(&b);
        let mut env = state.env(None);
        let curve_ref =
            |g: EdgeId, _: i64| crate::topology::loopuse::notify_ref(EntityRef::Edge(g));
        let (made, _) = merge_curves_on_surface(
            k,
            &mut b,
            &mut env,
            &curve_ref,
            top,
            1e-6,
            &[cut],
            None,
            false,
        )
        .unwrap();
        assert_eq!(made.len(), 1, "the top split in two");
        b.set_editing_enabled(false);
        b.refresh_cached_topology();
        b
    }

    /// A rail: the line segment from `a` to `z`, over its whole range.
    fn segment(a: Point3, z: Point3) -> (Curve, [f64; 2]) {
        let c = Curve::from(create_line_segment(a, z).unwrap());
        let r = c.natural_interval();
        (c, [r.min(), r.max()])
    }

    /// A rail: the whole circle of `radius` about `center` in its xy plane.
    fn circle(k: &Kernel, center: Point3, radius: f64) -> (Curve, [f64; 2]) {
        let c = Curve::from(create_analytic_circle(k, center, radius).unwrap());
        let r = c.natural_interval();
        (c, [r.min(), r.max()])
    }

    /// The crossing of `rail` on the face through `inside`, which must be at `at`, the exact
    /// point, in closed form, its parameters on the rail and the edge naming it.
    fn crossing(
        k: &Kernel,
        b: &mut Brep,
        inside: Point3,
        rail: &(Curve, [f64; 2]),
        at: Point3,
    ) -> Crossing {
        let face = face_at(k, b, inside);
        let c = first_crossing(k, b, face, &rail.0, rail.1)
            .unwrap()
            .unwrap_or_else(|| panic!("no crossing towards {at:?}"));
        assert!(c.at.distance(at) <= 1e-12, "{c:?}: not at {at:?}");
        assert_eq!(c.bound, 0.0, "{c:?}");
        assert!(
            rail.0.evaluate_point(k, c.curve_t).unwrap().distance(at) <= 1e-9,
            "{c:?}"
        );
        let e = c.border.edge();
        let on_edge = edge::curve(b, e)
            .unwrap()
            .unwrap()
            .evaluate_point(k, c.edge_t)
            .unwrap();
        assert!(on_edge.distance(at) <= 1e-9, "{c:?}: edge at {on_edge:?}");
        c
    }

    /// Each variant's edge and face beyond, and which are representation borders.
    #[test]
    fn a_border_names_its_edge_and_face_beyond() {
        let cases = [
            (Border::Seam { edge: e(1) }, None, true),
            (
                Border::Smooth {
                    edge: e(1),
                    beyond: f(2),
                    same_surface: true,
                },
                Some(f(2)),
                true,
            ),
            (
                Border::Smooth {
                    edge: e(1),
                    beyond: f(2),
                    same_surface: false,
                },
                Some(f(2)),
                false,
            ),
            (
                Border::Convex {
                    edge: e(1),
                    beyond: f(2),
                },
                Some(f(2)),
                false,
            ),
            (
                Border::Concave {
                    edge: e(1),
                    beyond: f(2),
                },
                Some(f(2)),
                false,
            ),
            (Border::Open { edge: e(1) }, None, false),
        ];
        for (border, beyond, representation) in cases {
            assert_eq!(border.edge(), e(1), "{border:?}");
            assert_eq!(border.beyond(), beyond, "{border:?}");
            assert_eq!(
                border.is_representation_only(),
                representation,
                "{border:?}"
            );
        }
    }

    /// A box's edges are convex from both faces.
    #[test]
    fn a_box_edge_is_convex() {
        let mut k = Kernel::default();
        let mut b = suite_box(&mut k);
        let top = face_at(&k, &mut b, p(20.0, 15.0, 20.0));
        let front = face_at(&k, &mut b, p(20.0, 0.0, 10.0));
        let (g, t) = edge_at(&k, &b, p(20.0, 0.0, 20.0));
        assert_eq!(
            border_at(&k, &mut b, top, g, t).unwrap(),
            Border::Convex {
                edge: g,
                beyond: front
            }
        );
        assert_eq!(
            border_at(&k, &mut b, front, g, t).unwrap(),
            Border::Convex {
                edge: g,
                beyond: top
            }
        );
    }

    /// The L block's inner edge is concave from the floor and from the wall; its outer edges
    /// convex.
    #[test]
    fn an_l_block_s_inner_edge_is_concave() {
        let mut k = Kernel::default();
        let mut b = l_block(&mut k);
        let floor = face_at(&k, &mut b, p(20.0, 10.0, 10.0));
        let wall = face_at(&k, &mut b, p(20.0, 20.0, 20.0));
        let front = face_at(&k, &mut b, p(20.0, 0.0, 5.0));
        let (g, t) = edge_at(&k, &b, p(20.0, 20.0, 10.0));
        assert_eq!(
            border_at(&k, &mut b, floor, g, t).unwrap(),
            Border::Concave {
                edge: g,
                beyond: wall
            }
        );
        assert_eq!(
            border_at(&k, &mut b, wall, g, t).unwrap(),
            Border::Concave {
                edge: g,
                beyond: floor
            }
        );
        let (g, t) = edge_at(&k, &b, p(20.0, 0.0, 10.0));
        assert_eq!(
            border_at(&k, &mut b, floor, g, t).unwrap(),
            Border::Convex {
                edge: g,
                beyond: front
            }
        );
    }

    /// A cylinder's side meets itself across its seam: a `Seam`, at every place; its rim is
    /// convex. The side's borders are its two circles and the seam, each once.
    #[test]
    fn a_cylinder_s_seam_is_a_seam() {
        let mut k = Kernel::default();
        let mut b = cyl_rim(&mut k);
        let (s1, c1) = det::sin_cos(1.0);
        let side = face_at(&k, &mut b, p(15.0 * c1, 15.0 * s1, 10.0));
        let top = face_at(&k, &mut b, p(0.0, 0.0, 20.0));
        let borders = borders_of(&b, side).unwrap();
        assert_eq!(borders.len(), 3, "{borders:?}");
        let seams: Vec<EdgeId> = borders
            .iter()
            .copied()
            .filter(|&g| edge::faces(&b, g, None).unwrap() == [side])
            .collect();
        assert_eq!(seams.len(), 1, "{borders:?}");
        let seam = seams[0];
        let ivl = edge::interval(&b, seam).unwrap();
        for t in [ivl.min(), ivl.mid(), ivl.max()] {
            assert_eq!(
                border_at(&k, &mut b, side, seam, t).unwrap(),
                Border::Seam { edge: seam }
            );
        }
        let (g, t) = edge_at(&k, &b, p(15.0 * c1, 15.0 * s1, 20.0));
        assert_eq!(
            border_at(&k, &mut b, side, g, t).unwrap(),
            Border::Convex {
                edge: g,
                beyond: top
            }
        );
        assert_eq!(
            border_at(&k, &mut b, top, g, t).unwrap(),
            Border::Convex {
                edge: g,
                beyond: side
            }
        );
    }

    /// A face split in two on one plane: `Smooth`, on one surface, from either half; a rail
    /// across the split reaches it at the split line.
    #[test]
    fn a_split_face_is_smooth_on_one_surface() {
        let mut k = Kernel::default();
        let mut b = split_box(&mut k);
        let near = face_at(&k, &mut b, p(20.0, 5.0, 20.0));
        let far = face_at(&k, &mut b, p(20.0, 25.0, 20.0));
        let (g, t) = edge_at(&k, &b, p(20.0, 15.0, 20.0));
        let smooth = |beyond| Border::Smooth {
            edge: g,
            beyond,
            same_surface: true,
        };
        assert_eq!(border_at(&k, &mut b, near, g, t).unwrap(), smooth(far));
        assert_eq!(border_at(&k, &mut b, far, g, t).unwrap(), smooth(near));
        let rail = segment(p(20.0, 5.0, 20.0), p(20.0, 25.0, 20.0));
        let c = crossing(&k, &mut b, p(20.0, 5.0, 20.0), &rail, p(20.0, 15.0, 20.0));
        assert_eq!(c.border, smooth(far));
        assert!(c.border.is_representation_only());
    }

    /// An open sheet's boundary is `Open`, with no face beyond.
    #[test]
    fn an_open_sheet_s_boundary_is_open() {
        let mut k = Kernel::default();
        let mut b = create_plane(&mut k, p(0.0, 0.0, 0.0), 10.0, 10.0).unwrap();
        let face = face_at(&k, &mut b, p(5.0, 5.0, 0.0));
        let (g, t) = edge_at(&k, &b, p(5.0, 0.0, 0.0));
        assert_eq!(
            border_at(&k, &mut b, face, g, t).unwrap(),
            Border::Open { edge: g }
        );
        let rail = segment(p(5.0, 5.0, 0.0), p(5.0, -5.0, 0.0));
        let c = crossing(&k, &mut b, p(5.0, 5.0, 0.0), &rail, p(5.0, 0.0, 0.0));
        assert_eq!(c.border, Border::Open { edge: g });
    }

    /// A bilinear patch of `z = 1 + c x y` over `x` in `[-1, 1]` and `y` in `[y0, y1]`
    /// (`c = 0`: flat at `z = 1`).
    fn bilinear(c: f64, y0: f64, y1: f64) -> Surface {
        let grid = [-1.0, 1.0]
            .iter()
            .map(|&x| {
                [y0, y1]
                    .iter()
                    .map(|&y| CPoint::from_point(Vec3::new(x, y, 1.0 + c * x * y)))
                    .collect()
            })
            .collect();
        let nurb = NurbSurface::new(
            grid,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::new(SurfaceKind::BSpline(
            crate::nurbs::b_spline_surface::BSplineSurface::from_nurb(nurb, false),
        ))
    }

    /// An edge whose convexity changes along it: a sheet of a flat face (`y <= 0`) and a twisted
    /// one (`z = 1 + x y`, `y >= 0`) on the line `y = 0, z = 1`. The twisted face rises from the
    /// edge where `x > 0` (a valley seen from the sheet's upward side: concave), falls where
    /// `x < 0` (a ridge: convex), and leaves it tangent to the flat face at `x = 0` (smooth, on
    /// two surfaces).
    #[test]
    fn convexity_is_read_at_the_place() {
        let mut k = Kernel::default();
        let (mut b, flat) = sheet_on(&mut k, bilinear(0.0, -1.0, 0.0), 1e-6).unwrap();
        let twisted_surface = bilinear(1.0, 0.0, 1.0);
        let domain = twisted_surface.natural_uv_domain_with_nurb(&k).unwrap();
        let twisted = face_on(&mut k, &mut b, twisted_surface, &domain).unwrap();
        stitch_faces(&mut k, &mut b, 1e-6, None, false).unwrap();
        b.refresh_cached_topology();
        let shared: Vec<EdgeId> = borders_of(&b, flat)
            .unwrap()
            .into_iter()
            .filter(|&g| edge::faces(&b, g, None).unwrap().contains(&twisted))
            .collect();
        assert_eq!(shared.len(), 1, "one edge shared");
        let g = shared[0];
        let ivl = edge::interval(&b, g).unwrap();
        let curve = edge::curve(&b, g).unwrap().unwrap().clone();
        let mut seen = Vec::new();
        for frac in [0.25, 0.5, 0.75] {
            let t = ivl.min() + frac * (ivl.max() - ivl.min());
            let x = curve.evaluate_point(&k, t).unwrap().x;
            let border = border_at(&k, &mut b, flat, g, t).unwrap();
            let expected = if x < -0.25 {
                Border::Convex {
                    edge: g,
                    beyond: twisted,
                }
            } else if x > 0.25 {
                Border::Concave {
                    edge: g,
                    beyond: twisted,
                }
            } else {
                Border::Smooth {
                    edge: g,
                    beyond: twisted,
                    same_surface: false,
                }
            };
            assert_eq!(border, expected, "at x = {x}");
            seen.push(border);
        }
        assert!(seen.iter().any(|s| matches!(s, Border::Convex { .. })));
        assert!(seen.iter().any(|s| matches!(s, Border::Concave { .. })));
    }

    /// `Box`: a rail along the top reaches the right rim, convex, at the exact point.
    #[test]
    fn first_crossing_on_the_box() {
        let mut k = Kernel::default();
        let mut b = suite_box(&mut k);
        let right = face_at(&k, &mut b, p(40.0, 15.0, 10.0));
        let rail = segment(p(10.0, 4.0, 20.0), p(50.0, 4.0, 20.0));
        let c = crossing(&k, &mut b, p(20.0, 15.0, 20.0), &rail, p(40.0, 4.0, 20.0));
        assert!(
            matches!(c.border, Border::Convex { beyond, .. } if beyond == right),
            "{c:?}"
        );
        // a rail that stays on the top
        let top = face_at(&k, &mut b, p(20.0, 15.0, 20.0));
        let (inside, range) = segment(p(10.0, 4.0, 20.0), p(30.0, 4.0, 20.0));
        assert_eq!(
            first_crossing(&k, &mut b, top, &inside, range).unwrap(),
            None
        );
    }

    /// `CylRim`: a rail across the top reaches the rim; a ruling up the side reaches it from
    /// below; a circle round the side passes its seam and stays on the side.
    #[test]
    fn first_crossing_on_the_cylinder_passes_its_seam() {
        let mut k = Kernel::default();
        let mut b = cyl_rim(&mut k);
        let (s1, c1) = det::sin_cos(1.0);
        let side = face_at(&k, &mut b, p(15.0 * c1, 15.0 * s1, 10.0));
        let top = face_at(&k, &mut b, p(0.0, 0.0, 20.0));
        let rail = segment(p(0.0, 0.0, 20.0), p(0.0, 20.0, 20.0));
        let c = crossing(&k, &mut b, p(0.0, 0.0, 20.0), &rail, p(0.0, 15.0, 20.0));
        assert!(
            matches!(c.border, Border::Convex { beyond, .. } if beyond == side),
            "{c:?}"
        );
        let rail = segment(p(15.0 * c1, 15.0 * s1, 5.0), p(15.0 * c1, 15.0 * s1, 30.0));
        let c = crossing(
            &k,
            &mut b,
            p(15.0 * c1, 15.0 * s1, 10.0),
            &rail,
            p(15.0 * c1, 15.0 * s1, 20.0),
        );
        assert!(
            matches!(c.border, Border::Convex { beyond, .. } if beyond == top),
            "{c:?}"
        );
        let (round, range) = circle(&k, p(0.0, 0.0, 17.0), 15.0);
        assert_eq!(
            first_crossing(&k, &mut b, side, &round, range).unwrap(),
            None
        );
    }

    /// `LBlock`: a rail across the floor reaches the wall's foot, concave.
    #[test]
    fn first_crossing_on_the_l_block() {
        let mut k = Kernel::default();
        let mut b = l_block(&mut k);
        let wall = face_at(&k, &mut b, p(20.0, 20.0, 20.0));
        let rail = segment(p(20.0, 5.0, 10.0), p(20.0, 25.0, 10.0));
        let c = crossing(&k, &mut b, p(20.0, 5.0, 10.0), &rail, p(20.0, 20.0, 10.0));
        assert!(
            matches!(c.border, Border::Concave { beyond, .. } if beyond == wall),
            "{c:?}"
        );
    }

    /// `BossFoot`: a rail across the plate reaches the boss's foot circle, concave; a ruling
    /// down the boss reaches the plate; a circle round the boss passes its seam.
    #[test]
    fn first_crossing_on_the_boss_foot() {
        let mut k = Kernel::default();
        let mut b = boss_foot(&mut k);
        let wall = face_at(&k, &mut b, p(30.0, 40.0, 20.0));
        let plate = face_at(&k, &mut b, p(10.0, 10.0, 10.0));
        let rail = segment(p(30.0, 5.0, 10.0), p(30.0, 35.0, 10.0));
        let c = crossing(&k, &mut b, p(30.0, 5.0, 10.0), &rail, p(30.0, 20.0, 10.0));
        assert!(
            matches!(c.border, Border::Concave { beyond, .. } if beyond == wall),
            "{c:?}"
        );
        let rail = segment(p(30.0, 40.0, 20.0), p(30.0, 40.0, 0.0));
        let c = crossing(&k, &mut b, p(30.0, 40.0, 20.0), &rail, p(30.0, 40.0, 10.0));
        assert!(
            matches!(c.border, Border::Concave { beyond, .. } if beyond == plate),
            "{c:?}"
        );
        let (round, range) = circle(&k, p(30.0, 30.0, 15.0), 10.0);
        assert_eq!(
            first_crossing(&k, &mut b, wall, &round, range).unwrap(),
            None
        );
    }

    /// `Corner3`: a rail across the top through the corner `(0,0,20)` leaves there, across the
    /// edge it heads out of the more steeply (the left one).
    #[test]
    fn first_crossing_through_the_corner() {
        let mut k = Kernel::default();
        let mut b = suite_box(&mut k);
        let left = face_at(&k, &mut b, p(0.0, 15.0, 10.0));
        let rail = segment(p(20.0, 15.0, 20.0), p(-20.0, -15.0, 20.0));
        let c = crossing(&k, &mut b, p(20.0, 15.0, 20.0), &rail, p(0.0, 0.0, 20.0));
        assert!(
            matches!(c.border, Border::Convex { beyond, .. } if beyond == left),
            "{c:?}"
        );
    }

    /// `TwoEdges`: a rail across the top from its middle reaches each long edge.
    #[test]
    fn first_crossing_to_both_long_edges() {
        let mut k = Kernel::default();
        let mut b = suite_box(&mut k);
        let front = face_at(&k, &mut b, p(20.0, 0.0, 10.0));
        let back = face_at(&k, &mut b, p(20.0, 30.0, 10.0));
        let rail = segment(p(20.0, 15.0, 20.0), p(20.0, -15.0, 20.0));
        let c = crossing(&k, &mut b, p(20.0, 15.0, 20.0), &rail, p(20.0, 0.0, 20.0));
        assert!(
            matches!(c.border, Border::Convex { beyond, .. } if beyond == front),
            "{c:?}"
        );
        let rail = segment(p(20.0, 15.0, 20.0), p(20.0, 45.0, 20.0));
        let c = crossing(&k, &mut b, p(20.0, 15.0, 20.0), &rail, p(20.0, 30.0, 20.0));
        assert!(
            matches!(c.border, Border::Convex { beyond, .. } if beyond == back),
            "{c:?}"
        );
    }

    /// A rail that starts off the face, and a face that is no plane or cylinder, are refused.
    #[test]
    fn first_crossing_refuses_what_it_cannot_answer() {
        let mut k = Kernel::default();
        let mut b = suite_box(&mut k);
        let top = face_at(&k, &mut b, p(20.0, 15.0, 20.0));
        let (outside, range) = segment(p(50.0, 4.0, 20.0), p(60.0, 4.0, 20.0));
        assert!(matches!(
            first_crossing(&k, &mut b, top, &outside, range),
            Err(SolidError::InvalidInput { .. })
        ));
        let mut ball = create_sphere(&mut k, p(0.0, 0.0, 0.0), 5.0).unwrap();
        let face = get_faces(&ball).unwrap()[0];
        let (rail, range) = segment(p(0.0, 0.0, 5.0), p(0.0, 5.0, 5.0));
        assert!(matches!(
            first_crossing(&k, &mut ball, face, &rail, range),
            Err(SolidError::Unsupported { .. })
        ));
    }

    /// 0R probe: the cylinder's seam point and an arc whose interior crosses it.
    #[test]
    fn probe_seam_in_rail_interior() {
        let mut k = Kernel::default();
        let mut b = cyl_rim(&mut k);
        let (s1, c1) = det::sin_cos(1.0);
        let side = face_at(&k, &mut b, p(15.0 * c1, 15.0 * s1, 10.0));
        for g in borders_of(&b, side).unwrap() {
            if edge::faces(&b, g, None).unwrap() == [side] {
                let ivl = edge::interval(&b, g).unwrap();
                let pt = edge::curve(&b, g).unwrap().unwrap().evaluate_point(&k, ivl.mid()).unwrap();
                eprintln!("PROBE seam mid {pt:?}");
            }
        }
        let (round, _) = circle(&k, p(0.0, 0.0, 17.0), 15.0);
        eprintln!("PROBE rail start {:?}", round.evaluate_point(&k, 0.0).unwrap());
        assert_eq!(first_crossing(&k, &mut b, side, &round, [-1.0, 1.0]).unwrap(), None);
        assert_eq!(first_crossing(&k, &mut b, side, &round, [5.0, 7.5]).unwrap(), None);
    }

    fn e30(b: &Brep) -> EdgeId {
        get_edges(b).unwrap().into_iter().find(|&g| g == EdgeId::from_index(30)).unwrap()
    }

    /// 0R probe: a half-cylinder face bounded by two tangent rulings.
    #[test]
    fn probe_half_cylinder_smooth_crossing() {
        let mut k = Kernel::default();
        let a = create_box(&mut k, p(0.0, 0.0, 0.0), 40.0, 30.0, 20.0).unwrap();
        let c = create_cylinder(&mut k, p(20.0, 30.0, 0.0), 15.0, 20.0).unwrap();
        let mut b = boolean_union(&mut k, a, c).unwrap();
        let inside = p(20.0, 45.0, 10.0);
        let mut sides = Vec::new();
        for g in get_faces(&b).unwrap() {
            if point_on_face(&k, &mut b, g, inside, 1e-7).unwrap().is_some() {
                sides.push(g);
            }
        }
        eprintln!("PROBE half faces through top of arc {sides:?}");
        let side = sides[0];
        for g in borders_of(&b, side).unwrap() {
            let ivl = edge::interval(&b, g).unwrap();
            let c = edge::curve(&b, g).unwrap().unwrap();
            eprintln!("PROBE half border {g:?} {:?} .. {:?} faces {:?}", c.evaluate_point(&k, ivl.min()).unwrap(), c.evaluate_point(&k, ivl.max()).unwrap(), edge::faces(&b, g, None).unwrap());
        }
        let (round, _) = circle(&k, p(20.0, 30.0, 10.0), 15.0);
        eprintln!("PROBE rail natural {:?}", round.natural_interval());
        for t in [0.0, 1.0, 2.0, 3.0, std::f64::consts::PI, 4.0, 6.0, 7.0] {
            eprintln!("PROBE rail t={t} -> {:?} d={:?}", round.evaluate_point(&k, t).unwrap(), rail_tangent(&k, &round, t).unwrap());
        }
        eprintln!("PROBE param of (5,30,10) = {:?}", parameter_of(&k, &round, p(5.0, 30.0, 10.0)));
        let full = round.natural_interval();
        eprintln!("PROBE half natural range {:?}", first_crossing(&k, &mut b, side, &round, [full.min(), full.max()]));
        let eu = edge::edgeuse_of_face(&b, e30(&b), Some(side)).unwrap().unwrap();
        eprintln!("PROBE binormal at ruling {:?}", binormal(&k, &mut b, eu, 10.0));
        let q = std::f64::consts::FRAC_PI_4;
        let r = first_crossing(&k, &mut b, side, &round, [2.0 * q, 5.0 * q]).unwrap();
        eprintln!("PROBE half [pi/2, 5pi/4] {r:?}");
        let tau = std::f64::consts::TAU;
        let w = first_crossing(&k, &mut b, side, &round, [tau + 2.0 * q, tau + 5.0 * q]);
        eprintln!("PROBE half wrapped [2pi+pi/2, 2pi+5pi/4] {w:?}");
        assert!(r.is_some_and(|c| c.at.distance(p(5.0, 30.0, 10.0)) <= 1e-9), "{r:?}");
        assert_eq!(w.unwrap(), r, "wrap");
    }

    /// 0R probe: an L-shaped plane face's reflex corner.
    #[test]
    fn probe_reflex_corner() {
        let mut k = Kernel::default();
        let a = create_box(&mut k, p(0.0, 0.0, 0.0), 40.0, 30.0, 10.0).unwrap();
        let c = create_box(&mut k, p(0.0, 0.0, 0.0), 10.0, 60.0, 10.0).unwrap();
        let mut b = boolean_union(&mut k, a, c).unwrap();
        let top = face_at(&k, &mut b, p(5.0, 5.0, 10.0));
        let (r1, g1) = segment(p(5.0, 35.0, 10.0), p(20.0, 20.0, 10.0));
        let x = first_crossing(&k, &mut b, top, &r1, g1).unwrap();
        eprintln!("PROBE reflex through-in {x:?}");
        assert_eq!(x, None);
        let (r2, g2) = segment(p(5.0, 25.0, 10.0), p(15.0, 35.0, 10.0));
        let x = first_crossing(&k, &mut b, top, &r2, g2).unwrap();
        eprintln!("PROBE reflex out {x:?}");
        assert!(x.is_some_and(|c| c.at.distance(p(10.0, 30.0, 10.0)) <= 1e-9 && matches!(c.border, Border::Convex { .. })), "{x:?}");
        let (r3, g3) = segment(p(5.0, 20.0, 10.0), p(25.0, 30.0, 10.0));
        let x = first_crossing(&k, &mut b, top, &r3, g3).unwrap();
        eprintln!("PROBE reflex along y=30 edge end {x:?}");
    }

    /// 0R probe: a rail along the split line, and a rail that starts on the rim heading out.
    #[test]
    fn probe_along_border_and_start_on_rim() {
        let mut k = Kernel::default();
        let mut b = split_box(&mut k);
        let near = face_at(&k, &mut b, p(20.0, 5.0, 20.0));
        let (r, g) = segment(p(5.0, 15.0, 20.0), p(30.0, 15.0, 20.0));
        let x = first_crossing(&k, &mut b, near, &r, g).unwrap();
        eprintln!("PROBE along split {x:?}");
        assert_eq!(x, None);
        let (r, g) = segment(p(5.0, 15.0, 20.0), p(45.0, 15.0, 20.0));
        let x = first_crossing(&k, &mut b, near, &r, g).unwrap();
        eprintln!("PROBE along split past the end {x:?}");
        assert!(x.is_some_and(|c| c.at.distance(p(40.0, 15.0, 20.0)) <= 1e-9), "{x:?}");
        let (r, g) = segment(p(20.0, 0.0, 20.0), p(20.0, -5.0, 20.0));
        let x = first_crossing(&k, &mut b, near, &r, g).unwrap();
        eprintln!("PROBE start on rim heading out {x:?}");
        assert!(x.is_some_and(|c| c.curve_t == g[0]), "{x:?}");
    }
}
