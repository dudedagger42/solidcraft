//! #21178: [`sector_classify_curve_on`]'s loop-containment retry takes the side of a point
//! only once it is more than the intersection tolerance off both of the sector's edges.
//!
//! The face is the unit square on `z = 0` (edges and vertices to 1e-6), and the vertex is its
//! corner (1, 0), between the edge use along the bottom (into the vertex) and the one up the
//! right side (out of it). Each curve is a polyline (degree 1, parametrised by length) that
//! leaves the corner along the bottom edge, 2.5e-5 off it (inside the 4.1e-5 intersection
//! tolerance: 1e-6 for the edge, 4e-5 for the curve, but past the edge's own), over arc length
//! 1e-3 to 2e-2, and then turns square off it, out of the face or into it. Part 1 sees the
//! secants toggle (or runs out of curve), so the retry runs.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::tests::square;
use super::*;
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::crv_basic::Curve as NurbCurve;
use crate::nurbs::math::{CPoint, NOW};
use crate::topology::face::p4::{find_vertex_sector, FindVertexSectorArgs, VertexSector};
use crate::topology::{VertexId, VertexuseId};

/// The curve's tolerance.
const CURVE_TOL: f64 = 4e-5;
/// How far the curve runs off the bottom edge before it turns.
const OFF: f64 = 2.5e-5;

/// The polyline through `(x, y)` on `z = 0`, its parameter the arc length.
fn polyline(points: &[(f64, f64)]) -> Curve {
    let mut knots = vec![0.0, 0.0];
    let mut s = 0.0;
    for w in points.windows(2) {
        s += ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
        knots.push(s);
    }
    knots.push(s);
    let pw = points
        .iter()
        .map(|&(x, y)| CPoint::new(x, y, 0.0, NOW))
        .collect();
    Curve::from(BSplineCurve::from_nurb(
        NurbCurve::new(pw, 1, knots).unwrap(),
        3,
        false,
    ))
}

/// A curve from the corner (1, 0) along the bottom edge, `side` × 2.5e-5 off it (+1 into the
/// face), then square off it to `side_after` × 0.1.
fn hugging(side: f64, side_after: f64) -> Curve {
    polyline(&[
        (1.0, 0.0),
        (0.999, side * OFF),
        (0.98, side * OFF),
        (0.98, side * OFF + side_after * 0.1),
    ])
}

/// The square with its vertices' vertex uses listed (`square` leaves them to the edge uses),
/// trimmed from the plane over `[-1, 2]^2` (the same parameters), so that a point beside the
/// square drops to its own UV point, not onto the square's edge.
fn square_with_vertexuses(b: &mut Brep) -> FaceId {
    let f = square(b, 0.0);
    let wide = Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0);
    b.face_mut(f).unwrap().surface = Some(Surface::from(Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vec3::X,
        Vec3::Y,
        Vec2::new(1.0, 1.0),
        &wide,
    )));
    for i in 0..4 {
        b.vertex_mut(VertexId::from_index(i)).unwrap().vertexuses =
            vec![VertexuseId::from_index(i)];
    }
    f
}

/// [`sector_classify_curve_on`] at the corner (1, 0), as `FindVertexSector` asks it.
fn classify(curve: &Curve) -> SectorClass {
    let k = Kernel::default();
    let mut b = Brep::new();
    let f = square_with_vertexuses(&mut b);
    let input = SectorClassifyInput {
        eu1: SectorEdgeuse {
            edgeuse: EdgeuseId::from_index(1),
            param: 0.0,
            zone_tol_3d: 1e-6,
            orientation: OrientType::Same,
        },
        eu2: SectorEdgeuse {
            edgeuse: EdgeuseId::from_index(0),
            param: 1.0,
            zone_tol_3d: 1e-6,
            orientation: OrientType::Opposite,
        },
        curve,
        curve_interval: curve.natural_interval(),
        curve_orientation: OrientType::Same,
        curve_zone_tol_3d: CURVE_TOL,
        on_singularity: false,
        singularity_uv: Point2::new(0.0, 0.0),
        uv_space_okay: true,
    };
    sector_classify_curve_on(&k, &mut b, f, &input).unwrap()
}

/// [`find_vertex_sector`] at the corner (1, 0), the entry booleans' make-edge and the B-rep
/// make-edge paths use.
fn vertex_sector(curve: &Curve) -> VertexSector {
    let k = Kernel::default();
    let mut b = Brep::new();
    let f = square_with_vertexuses(&mut b);
    let ivl = curve.natural_interval();
    find_vertex_sector(
        &k,
        &mut b,
        f,
        FindVertexSectorArgs {
            vertex: VertexId::from_index(1),
            curve,
            uv_curve: None,
            param_at_vertex: ivl.min(),
            param_ivl_end: ivl.max(),
            orientation: OrientType::Same,
            zone_tol_3d: CURVE_TOL,
            validate_sector: true,
            uv_space_okay: true,
        },
    )
    .unwrap()
}

/// A curve that runs 2.5e-5 inside the bottom edge and then leaves the face: outside, with no
/// doubt. Before, the first point past the edge's own tolerance was read inside and certified.
#[test]
fn a_curve_within_tolerance_inside_an_edge_that_then_leaves_is_outside() {
    let r = classify(&hugging(1.0, -1.0));
    assert_eq!(
        r,
        SectorClass {
            inside: false,
            possible_problem: false,
            problem: ClassifyProblem::None,
        }
    );
}

/// The mirror: 2.5e-5 outside the bottom edge, then into the face: inside, with no doubt.
#[test]
fn a_curve_within_tolerance_outside_an_edge_that_then_enters_is_inside() {
    let r = classify(&hugging(-1.0, 1.0));
    assert_eq!(
        r,
        SectorClass {
            inside: true,
            possible_problem: false,
            problem: ClassifyProblem::None,
        }
    );
}

/// The same two curves through `FindVertexSector`: no sector for the one that leaves, the
/// corner's for the one that enters.
#[test]
fn find_vertex_sector_takes_the_side_the_curve_leaves_to() {
    let out = vertex_sector(&hugging(1.0, -1.0));
    assert_eq!(out.vertexuse, None, "{out:?}");
    assert!(!out.possible_problem, "{out:?}");
    let into = vertex_sector(&hugging(-1.0, 1.0));
    assert_eq!(into.vertexuse, Some(VertexuseId::from_index(1)), "{into:?}");
    assert!(!into.possible_problem, "{into:?}");
}

/// A curve that never parts from the edge (2.5e-5 inside it to its end, 0.1 on): the reading
/// is still inside, the farthest point's, but it is no proof, and the doubt stands.
#[test]
fn a_curve_that_never_parts_from_an_edge_keeps_its_doubt() {
    let r = classify(&polyline(&[(1.0, 0.0), (0.999, OFF), (0.9, OFF)]));
    assert!(r.inside, "{r:?}");
    assert!(r.possible_problem, "{r:?}");
    assert_ne!(r.problem, ClassifyProblem::None, "{r:?}");
}
