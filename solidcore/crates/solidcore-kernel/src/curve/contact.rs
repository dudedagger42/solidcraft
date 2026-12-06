//! Certified separation of native curves and fixed points at their local tolerances.
//!
//! Upstream: none.
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`NativeSupport`] | none |
//!
//! Positive-weight B-splines lie in their Euclidean control hulls. A direction only
//! chooses a witness: outward-rounded projections must separate the entire hulls.
//! Deviations: no upstream counterpart. No recursion.

use crate::blend::fillet_section::interval::Ivl;
use crate::curve::curve::{Curve, CurveKind};
use crate::curve::ellipse::{Ellipse, RadialSupport};
use crate::curve::proximity::{DEPTH, MAX_PIECES};
use crate::error::Result;
use crate::geom::axis2_placement::{axes_are_orthonormal, Axis2Placement};
use crate::geom::extent1d::Extent1d;
use crate::geom::interval_vector::{cross, dot, norm, unit};
use crate::geom::tol::{coincidence_reach_3d, zone_reach_3d};
use crate::kernel::Kernel;
use crate::math::{Point3, Vec3};
use crate::surface::implicit::AnalyticSupport;

/// Native geometry whose separation can be certified without a sampled approximation.
pub(crate) struct NativeSupport<'a> {
    geometry: Geometry<'a>,
    owner_zone: Option<f64>,
}

enum Geometry<'a> {
    Point(Point3),
    Ellipse(&'a Ellipse, RadialSupport),
    Hull(Vec<(Point3, f64)>),
}

impl<'a> NativeSupport<'a> {
    /// The fixed point of a native vertex.
    pub(crate) fn point(point: Point3) -> Self {
        Self {
            geometry: Geometry::Point(point),
            owner_zone: None,
        }
    }

    /// An analytic ellipse or a native positive-weight B-spline over its actual trim.
    pub(crate) fn curve(curve: &'a Curve, interval: &Extent1d) -> Option<Self> {
        if curve.dim() != 3 {
            return None;
        }
        let geometry = match curve.kind() {
            CurveKind::Ellipse(ellipse) => Geometry::Ellipse(ellipse, RadialSupport::curve(curve)?),
            CurveKind::BSpline(_) => {
                let hull = curve.hull_points_over(interval)?;
                if hull.is_empty()
                    || !hull.iter().all(|(p, e)| {
                        [p.x, p.y, p.z, *e].iter().all(|v| v.is_finite()) && *e >= 0.0
                    })
                {
                    return None;
                }
                Geometry::Hull(hull)
            }
            _ => return None,
        };
        Some(Self {
            geometry,
            owner_zone: curve.owner_zone_tol_3d(),
        })
    }

    /// A radial or projection lower bound proves the native supports farther apart
    /// than their coincidence reach. Unknown data and unsupported pairs give no proof.
    pub(crate) fn disjoint(&self, k: &Kernel, zone: f64, other: &Self, other_zone: f64) -> bool {
        let (Some(zone), Some(other_zone)) = (self.zone(zone), other.zone(other_zone)) else {
            return false;
        };
        if let (Some(a), Some(b)) = (self.radial(), other.radial()) {
            if a.disjoint(k, zone, b, other_zone) {
                return true;
            }
        }
        let normal = match (&self.geometry, &other.geometry) {
            (Geometry::Ellipse(ellipse, _), _) | (_, Geometry::Ellipse(ellipse, _)) => {
                Some(ellipse.position().z_axis())
            }
            (Geometry::Hull(hull), Geometry::Point(_))
            | (Geometry::Point(_), Geometry::Hull(hull)) => {
                let mut best = Vec3::ZERO;
                let mut largest = 0.0;
                for triple in hull.windows(3) {
                    let [(a, _), (b, _), (c, _)] = triple else {
                        continue;
                    };
                    let candidate = (*b - *a).cross(*c - *a);
                    let length = candidate.length();
                    if length.is_finite() && length > largest {
                        largest = length;
                        best = candidate;
                    }
                }
                best.unitize().ok()
            }
            _ => None,
        };
        let Some(normal) = normal else { return false };
        let Some(axis) = unit(xyz(normal)) else {
            return false;
        };
        let Some(origin) = self.origin() else {
            return false;
        };
        let (Some(a), Some(b)) = (self.project(origin, axis), other.project(origin, axis)) else {
            return false;
        };
        let gap = a - b;
        let size = self.size().max(other.size());
        gap.is_finite()
            && size.is_finite()
            && gap.mig() > coincidence_reach_3d(k, zone, other_zone, size)
    }

