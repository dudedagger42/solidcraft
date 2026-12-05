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
use crate::geom::axis2_placement::axes_are_orthonormal;
use crate::geom::extent1d::Extent1d;
use crate::geom::interval_vector::{cross, dot, norm, unit};
use crate::curve::proximity::{DEPTH, MAX_PIECES};
use crate::error::Result;
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::tol::{coincidence_reach_3d, rounding_of_copies};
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
        self.beyond_surface(k, zone, support, surface_zone, |z, size| {
            coincidence_reach_3d(k, z, surface_zone, size)
        })
    }

    fn beyond_surface(
        &self,
        k: &Kernel,
        zone: f64,
        support: &AnalyticSupport,
        surface_zone: f64,
        margin: impl Fn(f64, f64) -> f64,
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
            && distance.mig() > margin(zone, size)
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

/// Proves that `curve` over `interval` keeps off `support`, by subdivision. Each piece's hull,
/// with its point errors, lies on one side of the surface beyond the rounding of the copies.
/// A piece whose ends are near the surface or on opposite sides gives no proof at once, nor
/// does exhausted work, nor any support but a plane, cylinder or sphere.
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
        let margin = rounding_of_copies(size);
        let (first_gap, last_gap) = (shape.gap(first), shape.gap(last));
        if !(first_gap.abs() > first_error + margin && last_gap.abs() > last_error + margin)
            || first_gap.is_sign_positive() != last_gap.is_sign_positive()
        {
            return Ok(false);
        }
        if shape.clears(&hull, margin) {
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

/// The surface's shape for [`clear_of_surface`]: a signed gap for each point, and a bound on
/// the gaps over a convex hull.
enum SupportShape {
    Plane {
        origin: [f64; 3],
        normal: [f64; 3],
    },
    Radial {
        origin: [f64; 3],
        axis: Option<[f64; 3]>,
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

    fn radial(origin: [f64; 3], axis: Option<[f64; 3]>, radius: f64) -> Option<Self> {
        (radius.is_finite() && radius >= 0.0).then_some(Self::Radial {
            origin,
            axis,
            radius,
        })
    }

    fn size(&self) -> f64 {
        match self {
            Self::Plane { origin, .. } => max_abs(*origin),
            Self::Radial { origin, radius, .. } => max_abs(*origin) + radius,
        }
    }

    /// The signed gap of `point` from the surface: its distance from the plane, or its distance
    /// from the cylinder's axis (or the sphere's centre) less the radius.
    fn gap(&self, point: Point3) -> f64 {
        match self {
            Self::Plane { origin, normal } => {
                dot3(*normal, sub3([point.x, point.y, point.z], *origin))
            }
            Self::Radial { radius, .. } => norm3(self.offset(point)) - radius,
        }
    }

    /// Whether the hull's points, less their errors, all lie beyond `margin` on one side. A
    /// convex hull is no nearer the surface than its support in any unit direction.
    fn clears(&self, hull: &[(Point3, f64)], margin: f64) -> bool {
        match self {
            Self::Plane { .. } => {
                let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
                for &(point, error) in hull {
                    let gap = self.gap(point);
                    low = low.min(gap - error);
                    high = high.max(gap + error);
                }
                low > margin || high < -margin
            }
            Self::Radial { radius, .. } => {
                let offsets: Vec<([f64; 3], f64)> = hull
                    .iter()
                    .map(|&(point, error)| (self.offset(point), error))
                    .collect();
                let nearest = offsets
                    .iter()
                    .map(|(offset, _)| *offset)
                    .min_by(|a, b| norm3(*a).total_cmp(&norm3(*b)));
                let Some(direction) = nearest.map(unit3) else {
                    return false;
                };
                if norm3(direction) == 0.0 {
                    return false;
                }
                let low = offsets
                    .iter()
                    .map(|(offset, error)| dot3(direction, *offset) - error)
                    .fold(f64::INFINITY, f64::min);
                low > radius + margin
            }
        }
    }

    /// A point's offset from the cylinder's axis (or the sphere's centre).
    fn offset(&self, point: Point3) -> [f64; 3] {
        let Self::Radial { origin, axis, .. } = self else {
            return [0.0; 3];
        };
        let vector = sub3([point.x, point.y, point.z], *origin);
        match axis {
            Some(axis) => sub3(vector, scale3(*axis, dot3(*axis, vector))),
            None => vector,
        }
    }
}

/// The origin and unit z axis of a placement, when its x and y axes are orthonormal.
fn frame(placement: &Axis2Placement) -> Option<([f64; 3], [f64; 3])> {
    let (x, y) = (placement.x_axis(), placement.y_axis());
    if !axes_are_orthonormal(x, y) {
        return None;
    }
    let origin = placement.origin();
    let normal = unit3(cross3([x.x, x.y, x.z], [y.x, y.y, y.z]));
    Some(([origin.x, origin.y, origin.z], normal))
}

fn max_abs(point: [f64; 3]) -> f64 {
    point.iter().fold(0.0, |m, v| m.max(v.abs()))
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm3(a: [f64; 3]) -> f64 {
    dot3(a, a).sqrt()
}

fn unit3(a: [f64; 3]) -> [f64; 3] {
    let n = norm3(a);
    if n > 0.0 {
        scale3(a, 1.0 / n)
    } else {
        a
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
        let arc = upper_half();
        let mut circle = Ellipse::create_canonical_circle(&k, &placement, 8.0, Some(&arc), None).unwrap();
        circle.make_nurb(&k).unwrap();
        Curve::from(circle)
    }

    fn upper_half() -> Extent1d {
        Extent1d::from_min_max(0.0, 180.0)
    }

    /// A cylinder of radius 0.95 about the z axis through (x, y).
    fn notch(x: f64, y: f64) -> AnalyticSupport {
        AnalyticSupport::Cylinder {
            placement: Axis2Placement::new(
                Point3::new(x, y, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ),
            radius: 0.95,
        }
    }

    fn plane_at_z(z: f64) -> AnalyticSupport {
        AnalyticSupport::Plane {
            placement: Axis2Placement::new(
                Point3::new(0.0, 0.0, z),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ),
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
        assert!(proved(&notch(37.988_123_118_605_57, 0.950_001_013_507_406_8)));
    }

    #[test]
    fn a_notch_tangent_to_the_seam_arc_is_not_proved_clear() {
        assert!(!proved(&notch(37.988_123_118_605_57, 0.95)));
    }

    #[test]
    fn a_notch_crossing_the_seam_arc_is_not_proved_clear() {
        assert!(!proved(&notch(37.988_123_118_605_57, 0.9499)));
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

#[cfg(test)]
mod probe26776 {
    use super::*;
    use crate::math::{Point3, Vec3};

    #[test]
    fn probe_seam_hull() {
        let k = Kernel::default();
        let placement = Axis2Placement::new(
            Point3::new(30.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let arc = Extent1d::from_min_max(0.0, 180.0);
        let mut circle = Ellipse::create_canonical_circle(&k, &placement, 8.0, Some(&arc), None).unwrap();
        circle.make_nurb(&k).unwrap();
        let curve = Curve::from(circle);
        eprintln!("PROBE natural {:?}", curve.natural_interval());
        match curve.piece_hull_points(&arc) {
            None => eprintln!("PROBE hull None"),
            Some(h) => {
                eprintln!("PROBE hull n={}", h.len());
                for (p, e) in h.iter() {
                    eprintln!("PROBE pt {:?} {:?} err {e}", p.x, p.y);
                }
            }
        }
        let plane = AnalyticSupport::Plane {
            placement: Axis2Placement::new(
                Point3::new(0.0, 0.0, -1.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ),
            uv_scale: crate::geom::vector2d::Vec2::new(1.0, 1.0),
            domain: crate::geom::extent2d::Extent2d::new(),
        };
        eprintln!("PROBE shape some={}", SupportShape::of(&plane).is_some());
        eprintln!("PROBE clear={:?}", clear_of_surface(&k, &curve, &arc, &plane));
    }
}