    /// The entire native boundary clears a foreign analytic surface's local band.
    /// Ellipse radial distances use bounded first and second harmonics of its angle.
    /// Other geometry gives no proof unless a plane separates its positive control hull.
    pub(crate) fn outside_surface(
        &self,
        k: &Kernel,
        zone: f64,
        support: &AnalyticSupport,
        surface_zone: f64,
    ) -> bool {
        let Some(zone) = self.zone(zone) else {
            return false;
        };
        if !surface_zone.is_finite() || surface_zone < 0.0 {
            return false;
        }
        let (placement, radius) = match support {
            AnalyticSupport::Plane { placement, .. } => (placement, 0.0),
            AnalyticSupport::Sphere { placement, radius }
            | AnalyticSupport::Cylinder { placement, radius } => (placement, *radius),
            _ => return false,
        };
        let origin = placement.origin();
        let (x_axis, y_axis) = (placement.x_axis(), placement.y_axis());
        if !axes_are_orthonormal(x_axis, y_axis)
            || !radius.is_finite()
            || radius < 0.0
            || ![origin.x, origin.y, origin.z].iter().all(|v| v.is_finite())
        {
            return false;
        }
        let Some(axis) = unit(cross(xyz(x_axis), xyz(y_axis))) else {
            return false;
        };
        let distance = if matches!(support, AnalyticSupport::Plane { .. }) {
            let Some(projected) = self.project(origin, axis) else {
                return false;
            };
            projected
        } else {
            let radial = |vector: [Ivl; 3]| {
                if matches!(support, AnalyticSupport::Cylinder { .. }) {
                    let along = dot(vector, axis);
                    let [x, y, z] = vector;
                    let [nx, ny, nz] = axis;
                    [x - nx * along, y - ny * along, z - nz * along]
                } else {
                    vector
                }
            };
            let delta = |point: Point3| {
                let [x, y, z] = xyz(point);
                let [ox, oy, oz] = xyz(origin);
                radial([x - ox, y - oy, z - oz])
            };
            let radial_distance = match &self.geometry {
                Geometry::Point(point) => norm(delta(*point)),
                Geometry::Ellipse(ellipse, _) => {
                    let position = ellipse.position();
                    let center = delta(position.origin());
                    let a =
                        radial(xyz(position.x_axis()).map(|v| v * Ivl::from(ellipse.x_radius())));
                    let b =
                        radial(xyz(position.y_axis()).map(|v| v * Ivl::from(ellipse.y_radius())));
                    let aa = dot(a, a);
                    let bb = dot(b, b);
                    let half = Ivl::from(0.5);
                    let mean = dot(center, center) + (aa + bb) * half;
                    let first = norm([
                        dot(center, a) * Ivl::from(2.0),
                        dot(center, b) * Ivl::from(2.0),
                        Ivl::from(0.0),
                    ]);
                    let second = norm([(aa - bb) * half, dot(a, b), Ivl::from(0.0)]);
                    let variation = first + second;
                    (mean + Ivl::new(-variation.hi, variation.hi)).sqrt()
                }
                Geometry::Hull(_) => return false,
            };
            radial_distance - Ivl::from(radius)
        };
        let size = self.size().max(origin.max_dimension()) + radius;
        distance.is_finite()
            && size.is_finite()
            && distance.mig() > coincidence_reach_3d(k, zone, surface_zone, size)
    }

    /// Includes the actual owning curve's zone, abstaining on unknown numeric bounds.
    pub(crate) fn zone(&self, zone: f64) -> Option<f64> {
        if !zone.is_finite()
            || zone < 0.0
            || self.owner_zone.is_some_and(|z| !z.is_finite() || z < 0.0)
        {
            return None;
        }
        Some(zone.max(self.owner_zone.unwrap_or(zone)))
    }

    fn radial(&self) -> Option<RadialSupport> {
        match &self.geometry {
            Geometry::Point(point) => Some(RadialSupport::point(*point)),
            Geometry::Ellipse(_, radial) => Some(*radial),
            Geometry::Hull(_) => None,
        }
    }

    fn origin(&self) -> Option<Point3> {
        match &self.geometry {
            Geometry::Point(point) => Some(*point),
            Geometry::Ellipse(ellipse, _) => Some(ellipse.position().origin()),
            Geometry::Hull(hull) => hull.first().map(|(point, _)| *point),
        }
    }

    fn size(&self) -> f64 {
        match &self.geometry {
            Geometry::Point(point) => point.max_dimension(),
            Geometry::Ellipse(ellipse, _) => {
                ellipse.position().origin().max_dimension()
                    + ellipse.x_radius().abs().max(ellipse.y_radius().abs())
            }
            Geometry::Hull(hull) => hull
                .iter()
                .fold(0.0_f64, |m, (p, e)| m.max(p.max_dimension() + e)),
        }
    }

    /// Encloses `(point - origin) · axis` over the entire native support.
    pub(crate) fn project(&self, origin: Point3, axis: [Ivl; 3]) -> Option<Ivl> {
        let projection = |point: Point3, error: f64| {
            let [x, y, z] = xyz(point);
            let [ox, oy, oz] = xyz(origin);
            let e = Ivl::new(-error, error);
            dot([x + e - ox, y + e - oy, z + e - oz], axis)
        };
        let projected = match &self.geometry {
            Geometry::Point(point) => projection(*point, 0.0),
            Geometry::Ellipse(ellipse, _) => {
                let position = ellipse.position();
                let width = norm([
                    dot(xyz(position.x_axis()), axis) * Ivl::from(ellipse.x_radius()),
                    dot(xyz(position.y_axis()), axis) * Ivl::from(ellipse.y_radius()),
                    Ivl::from(0.0),
                ]);
                projection(position.origin(), 0.0) + Ivl::new(-width.hi, width.hi)
            }
            Geometry::Hull(hull) => {
                let mut points = hull.iter();
                let &(point, error) = points.next()?;
                points.fold(projection(point, error), |p, &(point, error)| {
                    p.hull(projection(point, error))
                })
            }
        };
        projected.is_finite().then_some(projected)
    }
}

fn xyz(point: Point3) -> [Ivl; 3] {
    [Ivl::from(point.x), Ivl::from(point.y), Ivl::from(point.z)]
}

const OP_CLEAR: &str = "curve::contact::clear_of_surface";

/// Proves that `curve` over `interval` misses `support` (tangency-labs/solidcraft#26776). On each
/// piece, every point's error box lies beyond the margin on one side of a plane, or outside or
/// inside a cylinder or sphere. An end that is near the surface, or on the other side from the
/// other end, gives no proof at once; so does exhausted work, or any support but a plane,
/// cylinder or sphere.
///
/// # Errors
/// The kernel's cancellation.
pub(crate) fn clear_of_surface(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    support: &AnalyticSupport,
) -> Result<bool> {
    let Some(shape) = SupportShape::of(support) else {
        return Ok(false);
    };
    let mut work = vec![(*interval, 0_usize)];
    let mut visits = 0;
    while let Some((piece, depth)) = work.pop() {
        k.check_cancelled(OP_CLEAR)?;
        visits += 1;
        if visits > MAX_PIECES || depth > DEPTH {
            return Ok(false);
        }
        let Some(hull) = curve.piece_hull_points(&piece) else {
            return Ok(false);
        };
        let (Some(&(first, first_error)), Some(&(last, last_error))) = (hull.first(), hull.last())
        else {
            return Ok(false);
        };
        let size = hull
            .iter()
            .fold(shape.size(), |size, (point, _)| size.max(point.max_dimension()));
        let margin = zone_reach_3d(0.0, size);
        let ends = [
            shape.gap(boxed(first, first_error)),
            shape.gap(boxed(last, last_error)),
        ];
        if ends.iter().any(|gap| !(gap.mig() > margin)) || (ends[0].lo > 0.0) != (ends[1].lo > 0.0)
        {
            return Ok(false);
        }
        let points: Vec<[Ivl; 3]> = hull.iter().map(|&(p, e)| boxed(p, e)).collect();
        if shape.clears(&points, margin) {
            continue;
        }
        let mid = piece.mid();
        if !(piece.min() < mid && mid < piece.max()) {
            return Ok(false);
        }
        work.push((Extent1d::from_min_max(piece.min(), mid), depth + 1));
        work.push((Extent1d::from_min_max(mid, piece.max()), depth + 1));
    }
    Ok(true)
}

/// A point's coordinates, each with the error box of its curve point.
fn boxed(point: Point3, error: f64) -> [Ivl; 3] {
    let e = Ivl::new(-error, error);
    let [x, y, z] = xyz(point);
    [x + e, y + e, z + e]
}

fn vector_ivl(v: Vec3) -> [Ivl; 3] {
    [Ivl::from(v.x), Ivl::from(v.y), Ivl::from(v.z)]
}

fn sub_ivl(a: [Ivl; 3], b: [Ivl; 3]) -> [Ivl; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale_ivl(a: [Ivl; 3], t: Ivl) -> [Ivl; 3] {
    [a[0] * t, a[1] * t, a[2] * t]
}

/// The origin and the normal (the cross product of the x and y axes) of a placement whose axes
/// are orthonormal.
fn frame(placement: &Axis2Placement) -> Option<(Point3, [Ivl; 3])> {
    let (x, y) = (placement.x_axis(), placement.y_axis());
    if !axes_are_orthonormal(x, y) {
        return None;
    }
    Some((placement.origin(), cross(vector_ivl(x), vector_ivl(y))))
}

/// The offset of a point from the axis of a cylinder, or from the centre of a sphere (no axis).
fn offset_from_axis(origin: Point3, axis: Option<[Ivl; 3]>, point: [Ivl; 3]) -> [Ivl; 3] {
    let vector = sub_ivl(point, xyz(origin));
    match axis {
        None => vector,
        Some(axis) => sub_ivl(vector, scale_ivl(axis, dot(axis, vector) / dot(axis, axis))),
    }
}

/// The surface, for [`clear_of_surface`].
enum SupportShape {
    Plane {
        origin: Point3,
        normal: [Ivl; 3],
    },
    Radial {
        origin: Point3,
        axis: Option<[Ivl; 3]>,
        radius: f64,
    },
}

impl SupportShape {
    fn of(support: &AnalyticSupport) -> Option<Self> {
        match support {
            AnalyticSupport::Plane { placement, .. } => {
                let (origin, normal) = frame(placement)?;
                Some(Self::Plane { origin, normal })
            }
            AnalyticSupport::Cylinder { placement, radius } => {
                let (origin, axis) = frame(placement)?;
                Self::radial(origin, Some(axis), *radius)
            }
            AnalyticSupport::Sphere { placement, radius } => {
                let (origin, _) = frame(placement)?;
                Self::radial(origin, None, *radius)
            }
            _ => None,
        }
    }

    fn radial(origin: Point3, axis: Option<[Ivl; 3]>, radius: f64) -> Option<Self> {
        (radius.is_finite() && radius >= 0.0).then_some(Self::Radial {
            origin,
            axis,
            radius,
        })
    }

    fn size(&self) -> f64 {
        match self {
            Self::Plane { origin, .. } => origin.max_dimension(),
            Self::Radial { origin, radius, .. } => origin.max_dimension() + radius,
        }
    }

    /// The signed gap from the surface: the distance from the plane, or the radial distance
    /// less the radius.
    fn gap(&self, point: [Ivl; 3]) -> Ivl {
        match self {
            Self::Plane { origin, normal } => {
                dot(*normal, sub_ivl(point, xyz(*origin))) / norm(*normal)
            }
            Self::Radial {
                origin,
                axis,
                radius,
            } => norm(offset_from_axis(*origin, *axis, point)) - Ivl::from(*radius),
        }
    }

    /// Whether the hull, its points given as error boxes, lies beyond `margin` of the surface on
    /// one side. A plane's gap is linear, so the least gap over the vertices bounds the hull. A
    /// radial distance is convex: the hull is inside when every vertex's offset is below the
    /// radius, and outside when a direction bounds every vertex's offset from below.
    fn clears(&self, points: &[[Ivl; 3]], margin: f64) -> bool {
        match self {
            Self::Plane { .. } => {
                let gaps: Vec<Ivl> = points.iter().map(|&p| self.gap(p)).collect();
                gaps.iter().all(|g| g.lo > margin) || gaps.iter().all(|g| g.hi < -margin)
            }
            Self::Radial {
                origin,
                axis,
                radius,
            } => {
                let offsets: Vec<[Ivl; 3]> = points
                    .iter()
                    .map(|&p| offset_from_axis(*origin, *axis, p))
                    .collect();
                let inner = (Ivl::from(*radius) - Ivl::from(margin)).lo;
                if offsets.iter().all(|v| norm(*v).hi < inner) {
                    return true;
                }
                let Some(nearest) = offsets
                    .iter()
                    .min_by(|a, b| norm(**a).mid().total_cmp(&norm(**b).mid()))
                else {
                    return false;
                };
                let direction = nearest.map(|c| Ivl::from(c.mid()));
                let low = offsets
                    .iter()
                    .map(|v| dot(direction, *v).lo)
                    .fold(f64::INFINITY, f64::min);
                if !low.is_finite() {
                    return false;
                }
                let outer = (Ivl::from(*radius) + Ivl::from(margin)).hi;
                (Ivl::from(low) / norm(direction)).lo > outer
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::Vec2;
    use crate::math::{Point3, Vec3};

    /// The meridian seam of a half torus: a circle of radius 8 about (30, 0, 0) in y = 0, over
    /// its upper half.
    fn seam_arc() -> Curve {
        let k = Kernel::default();
        let placement = Axis2Placement::new(
            Point3::new(30.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let mut circle = Ellipse::create_canonical_circle(&k, &placement, 8.0, None, None).unwrap();
        circle.make_nurb(&k).unwrap();
        Curve::from(circle)
    }

    fn upper_half() -> Extent1d {
        Extent1d::from_min_max(0.0, 0.5)
    }

    fn placed(x: f64, y: f64, z: f64) -> Axis2Placement {
        Axis2Placement::new(
            Point3::new(x, y, z),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
    }

    /// A cylinder of the given radius about the z axis through (x, y).
    fn cylinder(x: f64, y: f64, radius: f64) -> AnalyticSupport {
        AnalyticSupport::Cylinder {
            placement: placed(x, y, 0.0),
            radius,
        }
    }

    fn sphere(x: f64, y: f64, z: f64, radius: f64) -> AnalyticSupport {
        AnalyticSupport::Sphere {
            placement: placed(x, y, z),
            radius,
        }
    }

    fn plane_at_z(z: f64) -> AnalyticSupport {
        AnalyticSupport::Plane {
            placement: placed(0.0, 0.0, z),
            uv_scale: Vec2::new(1.0, 1.0),
            domain: Extent2d::new(),
        }
    }

    fn proved(support: &AnalyticSupport) -> bool {
        let k = Kernel::default();
        clear_of_surface(&k, &seam_arc(), &upper_half(), support).unwrap()
    }

    #[test]
    fn a_notch_clear_of_the_seam_arc_is_proved_clear() {
        assert!(proved(&cylinder(
            37.988_123_118_605_57,
            0.950_001_013_507_406_8,
            0.95
        )));
    }

    #[test]
    fn a_notch_tangent_to_the_seam_arc_is_not_proved_clear() {
        assert!(!proved(&cylinder(37.988_123_118_605_57, 0.95, 0.95)));
    }

    #[test]
    fn a_notch_crossing_the_seam_arc_is_not_proved_clear() {
        assert!(!proved(&cylinder(37.988_123_118_605_57, 0.9499, 0.95)));
    }

    #[test]
    fn a_cylinder_crossing_the_arc_inside_with_both_ends_outside_is_not_proved_clear() {
        assert!(!proved(&cylinder(30.0, 0.5, 0.95)));
    }

    #[test]
    fn a_cylinder_holding_the_arc_is_proved_clear() {
        assert!(proved(&cylinder(30.0, 0.0, 10.0)));
    }

    #[test]
    fn a_sphere_clear_of_the_seam_arc_is_proved_clear() {
        assert!(proved(&sphere(30.0, 5.0, 0.0, 2.0)));
    }

    #[test]
    fn a_plane_crossing_the_seam_arc_is_not_proved_clear() {
        assert!(!proved(&plane_at_z(4.0)));
    }

    #[test]
    fn a_plane_below_the_seam_arc_is_proved_clear() {
        assert!(proved(&plane_at_z(-1.0)));
    }
}
