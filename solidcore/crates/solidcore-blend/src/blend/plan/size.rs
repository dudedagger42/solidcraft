//! First-event sizes: the size at which an event first occurs as the blend's size grows from
//! zero with everything else fixed, by a 1-D solve on the size (`Event::first_size`).
//!
//! Upstream: none (solidcore's; the blend track, BT-48).
//!
//! A ball of radius `r` resting on a support with its foot at `q` has its centre at
//! `q + r n`, `n` the support's unit normal at `q` toward the ball. The size whose foot passes
//! `q` is the least `r > 0` with `D(q + r n) = r`, `D` the signed distance to the other
//! support, positive on the ball's side: the one evaluator every solve here shares
//! ([`BallSide::distance`] on an analytic support, any distance the caller has on another).
//! On a plane or a sphere the equation is linear in `r`; on a cylinder, a cone or a torus,
//! squared once, a quadratic ([`size_through`]). Elsewhere it is a bracketed root of the same
//! equation ([`size_through_bracketed`]).
//!
//! An event's first size is the least such size over what the event reaches, never the size
//! the blend was asked at: for a `Switch`, over the border ([`first_on_border`]); for a `Meet`
//! of two bands on one plane, the size at which their feet first coincide ([`bands_meet`]);
//! for a `Collapse`, the radius of the support's curvature toward the ball
//! ([`collapse_size`]). On a straight border of a plane support, the size depends only on the
//! foot's distance from the other support's axis (or is affine, across a plane), so its least
//! value is at an end of the border, at its point nearest that axis, where it crosses a
//! torus's core circle, or where a straight chain's end section meets it: those points are the
//! closed form. A circle coaxial with both supports has one size all round. Along any other
//! straight border (the foot's normal is fixed along it) the geometry decides: with the ball
//! outside a convex body (outside a sphere, cylinder or cone) every offset of the other
//! support bounds a convex set, so the size is quasiconvex along the border and its least is
//! bracketed by bisection on the sign of its slope; with the ball inside one, the size is
//! quasiconcave and least at an end; across a torus not coaxial with the foot's normal the
//! border is not sized. A border that reaches the other support has size `0`, and one with a
//! point no ball's foot passes is not sized: a closed form never skips a candidate.
//!
//! | Rust                            | holds                                                  |
//! |---------------------------------|--------------------------------------------------------|
//! | [`BallSide`]                    | an analytic support and the side of it the ball is on  |
//! | [`size_through`]                | the size whose foot passes a point, closed form        |
//! | [`size_through_bracketed`]      | the same root on any evaluator, bracketed              |
//! | [`first_on_border`]             | the least size over a border, and where                |
//! | [`bands_meet`]                  | two bands on one plane: the size their feet meet at    |
//! | [`collapse_size`]               | the size a support's offset collapses at               |
//! | [`first_size`], [`first_sizes`] | an event's `first_size` (each of a track's) from a plan |
//!
//! Deviations: not ported. Rounds only (`SectionKind::Circle` at one radius): a chamfer's
//! distances, a chord and a radius law name no size here yet. A `Switch` is sized on `Face`
//! and `Continued` supports whose surfaces are analytic, at a border that is a line segment or
//! a circle; a representation border is not a limit and has none. A `Meet` is sized for two
//! bands on one plane whose other supports are planes, with parallel chains and one size. A
//! circle border with a reach is checked at its given point only (an arc whose start is out
//! of reach names no size). A cone's distance past its apex is measured to the mirrored
//! generator, so a support crossing its apex is not handled. `raw_distance` is
//! `Implicit::distance` signed, and `max_abs` is `band_room`'s: both stay here until the
//! piece may touch those files. The meeting of two vertex regions along one track waits for
//! the regions' footprints (BT-61, BT-64). `Fold`, `End`, `Closes` and `VertexRegion` have
//! no solve yet. Nothing here edits the body. No recursion.

use super::blend_plan::{SectionKind, SizeLaw};
use super::event::{Event, EventKind};
use super::piece::{Piece, SpineRange};
use super::support::{Side, Support};
use super::track::{BlendTrack, EventId, TrackId};
use crate::curve::curve::CurveKind;
use crate::error::blend::{FitKind, FitSize};
use crate::query::api_queries::curve_closest_point;
use crate::query::border::Border;
use crate::surface::implicit::{AnalyticSupport, Implicit};
use crate::topology::face::p2::surface;
use crate::topology::{edge, EdgeId, FaceId};
use crate::{Brep, Kernel, Point3, Result, SolidError, Vec3};

const OP: &str = "blend::plan::size";

/// How far a solved size may leave its equation, relative to the sizes and coordinates in it.
const RESIDUAL: f64 = 1e-9;

/// A bisection's steps: more than halving any interval down to its rounding takes.
const STEPS: u32 = 200;

/// Two directions count as parallel when their cross product is below this.
const PARALLEL: f64 = 1e-9;

/// A quadratic's coefficient this far below its largest, relative, is a rounding of zero.
const NEGLIGIBLE: f64 = 1e-14;

/// A discriminant below zero by less than this share of `c1^2` is a double root rounded down.
const DOUBLE_ROOT: f64 = 1e-12;

/// Newton's step is skipped where the equation's slope is below this: the root is a
/// tangency there, and the step would only add rounding.
const FLAT: f64 = 1e-12;

/// A curved foot's offset has not collapsed while the centre lies its size from the foot's
/// surface within this, relative: the normal there comes from rounded data, the collapse
/// itself moves it by the size's order.
const FOOT_SLACK: f64 = 1e-6;

/// The two centres a radius off side A's rail lie two radii apart, so the ball's misses side
/// B's rail by its rounding and the other by the order of a radius (for any wedge short of
/// flat): anything past this share of the radius is not the ball's.
const SIDE_MISS: f64 = 0.25;

/// The step of a slope's central difference, as a share of the border: well past the
/// size's rounding over it, well short of any feature along it.
const SLOPE_STEP: f64 = 1e-6;

/// An analytic support and the side of it the ball is on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BallSide {
    /// The support's surface.
    pub surface: Implicit,
    /// `1` when the ball is on the side where the surface's own distance counts positive (the
    /// normal's side of a plane, outside a cone, cylinder, sphere or torus), `-1` otherwise.
    pub sign: f64,
}

impl BallSide {
    /// `surface` with the ball on the side `centre` is on; `None` when `centre` is on the
    /// surface or not finite.
    #[must_use]
    pub fn toward(surface: Implicit, centre: Point3) -> Option<Self> {
        let d = raw_distance(&surface, centre);
        (d.is_finite() && d != 0.0).then_some(Self {
            surface,
            sign: d.signum(),
        })
    }

    /// The signed distance from `x` to the surface, positive on the ball's side.
    #[must_use]
    pub fn distance(&self, x: Point3) -> f64 {
        self.sign * raw_distance(&self.surface, x)
    }

    /// The unit normal at `x` toward the ball's side (the gradient of [`Self::distance`]);
    /// `None` on an axis or at a centre, where it has none.
    #[must_use]
    pub fn normal(&self, x: Point3) -> Option<Vec3> {
        raw_normal(&self.surface, x).map(|n| n * self.sign)
    }
}

/// The axial and radial parts of `x - o` about the unit `axis`: `(h, w)`, `w` square to it.
fn about(o: Point3, axis: Vec3, x: Point3) -> (f64, Vec3) {
    let v = x - o;
    let h = v.dot(axis);
    (h, v - axis * h)
}

/// The surface's own signed distance: positive on its normal's side, or outside.
fn raw_distance(s: &Implicit, x: Point3) -> f64 {
    match *s {
        Implicit::Plane { origin, normal } => (x - origin).dot(normal),
        Implicit::Cone {
            origin,
            axis,
            radius,
            tan_angle,
        } => {
            let (h, w) = about(origin, axis, x);
            (w.length() - (radius + tan_angle * h)) / (1.0 + tan_angle * tan_angle).sqrt()
        }
        Implicit::Sphere { centre, radius } => (x - centre).length() - radius,
        Implicit::Torus {
            centre,
            axis,
            major,
            minor,
        } => {
            let (h, w) = about(centre, axis, x);
            let a = w.length() - major;
            (a * a + h * h).sqrt() - minor
        }
    }
}

/// The gradient of [`raw_distance`].
fn raw_normal(s: &Implicit, x: Point3) -> Option<Vec3> {
    let unit = |v: Vec3| v.length_and_unit().map(|(_, n)| n);
    match *s {
        Implicit::Plane { normal, .. } => unit(normal),
        Implicit::Cone {
            origin,
            axis,
            tan_angle,
            ..
        } => {
            let (_, w) = about(origin, axis, x);
            unit(unit(w)? - axis * tan_angle)
        }
        Implicit::Sphere { centre, .. } => unit(x - centre),
        Implicit::Torus {
            centre,
            axis,
            major,
            ..
        } => {
            let (_, w) = about(centre, axis, x);
            unit(x - (centre + unit(w)? * major))
        }
    }
}

/// The largest absolute coordinate of `p`.
fn max_abs(p: Point3) -> f64 {
    p.x.abs().max(p.y.abs()).max(p.z.abs())
}

/// The real roots of `c0 + c1 x + c2 x^2`, ascending; a double root once.
fn quadratic_roots(c0: f64, c1: f64, c2: f64) -> Vec<f64> {
    let scale = c0.abs().max(c1.abs()).max(c2.abs());
    if !(scale > 0.0 && scale.is_finite()) {
        return Vec::new();
    }
    if c2.abs() <= NEGLIGIBLE * scale {
        return if c1.abs() > NEGLIGIBLE * scale {
            vec![-c0 / c1]
        } else {
            Vec::new()
        };
    }
    let mut disc = c1 * c1 - 4.0 * c2 * c0;
    if disc < 0.0 {
        if disc < -DOUBLE_ROOT * c1 * c1 {
            return Vec::new();
        }
        disc = 0.0;
    }
    let q = -0.5 * (c1 + c1.signum() * disc.sqrt());
    let mut roots = if q == 0.0 {
        vec![0.0]
    } else {
        vec![q / c2, c0 / q]
    };
    roots.sort_by(f64::total_cmp);
    roots.dedup();
    roots
}

/// The least size `r > 0` at which the ball whose foot is `q`, centre `q + r n` (`n` the
/// normal there toward the ball, made unit), touches `other`: the least root of
/// `other.distance(q + r n) = r` in closed form, each root polished by Newton's step on that
/// equation where the other support has a normal at the centre, and kept only where the
/// equation holds to its rounding (squaring adds roots it does not have). `None` when no ball
/// through `q` touches `other`.
#[must_use]
pub fn size_through(q: Point3, n: Vec3, other: &BallSide) -> Option<f64> {
    let (_, n) = n.length_and_unit()?;
    let s = other.sign;
    let (c0, c1, c2) = match other.surface {
        Implicit::Plane { origin, normal } => {
            let m = normal * s;
            ((q - origin).dot(m), m.dot(n) - 1.0, 0.0)
        }
        Implicit::Cone {
            origin,
            axis,
            radius,
            tan_angle,
        } => {
            // |w + r m| = alpha + beta r, squared
            let (h0, w) = about(origin, axis, q);
            let an = n.dot(axis);
            let m = n - axis * an;
            let alpha = radius + tan_angle * h0;
            let beta = tan_angle * an + s * (1.0 + tan_angle * tan_angle).sqrt();
            (
                w.dot(w) - alpha * alpha,
                2.0 * (w.dot(m) - alpha * beta),
                m.dot(m) - beta * beta,
            )
        }
        Implicit::Sphere { centre, radius } => {
            // |v + r n| = R + s r: the squares of r cancel
            let v = q - centre;
            (
                v.dot(v) - radius * radius,
                2.0 * (v.dot(n) - s * radius),
                0.0,
            )
        }
        Implicit::Torus {
            centre,
            axis,
            major,
            minor,
        } => {
            // (rho - R)^2 + h^2 = (m + s r)^2 with rho^2 = |w + r m|^2 is 2 R rho = P(r), P
            // linear (|m|^2 + (n . a)^2 = 1); squared again
            let (h0, w) = about(centre, axis, q);
            let an = n.dot(axis);
            let m = n - axis * an;
            let p0 = w.dot(w) + major * major + h0 * h0 - minor * minor;
            let p1 = 2.0 * (w.dot(m) + h0 * an - s * minor);
            let k = 4.0 * major * major;
            (
                p0 * p0 - k * w.dot(w),
                2.0 * (p0 * p1 - k * w.dot(m)),
                p1 * p1 - k * m.dot(m),
            )
        }
    };
    let g = |r: f64| other.distance(q + n * r) - r;
    let scale = 1.0 + max_abs(q);
    quadratic_roots(c0, c1, c2)
        .into_iter()
        .filter_map(|r0| {
            let mut r = r0;
            for _ in 0..2 {
                // on an axis or at a centre the normal is undefined: the root stands as solved
                if let Some(slope) = other.normal(q + n * r).map(|m| m.dot(n) - 1.0) {
                    if slope.abs() > FLAT {
                        r -= g(r) / slope;
                    }
                }
            }
            let tol = RESIDUAL * (scale + r.abs());
            (r > tol && g(r).abs() <= tol).then_some(r)
        })
        .reduce(f64::min)
}

/// A size found by bisection: the exact least root lies in `[size, size + bound]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bracketed {
    /// The size: the last bracket's lower end, where the ball is proved not to touch yet.
    pub size: f64,
    /// The last bracket's width.
    pub bound: f64,
}

/// [`size_through`] on any support: the least root of `distance(q + r n) = r` in
/// `(0, upper]`, by bisection to `tol`. `distance` is the signed distance to the other
/// support, positive on the ball's side, and must be 1-Lipschitz (any true signed distance
/// is): then `distance(q + r n) - r` never increases with `r`, so the bisection holds the
/// least root. `None` when `q` is not on the ball's side of the other support or no ball up
/// to `upper` reaches it.
///
/// # Errors
/// `InvalidInput` for a bracket or tolerance that is not positive and finite, or a zero
/// `n`; those of `distance`.
pub fn size_through_bracketed(
    q: Point3,
    n: Vec3,
    distance: &mut dyn FnMut(Point3) -> Result<f64>,
    upper: f64,
    tol: f64,
) -> Result<Option<Bracketed>> {
    if !(upper > 0.0 && upper.is_finite() && tol > 0.0 && tol.is_finite()) {
        return Err(SolidError::invalid_input(
            OP,
            "a bracket or tolerance that is not positive and finite",
        ));
    }
    let (_, n) = n
        .length_and_unit()
        .ok_or_else(|| SolidError::invalid_input(OP, "a zero normal"))?;
    let mut g = |r: f64| -> Result<f64> { Ok(distance(q + n * r)? - r) };
    if !(g(0.0)? > 0.0 && g(upper)? <= 0.0) {
        return Ok(None);
    }
    let (mut lo, mut hi) = (0.0_f64, upper);
    for _ in 0..STEPS {
        if hi - lo <= tol {
            break;
        }
        let mid = 0.5 * (lo + hi);
        if g(mid)? > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(Some(Bracketed {
        size: lo,
        bound: hi - lo,
    }))
}

/// The size whose foot on `foot` is `q`, against `other`, with the ball's centre: `0` where
/// `q` is already on or past the other support (within `tol`); otherwise kept only where the
/// centre is still that far from the foot's own surface (a curved foot's offset has not
/// collapsed before it). `None` when no ball's foot passes `q`.
fn size_at(foot: &BallSide, other: &BallSide, q: Point3, tol: f64) -> Option<(f64, Point3)> {
    if other.distance(q) <= tol {
        return Some((0.0, q));
    }
    let n = foot.normal(q)?;
    let r = size_through(q, n, other)?;
    let c = q + n * r;
    ((foot.distance(c) - foot.distance(q) - r).abs() <= FOOT_SLACK * (1.0 + r)).then_some((r, c))
}

/// A border's curve, as the solves read it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BorderCurve {
    /// The straight segment between two points.
    Segment([Point3; 2]),
    /// A circle, or an arc of one.
    Circle {
        /// Its centre.
        centre: Point3,
        /// Its axis.
        axis: Vec3,
        /// A point of it.
        through: Point3,
    },
}

/// The straight stretch of chain beside which the balls' centres count: a centre counts only
/// where its foot on the chain's line lies between `from` and `to`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reach {
    /// One end of the stretch.
    pub from: Point3,
    /// The other end.
    pub to: Point3,
}

impl Reach {
    fn holds(&self, c: Point3, tol: f64) -> bool {
        let d = self.to - self.from;
        let slack = tol * d.length();
        (-slack..=d.dot(d) + slack).contains(&(c - self.from).dot(d))
    }
}

/// The least size over a border, and where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FirstSize {
    /// The size.
    pub size: f64,
    /// The point of the border the foot first reaches.
    pub at: Point3,
    /// `0` for a closed form; otherwise how far below `size` the least may lie (the spread
    /// of the sizes over the last bracket).
    pub bound: f64,
}

/// Whether `s` is a surface of revolution about the line through `o` along the unit `axis`,
/// or a plane square to it.
fn about_axis(s: &Implicit, o: Point3, axis: Vec3, tol: f64) -> bool {
    let on_line = |p: Point3| about(o, axis, p).1.length() <= tol;
    let along = |a: Vec3| a.cross(axis).length() <= PARALLEL * a.length();
    match *s {
        Implicit::Plane { normal, .. } => along(normal),
        Implicit::Cone {
            origin, axis: a, ..
        }
        | Implicit::Torus {
            centre: origin,
            axis: a,
            ..
        } => along(a) && on_line(origin),
        Implicit::Sphere { centre, .. } => on_line(centre),
    }
}

/// The parameters in `[s0, s1]` of the segment `p0 + s e` where it is nearest the line
/// through `o` along the unit `axis`, and, for `ring > 0`, where it lies `ring` from that
/// line.
fn nearest_and_ring(
    p0: Point3,
    e: Vec3,
    o: Point3,
    axis: Vec3,
    ring: f64,
    [s0, s1]: [f64; 2],
) -> Vec<f64> {
    let (_, v) = about(o, axis, p0);
    let ep = e - axis * e.dot(axis);
    let ee = ep.dot(ep);
    let mut out = Vec::new();
    if ee > 0.0 {
        out.push((-v.dot(ep) / ee).clamp(s0, s1));
    }
    if ring > 0.0 {
        out.extend(
            quadratic_roots(v.dot(v) - ring * ring, 2.0 * v.dot(ep), ee)
                .into_iter()
                .filter(|s| (s0..=s1).contains(s)),
        );
    }
    out
}

/// How the size runs along a straight border, the foot's normal `n` fixed along it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Along {
    /// A function of the distance from one line, or affine: least at the candidates.
    Exact,
    /// Quasiconvex (the ball outside a convex body: a plane's side, outside a sphere,
    /// cylinder or cone, whose offsets are convex): least at an end or where its slope
    /// changes sign.
    Quasiconvex,
    /// Quasiconcave (the ball inside a sphere, cylinder or cone): least at an end.
    Ends,
}

/// The least size over `border`: `foot` is the support whose foot reaches it and `other` the
/// support across the ball; with `reach`, only balls beside that straight stretch of chain
/// count. `tol` is the body's tolerance. A border that reaches the other support has size
/// `0`. `None` when the border is not sized: a candidate point no ball's foot passes, a
/// straight border along which the foot's normal turns or the size may dip more than once
/// (a torus not coaxial with the foot's normal), a reach whose chain the foot's normal is not
/// square to, or a circle not coaxial with both supports or whose given point is out of
/// reach.
#[must_use]
pub fn first_on_border(
    foot: &BallSide,
    other: &BallSide,
    border: &BorderCurve,
    reach: Option<&Reach>,
    tol: f64,
) -> Option<FirstSize> {
    match *border {
        BorderCurve::Circle {
            centre,
            axis,
            through,
        } => {
            let (_, axis) = axis.length_and_unit()?;
            let coaxial = about_axis(&foot.surface, centre, axis, tol)
                && about_axis(&other.surface, centre, axis, tol);
            if !coaxial {
                return None;
            }
            let (r, c) = size_at(foot, other, through, tol)?;
            reach
                .is_none_or(|re| re.holds(c, tol))
                .then_some(FirstSize {
                    size: r,
                    at: through,
                    bound: 0.0,
                })
        }
        BorderCurve::Segment([p0, p1]) => first_on_segment(foot, other, p0, p1, reach, tol),
    }
}

fn first_on_segment(
    foot: &BallSide,
    other: &BallSide,
    p0: Point3,
    p1: Point3,
    reach: Option<&Reach>,
    tol: f64,
) -> Option<FirstSize> {
    let e = p1 - p0;
    // a straight border lies on a plane or along a cylinder's or cone's generator; the foot's
    // normal is the same all along it
    if matches!(
        foot.surface,
        Implicit::Sphere { .. } | Implicit::Torus { .. }
    ) {
        return None;
    }
    let (n, n1) = (foot.normal(p0)?, foot.normal(p1)?);
    if n.cross(n1).length() > PARALLEL || n.dot(n1) <= 0.0 {
        return None;
    }
    // the stretch of the border in reach: with the normal square to the chain a ball's
    // centre lies in its foot's section, so it is in reach where its foot is
    let span = match reach {
        None => [0.0, 1.0],
        Some(r) => {
            let d = r.to - r.from;
            if n.dot(d).abs() > PARALLEL * d.length() {
                return None;
            }
            let ed = e.dot(d);
            if ed == 0.0 {
                if !r.holds(p0, tol) {
                    return None;
                }
                [0.0, 1.0]
            } else {
                let a = (r.from - p0).dot(d) / ed;
                let b = (r.to - p0).dot(d) / ed;
                let span = [a.min(b).max(0.0), a.max(b).min(1.0)];
                if span[0] > span[1] {
                    return None;
                }
                span
            }
        }
    };
    let [s0, s1] = span;
    let mut params = vec![s0, s1];
    let parallel = |a: Vec3| a.cross(n).length() <= PARALLEL;
    let along = match other.surface {
        Implicit::Plane { .. } => Along::Exact,
        Implicit::Cone { origin, axis, .. } if parallel(axis) => {
            params.extend(nearest_and_ring(p0, e, origin, axis, 0.0, span));
            Along::Exact
        }
        Implicit::Torus {
            centre,
            axis,
            major,
            ..
        } if parallel(axis) => {
            params.extend(nearest_and_ring(p0, e, centre, axis, major, span));
            Along::Exact
        }
        Implicit::Sphere { centre, .. } => {
            params.extend(nearest_and_ring(p0, e, centre, n, 0.0, span));
            Along::Exact
        }
        Implicit::Cone { .. } if other.sign > 0.0 => Along::Quasiconvex,
        Implicit::Cone { .. } => Along::Ends,
        Implicit::Torus { .. } => return None,
    };
    let at = |s: f64| p0 + e * s;
    let size = |s: f64| size_at(foot, other, at(s), tol).map(|(r, _)| r);
    let mut best: Option<(f64, f64)> = None;
    for s in params {
        let r = size(s)?;
        if best.is_none_or(|(_, b)| r < b) {
            best = Some((s, r));
        }
    }
    let mut bound = 0.0;
    if along == Along::Quasiconvex {
        if let Least::Inside { s, r, spread } = least_along(&size, span, e.length(), tol)? {
            if best.is_none_or(|(_, b)| r < b) {
                best = Some((s, r));
                bound = spread;
            }
        }
    }
    best.map(|(s, r)| FirstSize {
        size: r,
        at: at(s),
        bound,
    })
}

/// Where [`least_along`] finds the least value.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Least {
    /// At an end of the span.
    AtEnd,
    /// Inside it: at parameter `s`, value `r`, the values at the last bracket's ends within
    /// `spread` of it.
    Inside { s: f64, r: f64, spread: f64 },
}

/// The least value of a quasiconvex `f` over `span` of a segment of `length`, where it lies
/// inside: bisection on the sign of its slope (central differences a [`SLOPE_STEP`] of the
/// segment apart, or `tol` along it if more) down to `tol` along the segment. Gives the
/// parameter, the value and how far the values at the last bracket's ends are from it;
/// [`Least::AtEnd`] when the slope does not fall at the start and rise at the end; `None`
/// when `f` has no value where it is asked.
fn least_along(
    f: &dyn Fn(f64) -> Option<f64>,
    [s0, s1]: [f64; 2],
    length: f64,
    tol: f64,
) -> Option<Least> {
    if !(length > 0.0 && tol > 0.0 && s1 > s0) {
        return Some(Least::AtEnd);
    }
    let h = (tol / length).max(SLOPE_STEP);
    let slope = |s: f64| -> Option<f64> {
        let (a, b) = ((s - h).max(s0), (s + h).min(s1));
        Some((f(b)? - f(a)?) / (b - a))
    };
    if !(slope(s0)? < 0.0 && slope(s1)? > 0.0) {
        return Some(Least::AtEnd);
    }
    let (mut lo, mut hi) = (s0, s1);
    for _ in 0..STEPS {
        if (hi - lo) * length <= tol {
            break;
        }
        let mid = 0.5 * (lo + hi);
        if slope(mid)? < 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let s = 0.5 * (lo + hi);
    let r = f(s)?;
    let spread = (f(lo)? - r).abs().max((f(hi)? - r).abs());
    Some(Least::Inside { s, r, spread })
}

/// The size at which two bands' feet first meet on one plane, both growing together: `on` is
/// the plane as each band's ball sees it, `others` each band's support across its ball. With
/// a plane across, the size whose foot passes `q` is affine in `q` on the plane; two such
/// sizes whose slopes on the plane are opposite (parallel chains, the bands facing each
/// other) are equal along one line, and that size is where the feet meet. `None` for any
/// other pair.
#[must_use]
pub fn bands_meet(on: [&BallSide; 2], others: [&BallSide; 2]) -> Option<f64> {
    let mut lines = Vec::new();
    for (foot, other) in on.into_iter().zip(others) {
        let (
            Implicit::Plane { origin, .. },
            Implicit::Plane {
                origin: o,
                normal: m,
            },
        ) = (foot.surface, other.surface)
        else {
            return None;
        };
        let n = foot.normal(origin)?;
        let m = m * other.sign;
        let den = 1.0 - m.dot(n);
        if !(den > 0.0 && den.is_finite()) {
            return None;
        }
        // r(q) = (q - o) . m / den: its value at the plane's origin and its slope on the plane
        lines.push(((origin - o).dot(m) / den, (m - n * m.dot(n)) * (1.0 / den)));
    }
    let [(r1, g1), (r2, g2)] = <[(f64, Vec3); 2]>::try_from(lines).ok()?;
    let (l1, l2) = (g1.length(), g2.length());
    if !(l1 > 0.0 && l2 > 0.0) || g1.dot(g2) >= 0.0 || g1.cross(g2).length() > PARALLEL * l1 * l2 {
        return None;
    }
    // r2 = alpha - lambda r1 all over the plane; they are equal where r1 = alpha / (1 + lambda)
    let lambda = l2 / l1;
    let size = (r2 + lambda * r1) / (1.0 + lambda);
    (size > 0.0 && size.is_finite()).then_some(size)
}

/// The size at which the offset of `foot` toward the ball collapses: a cylinder's or a
/// sphere's radius when the ball is inside it. `None` for a support whose curvature toward
/// the ball varies (a cone, a torus) or that curves away from the ball.
#[must_use]
pub fn collapse_size(foot: &BallSide) -> Option<f64> {
    let (Implicit::Cone {
        radius,
        tan_angle: 0.0,
        ..
    }
    | Implicit::Sphere { radius, .. }) = foot.surface
    else {
        return None;
    };
    (foot.sign < 0.0 && radius > 0.0).then_some(radius)
}

/// The radius of a track built as a round at one size.
fn round_radius(track: &BlendTrack) -> Option<f64> {
    match (track.section, track.size) {
        (SectionKind::Circle, SizeLaw::Constant(r)) if r > 0.0 && r.is_finite() => Some(r),
        _ => None,
    }
}

/// The face and analytic surface of a `Face` or `Continued` support.
fn implicit_of(b: &Brep, support: &Support) -> Result<Option<(FaceId, Implicit)>> {
    let (Support::Face { face } | Support::Continued { face, .. }) = *support else {
        return Ok(None);
    };
    Ok(surface(b, face)?
        .and_then(AnalyticSupport::of)
        .map(|a| (face, a.implicit())))
}

/// Both supports of `piece`, each with the ball's side: the ball's centre is a radius off
/// side A's rail along its support's normal, on whichever side leaves it a radius from side
/// B's rail.
fn ball_sides(k: &Kernel, b: &Brep, piece: &Piece, radius: f64) -> Result<Option<[BallSide; 2]>> {
    let [sa, sb] = &piece.support;
    let (Some((_, a)), Some((_, bs))) = (implicit_of(b, sa)?, implicit_of(b, sb)?) else {
        return Ok(None);
    };
    let [ra, rb] = &piece.rails;
    let [u0, u1] = ra.range;
    let pa = ra.curve.evaluate_point(k, 0.5 * (u0 + u1))?;
    let Some(na) = raw_normal(&a, pa) else {
        return Ok(None);
    };
    let mut best: Option<(f64, Point3)> = None;
    for c in [pa + na * radius, pa - na * radius] {
        let miss = (curve_closest_point(k, &rb.curve, c)?.closest.distance - radius).abs();
        if best.is_none_or(|(m, _)| miss < m) {
            best = Some((miss, c));
        }
    }
    let Some((_, c)) = best.filter(|&(m, _)| m <= SIDE_MISS * radius) else {
        return Ok(None);
    };
    Ok(BallSide::toward(a, c)
        .zip(BallSide::toward(bs, c))
        .map(|(x, y)| [x, y]))
}

/// A border edge's curve: a line between its vertices, or a circle.
fn border_curve(b: &Brep, e: EdgeId) -> Result<Option<BorderCurve>> {
    let Some(curve) = edge::curve(b, e)? else {
        return Ok(None);
    };
    let (Some(v0), Some(v1)) = edge::start_end_vertices(b, e)? else {
        return Ok(None);
    };
    let (p0, p1) = (b.vertex(v0)?.point, b.vertex(v1)?.point);
    Ok(match curve.kind() {
        CurveKind::Line(_) => Some(BorderCurve::Segment([p0, p1])),
        CurveKind::Ellipse(el) if el.is_circle() => Some(BorderCurve::Circle {
            centre: el.position().origin(),
            axis: el.position().z_axis(),
            through: p0,
        }),
        _ => None,
    })
}

/// The chain's straight stretch under `piece`, when one straight chain edge holds it.
fn reach_of(b: &Brep, track: &BlendTrack, piece: &Piece) -> Result<Option<Reach>> {
    let mut under = track
        .chain
        .edges
        .iter()
        .filter(|ce| ce.t0 < piece.spine.t1 && piece.spine.t0 < ce.t1);
    let (Some(ce), None) = (under.next(), under.next()) else {
        return Ok(None);
    };
    let Some(curve) = edge::curve(b, ce.edge)? else {
        return Ok(None);
    };
    if !matches!(curve.kind(), CurveKind::Line(_)) {
        return Ok(None);
    }
    let (Some(v0), Some(v1)) = edge::start_end_vertices(b, ce.edge)? else {
        return Ok(None);
    };
    Ok(Some(Reach {
        from: b.vertex(v0)?.point,
        to: b.vertex(v1)?.point,
    }))
}

/// The piece an event at `t` ends, else the one holding `t`.
fn piece_before(track: &BlendTrack, t: f64, tol: f64) -> Option<&Piece> {
    track
        .pieces
        .iter()
        .find(|p| (p.spine.t1 - t).abs() <= tol)
        .or_else(|| track.piece_at(t))
}

/// The chain edge that holds `t`.
fn edge_at(track: &BlendTrack, t: f64, tol: f64) -> Option<EdgeId> {
    track
        .chain
        .edges
        .iter()
        .find(|ce| (ce.t0 - tol..=ce.t1 + tol).contains(&t))
        .map(|ce| ce.edge)
}

/// The ball sides of `piece` as (the support on the face `on`, the one across the ball).
fn sides_on(
    k: &Kernel,
    b: &Brep,
    piece: &Piece,
    on: FaceId,
    radius: f64,
) -> Result<Option<(BallSide, BallSide)>> {
    let Some([a, bs]) = ball_sides(k, b, piece, radius)? else {
        return Ok(None);
    };
    let [sa, sb] = &piece.support;
    for (support, sides) in [(sa, (a, bs)), (sb, (bs, a))] {
        if let Support::Face { face } | Support::Continued { face, .. } = *support {
            if face == on {
                return Ok(Some(sides));
            }
        }
    }
    Ok(None)
}

fn switch_size(
    k: &Kernel,
    b: &Brep,
    track: &BlendTrack,
    ev: &Event,
    side: Side,
    border: Border,
    radius: f64,
    tol: f64,
) -> Result<Option<f64>> {
    if border.is_representation_only() {
        return Ok(None);
    }
    let Some(piece) = piece_before(track, ev.at.t, tol) else {
        return Ok(None);
    };
    let Some([a, bs]) = ball_sides(k, b, piece, radius)? else {
        return Ok(None);
    };
    let (foot, other) = match side {
        Side::A => (a, bs),
        Side::B => (bs, a),
    };
    let Some(curve) = border_curve(b, border.edge())? else {
        return Ok(None);
    };
    let reach = reach_of(b, track, piece)?;
    // a bracketed least may lie up to its bound below the size found: name the size that holds
    Ok(first_on_border(&foot, &other, &curve, reach.as_ref(), tol)
        .map(|f| (f.size - f.bound).max(0.0)))
}

fn meet_size(
    k: &Kernel,
    b: &Brep,
    tracks: &[BlendTrack],
    track: &BlendTrack,
    ev: &Event,
    radius: f64,
) -> Result<Option<f64>> {
    let EventKind::Meet {
        other,
        on,
        range,
        other_range,
        ..
    } = &ev.kind
    else {
        return Ok(None);
    };
    let Some(them) = tracks.iter().find(|t| t.id == *other && t.id != track.id) else {
        return Ok(None);
    };
    if round_radius(them) != Some(radius) {
        return Ok(None);
    }
    let mid = |r: &SpineRange| 0.5 * (r.t0 + r.t1);
    let (Some(p1), Some(p2)) = (track.piece_at(mid(range)), them.piece_at(mid(other_range))) else {
        return Ok(None);
    };
    let (Some((f1, o1)), Some((f2, o2))) = (
        sides_on(k, b, p1, *on, radius)?,
        sides_on(k, b, p2, *on, radius)?,
    ) else {
        return Ok(None);
    };
    Ok(bands_meet([&f1, &f2], [&o1, &o2]))
}

fn collapse_of(
    k: &Kernel,
    b: &Brep,
    track: &BlendTrack,
    ev: &Event,
    side: Side,
    radius: f64,
    tol: f64,
) -> Result<Option<f64>> {
    let Some(piece) = piece_before(track, ev.at.t, tol) else {
        return Ok(None);
    };
    let Some([a, bs]) = ball_sides(k, b, piece, radius)? else {
        return Ok(None);
    };
    Ok(collapse_size(match side {
        Side::A => &a,
        Side::B => &bs,
    }))
}

/// The `first_size` of event `event` of track `track` among `tracks` (a plan's), on the body
/// `b` the plan was recorded on: the least size at which the event occurs as the blend's size
/// grows. `None` where no solve exists yet for its kind on its supports (the module's
/// deviations say which).
///
/// # Errors
/// `InvalidInput` when `tracks` has no such track or event; those of the body's queries.
pub fn first_size(
    k: &Kernel,
    b: &Brep,
    tracks: &[BlendTrack],
    track: TrackId,
    event: EventId,
) -> Result<Option<FitSize<EdgeId>>> {
    let tr = tracks
        .iter()
        .find(|t| t.id == track)
        .ok_or_else(|| SolidError::invalid_input(OP, "the plan has no such track"))?;
    let ev = tr
        .event(event)
        .ok_or_else(|| SolidError::invalid_input(OP, "the track has no such event"))?;
    let Some(radius) = round_radius(tr) else {
        return Ok(None);
    };
    let tol = b.tolerance();
    let size = match &ev.kind {
        EventKind::Switch { side, border, .. } => {
            switch_size(k, b, tr, ev, *side, *border, radius, tol)?
        }
        EventKind::Meet { .. } => meet_size(k, b, tracks, tr, ev, radius)?,
        EventKind::Collapse { side } => collapse_of(k, b, tr, ev, *side, radius, tol)?,
        EventKind::End { .. }
        | EventKind::Fold { .. }
        | EventKind::Closes
        | EventKind::VertexRegion { .. } => None,
    };
    Ok(size.map(|size| FitSize {
        size,
        edge: edge_at(tr, ev.at.t, tol),
        kind: FitKind::Radius,
    }))
}

/// [`first_size`] of every event of `track` that has one, in event order.
///
/// # Errors
/// Those of [`first_size`].
pub fn first_sizes(
    k: &Kernel,
    b: &Brep,
    tracks: &[BlendTrack],
    track: TrackId,
) -> Result<Vec<(EventId, FitSize<EdgeId>)>> {
    let tr = tracks
        .iter()
        .find(|t| t.id == track)
        .ok_or_else(|| SolidError::invalid_input(OP, "the plan has no such track"))?;
    let mut out = Vec::new();
    for ev in &tr.events {
        if let Some(fit) = first_size(k, b, tracks, track, ev.id)? {
            out.push((ev.id, fit));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::event::{EventSource, MeetContact, Place, Resolution, SwitchChoice};
    use super::super::piece::{Enclosure, Rail};
    use super::super::track::{Chain, ChainEdge, PieceId};
    use super::*;
    use crate::blend::blend_corner::BlendEnd;
    use crate::curve::curve::Curve;
    use crate::error::blend::NoRoomReason;
    use crate::primitive::api_curves::create_line_segment;
    use crate::primitive::api_primitives::create_box;
    use crate::query::api_queries::edge_closest_point;

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);

    fn plane(origin: Point3, normal: Vec3) -> Implicit {
        Implicit::Plane { origin, normal }
    }

    fn cylinder(origin: Point3, radius: f64) -> Implicit {
        Implicit::Cone {
            origin,
            axis: Z,
            radius,
            tan_angle: 0.0,
        }
    }

    fn side(s: Implicit, centre: Point3) -> BallSide {
        BallSide::toward(s, centre).unwrap()
    }

    fn close(got: f64, want: f64) {
        assert!(
            (got - want).abs() <= 1e-9 * (1.0 + want.abs()),
            "{got} vs {want}"
        );
    }

    /// `size_through` from the foot's normal at `q`, checked against the bracketed root on
    /// the same evaluator.
    fn through(foot: &BallSide, other: &BallSide, q: Point3, want: f64) {
        let n = foot.normal(q).unwrap();
        close(size_through(q, n, other).unwrap(), want);
        let mut d = |x: Point3| -> Result<f64> { Ok(other.distance(x)) };
        let b = size_through_bracketed(q, n, &mut d, 20.0, 1e-12)
            .unwrap()
            .unwrap();
        assert!(
            b.size <= want + 1e-9 && want <= b.size + b.bound + 1e-9,
            "{b:?} vs {want}"
        );
    }

    /// A box edge (planes at right angles): the foot passes a point of the top face at the
    /// size equal to its distance from the front face.
    #[test]
    fn planes_at_right_angles_size_by_the_distance_to_the_other_face() {
        let c = p(5.0, 4.0, 16.0);
        let top = side(plane(p(0.0, 0.0, 20.0), Z), c);
        let front = side(plane(p(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)), c);
        through(&top, &front, p(10.0, 7.0, 20.0), 7.0);
        through(&front, &top, p(10.0, 0.0, 11.0), 9.0);
    }

    /// Planes at 120 degrees through the material: a foot `d` from the edge is the size
    /// `d tan 60`.
    #[test]
    fn planes_at_an_angle_size_by_the_half_angle() {
        let (s, c) = (3.0_f64.sqrt() / 2.0, -0.5);
        let centre = p(0.0, 0.5, -0.2);
        let a = side(plane(p(0.0, 0.0, 0.0), Z), centre);
        let b = side(plane(p(0.0, 0.0, 0.0), Vec3::new(0.0, s, c)), centre);
        through(&a, &b, p(3.0, 2.0, 0.0), 2.0 * 3.0_f64.sqrt());
    }

    /// A cylinder's rim, convex (the ball inside it): on the top, `15 - rho`; on the side, the
    /// distance down from the top. A boss's foot, concave: `rho - 10` on the plate.
    #[test]
    fn a_cylinder_sizes_by_the_radial_distance() {
        let c = p(12.0, 0.0, 17.0);
        let cyl = side(cylinder(p(0.0, 0.0, 0.0), 15.0), c);
        let top = side(plane(p(0.0, 0.0, 20.0), Z), c);
        assert!(cyl.sign < 0.0 && top.sign < 0.0);
        through(&top, &cyl, p(12.0, 0.0, 20.0), 3.0);
        through(&cyl, &top, p(15.0, 0.0, 17.5), 2.5);

        let c = p(52.0, 20.0, 14.0);
        let plate = side(plane(p(0.0, 0.0, 10.0), Z), c);
        let boss = side(cylinder(p(38.0, 20.0, 0.0), 10.0), c);
        through(&plate, &boss, p(52.0, 20.0, 10.0), 4.0);
        through(&plate, &boss, p(52.0, 25.0, 10.0), 221.0_f64.sqrt() - 10.0);
    }

    /// A cone narrowing up at 30 degrees from a plate: the wedge through the air is 120
    /// degrees in every meridian plane, so a foot `d` out from the cone is `d tan 60`.
    #[test]
    fn a_cone_sizes_by_its_meridian_wedge() {
        let cone = Implicit::Cone {
            origin: p(0.0, 0.0, 0.0),
            axis: Z,
            radius: 10.0,
            tan_angle: -1.0 / 3.0_f64.sqrt(),
        };
        let c = p(14.0, 0.0, 1.0);
        let plate = side(plane(p(0.0, 0.0, 0.0), Z), c);
        let cone = side(cone, c);
        through(&plate, &cone, p(12.0, 0.0, 0.0), 2.0 * 3.0_f64.sqrt());
        through(&plate, &cone, p(0.0, -13.0, 0.0), 3.0 * 3.0_f64.sqrt());
    }

    /// A sphere of radius 15 cut flat 8 from its centre, convex: a foot `rho` from the axis on
    /// the flat is the size `(161 - rho^2) / 14` (`rho^2 + (8 - r)^2 = (15 - r)^2`).
    #[test]
    fn a_sphere_sizes_in_closed_form() {
        let c = p(11.0, 0.0, 6.0);
        let sphere = side(
            Implicit::Sphere {
                centre: p(0.0, 0.0, 0.0),
                radius: 15.0,
            },
            c,
        );
        let flat = side(plane(p(0.0, 0.0, 8.0), Z), c);
        through(&flat, &sphere, p(11.0, 0.0, 8.0), 40.0 / 14.0);
        through(&flat, &sphere, p(0.0, 7.0, 8.0), 112.0 / 14.0);
    }

    /// A ring of tube radius 5 lying on a plate: outside it, a foot `rho` from the axis is the
    /// size `(rho - 20)^2 / 20` (`(rho - 20)^2 + (r - 5)^2 = (r + 5)^2`).
    #[test]
    fn a_torus_sizes_in_closed_form() {
        let c = p(30.0, 0.0, 5.0);
        let ring = side(
            Implicit::Torus {
                centre: p(0.0, 0.0, 5.0),
                axis: Z,
                major: 20.0,
                minor: 5.0,
            },
            c,
        );
        let plate = side(plane(p(0.0, 0.0, 0.0), Z), c);
        through(&plate, &ring, p(30.0, 0.0, 0.0), 5.0);
        through(&plate, &ring, p(0.0, -26.0, 0.0), 1.8);
    }

    /// No ball through a point on the wrong side of the other support, or past its reach.
    #[test]
    fn no_size_where_no_ball_reaches() {
        let c = p(5.0, 4.0, 16.0);
        let top = side(plane(p(0.0, 0.0, 20.0), Z), c);
        let front = side(plane(p(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)), c);
        let n = top.normal(p(10.0, -3.0, 20.0)).unwrap();
        assert_eq!(size_through(p(10.0, -3.0, 20.0), n, &front), None);
        let mut d = |x: Point3| -> Result<f64> { Ok(front.distance(x)) };
        assert_eq!(
            size_through_bracketed(p(10.0, 7.0, 20.0), n, &mut d, 5.0, 1e-9).unwrap(),
            None
        );
        assert!(size_through_bracketed(p(10.0, 7.0, 20.0), n, &mut d, 0.0, 1e-9).is_err());
    }

    /// The boss's foot on a plate whose top ends at x = 52, 4 from the boss: the foot first
    /// reaches that edge at its point nearest the axis, at size 4, not at either end.
    #[test]
    fn a_straight_border_is_first_reached_nearest_the_axis() {
        let c = p(52.0, 20.0, 14.0);
        let plate = side(plane(p(0.0, 0.0, 10.0), Z), c);
        let boss = side(cylinder(p(38.0, 20.0, 0.0), 10.0), c);
        let border = BorderCurve::Segment([p(52.0, 0.0, 10.0), p(52.0, 40.0, 10.0)]);
        let f = first_on_border(&plate, &boss, &border, None, 1e-9).unwrap();
        close(f.size, 4.0);
        assert!((f.at - p(52.0, 20.0, 10.0)).length() < 1e-12 && f.bound == 0.0);

        // convex: the top of a rim, a slot's side x = 5 from y = -6 to 6: farthest from the
        // axis, at its ends
        let c = p(5.0, 0.0, 17.0);
        let top = side(plane(p(0.0, 0.0, 20.0), Z), c);
        let rim = side(cylinder(p(0.0, 0.0, 0.0), 15.0), c);
        let slot = BorderCurve::Segment([p(5.0, -6.0, 20.0), p(5.0, 6.0, 20.0)]);
        let f = first_on_border(&top, &rim, &slot, None, 1e-9).unwrap();
        close(f.size, 15.0 - 61.0_f64.sqrt());

        // the ring on the plate, a border 25 from its axis at the nearest
        let c = p(30.0, 0.0, 5.0);
        let plate = side(plane(p(0.0, 0.0, 0.0), Z), c);
        let ring = side(
            Implicit::Torus {
                centre: p(0.0, 0.0, 5.0),
                axis: Z,
                major: 20.0,
                minor: 5.0,
            },
            c,
        );
        let line = BorderCurve::Segment([p(-30.0, 25.0, 0.0), p(30.0, 25.0, 0.0)]);
        let f = first_on_border(&plate, &ring, &line, None, 1e-9).unwrap();
        close(f.size, 1.25);
    }

    /// A slanted border reaching past the chain's start: beside the chain it is first reached
    /// where the chain's end section crosses it, not at its own nearer end.
    #[test]
    fn only_balls_beside_the_chain_count() {
        let c = p(5.0, 4.0, 16.0);
        let top = side(plane(p(0.0, 0.0, 20.0), Z), c);
        let front = side(plane(p(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)), c);
        let border = BorderCurve::Segment([p(-10.0, 10.0, 20.0), p(50.0, 30.0, 20.0)]);
        let free = first_on_border(&top, &front, &border, None, 1e-9).unwrap();
        close(free.size, 10.0);
        let reach = Reach {
            from: p(0.0, 0.0, 20.0),
            to: p(40.0, 0.0, 20.0),
        };
        let held = first_on_border(&top, &front, &border, Some(&reach), 1e-9).unwrap();
        close(held.size, 10.0 + 20.0 / 6.0);
    }

    /// A circle coaxial with both supports has one size all round; another circle is not
    /// sized.
    #[test]
    fn a_coaxial_circle_has_one_size() {
        let c = p(12.0, 0.0, 17.0);
        let top = side(plane(p(0.0, 0.0, 20.0), Z), c);
        let rim = side(cylinder(p(0.0, 0.0, 0.0), 15.0), c);
        let circle = BorderCurve::Circle {
            centre: p(0.0, 0.0, 20.0),
            axis: Z,
            through: p(0.0, 10.0, 20.0),
        };
        close(
            first_on_border(&top, &rim, &circle, None, 1e-9)
                .unwrap()
                .size,
            5.0,
        );
        let off = BorderCurve::Circle {
            centre: p(1.0, 0.0, 20.0),
            axis: Z,
            through: p(1.0, 10.0, 20.0),
        };
        assert_eq!(first_on_border(&top, &rim, &off, None, 1e-9), None);
    }

    /// Across a cylinder whose axis leans, the size along a straight border is not a function
    /// of one distance: it is bracketed, and holds the least of a fine check along it.
    #[test]
    fn a_leaning_axis_is_bracketed() {
        let axis = Vec3::new(1.0, 0.0, 1.0).length_and_unit().unwrap().1;
        let c = p(0.0, 12.0, 3.0);
        let plate = side(plane(p(0.0, 0.0, 0.0), Z), c);
        let leaning = side(
            Implicit::Cone {
                origin: p(0.0, 0.0, 0.0),
                axis,
                radius: 5.0,
                tan_angle: 0.0,
            },
            c,
        );
        let (a, b) = (p(-20.0, 12.0, 0.0), p(20.0, 12.0, 0.0));
        let f =
            first_on_border(&plate, &leaning, &BorderCurve::Segment([a, b]), None, 1e-9).unwrap();
        assert!(f.at != a && f.at != b, "{f:?}");
        let n = plate.normal(a).unwrap();
        // 40000 stations 0.001 apart: a grid's least is within f'' h^2 / 8 of the true one,
        // under 1e-6 for any f'' below 8 (here it is about 0.1)
        let least = (0..=40000)
            .filter_map(|i| size_through(a + (b - a) * (f64::from(i) / 40000.0), n, &leaning))
            .fold(f64::INFINITY, f64::min);
        assert!(
            f.size <= least + 1e-9 && least - f.size <= 1e-6,
            "{f:?} vs {least}"
        );
    }

    /// The bisection on the slope finds an interior least value.
    #[test]
    fn least_along_brackets_an_interior_least_value() {
        let f = |s: f64| Some((s - 0.3) * (s - 0.3) + 1.0);
        let Some(Least::Inside { s, r, spread }) = least_along(&f, [0.0, 1.0], 10.0, 1e-10)
        else {
            panic!("no interior least")
        };
        assert!((s - 0.3).abs() < 1e-6 && (r - 1.0).abs() < 1e-12 && spread < 1e-12);
        assert_eq!(
            least_along(&|s: f64| Some(s), [0.0, 1.0], 10.0, 1e-10),
            Some(Least::AtEnd)
        );
        assert_eq!(least_along(&|_: f64| None, [0.0, 1.0], 10.0, 1e-10), None);
    }

    /// The two long top edges of a box 30 wide: the bands meet at 15. Chains that are not
    /// parallel are not sized here.
    #[test]
    fn facing_bands_meet_halfway() {
        let c1 = p(20.0, 4.0, 16.0);
        let c2 = p(20.0, 26.0, 16.0);
        let top = plane(p(0.0, 0.0, 20.0), Z);
        let front = side(plane(p(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)), c1);
        let back = side(plane(p(0.0, 30.0, 0.0), Vec3::new(0.0, 1.0, 0.0)), c2);
        let (t1, t2) = (side(top, c1), side(top, c2));
        close(bands_meet([&t1, &t2], [&front, &back]).unwrap(), 15.0);
        let end = side(
            plane(p(40.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)),
            p(36.0, 4.0, 16.0),
        );
        assert_eq!(bands_meet([&t1, &t2], [&front, &end]), None);
    }

    /// Inside a cylinder or a sphere the offset collapses at its radius; outside, never.
    #[test]
    fn an_offset_collapses_at_the_radius_it_curves_by() {
        let inside = side(cylinder(p(0.0, 0.0, 0.0), 15.0), p(3.0, 0.0, 0.0));
        assert_eq!(collapse_size(&inside), Some(15.0));
        let outside = side(cylinder(p(0.0, 0.0, 0.0), 15.0), p(30.0, 0.0, 0.0));
        assert_eq!(collapse_size(&outside), None);
        let ball = side(
            Implicit::Sphere {
                centre: p(0.0, 0.0, 0.0),
                radius: 6.0,
            },
            p(1.0, 0.0, 0.0),
        );
        assert_eq!(collapse_size(&ball), Some(6.0));
    }

    /// 0R probe: a border that reaches the other support has a least size of 0, not the
    /// size at its far end.
    #[test]
    fn a_border_reaching_the_other_support_is_first_met_at_zero() {
        let c = p(5.0, 4.0, 16.0);
        let top = side(plane(p(0.0, 0.0, 20.0), Z), c);
        let front = side(plane(p(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)), c);
        for ends in [
            [p(10.0, -5.0, 20.0), p(10.0, 20.0, 20.0)],
            [p(0.0, 0.0, 20.0), p(0.0, 30.0, 20.0)],
        ] {
            let f = first_on_border(&top, &front, &BorderCurve::Segment(ends), None, 1e-9);
            assert_eq!(f.map(|f| f.size), Some(0.0), "{ends:?}");
        }
    }

    /// 0R probe: across a torus whose axis leans, the size along a straight border may dip
    /// more than once (its least, about 1.005 near x = -19.9, is not at an end): not sized.
    #[test]
    fn a_leaning_torus_is_not_sized() {
        let c = p(0.0, 0.0, 1.0);
        let plate = side(plane(p(0.0, 0.0, 0.0), Z), c);
        let axis = Vec3::new(-0.1, 0.0, 1.0).length_and_unit().unwrap().1;
        let ring = side(
            Implicit::Torus {
                centre: p(0.0, 0.0, 9.0),
                axis,
                major: 20.0,
                minor: 5.0,
            },
            c,
        );
        let border = BorderCurve::Segment([p(-25.0, 0.0, 0.0), p(40.0, 0.0, 0.0)]);
        assert_eq!(first_on_border(&plate, &ring, &border, None, 1e-9), None);
    }

    /// 0R probe: a ball whose centre lands on the other support's axis still touches it.
    #[test]
    fn a_root_on_the_other_support_s_axis_is_kept() {
        let inside = side(cylinder(p(0.0, 0.0, 0.0), 15.0), p(1.0, 0.0, 10.0));
        let size = size_through(p(0.0, 0.0, 20.0), Vec3::new(0.0, 0.0, -1.0), &inside);
        close(size.unwrap(), 15.0);
    }

    /// Facing planes 20 apart (`m . n = -1`): the ball between them is 10.
    #[test]
    fn facing_planes_size_at_half_their_gap() {
        let c = p(0.0, 0.0, 10.0);
        let top = side(plane(p(0.0, 0.0, 20.0), Z), c);
        let floor = side(plane(p(0.0, 0.0, 0.0), Z), c);
        through(&top, &floor, p(3.0, 4.0, 20.0), 10.0);
    }

    /// Inside a lying cylinder (axis x, radius 10) with its foot on the chord plane z = 5:
    /// `y^2 + (5 - r)^2 = (10 - r)^2`, so `r = (75 - y^2) / 10`, concave along a straight
    /// border and least at an end.
    #[test]
    fn inside_a_cylinder_the_least_is_at_an_end() {
        let c = p(0.0, 0.0, 2.0);
        let chord = side(plane(p(0.0, 0.0, 5.0), Z), c);
        let tube = side(
            Implicit::Cone {
                origin: p(0.0, 0.0, 0.0),
                axis: Vec3::new(1.0, 0.0, 0.0),
                radius: 10.0,
                tan_angle: 0.0,
            },
            c,
        );
        assert!(tube.sign < 0.0);
        let border = BorderCurve::Segment([p(-10.0, -6.0, 5.0), p(10.0, 4.0, 5.0)]);
        let f = first_on_border(&chord, &tube, &border, None, 1e-9).unwrap();
        close(f.size, 3.9);
        assert!(f.bound == 0.0 && (f.at - p(-10.0, -6.0, 5.0)).length() < 1e-12);
    }

    /// A reach whose chain the foot's normal is not square to: a centre need not lie in its
    /// foot's section, so the border is not sized.
    #[test]
    fn a_reach_off_square_is_not_sized() {
        let c = p(5.0, 4.0, 16.0);
        let top = side(plane(p(0.0, 0.0, 20.0), Z), c);
        let front = side(plane(p(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)), c);
        let border = BorderCurve::Segment([p(0.0, 10.0, 20.0), p(40.0, 10.0, 20.0)]);
        let tilted = Reach {
            from: p(0.0, 0.0, 20.0),
            to: p(40.0, 0.0, 30.0),
        };
        assert_eq!(
            first_on_border(&top, &front, &border, Some(&tilted), 1e-9),
            None
        );
    }

    // ------------------------------------------------------------------ from a plan

    fn face_on(b: &Brep, at: Point3, normal: Vec3) -> FaceId {
        b.face_list()
            .iter()
            .copied()
            .find(|&f| {
                let s = surface(b, f).unwrap().and_then(AnalyticSupport::of);
                matches!(s.map(|a| a.implicit()), Some(Implicit::Plane { origin, normal: n })
                    if (at - origin).dot(n).abs() < 1e-9 && n.cross(normal).length() < 1e-9)
            })
            .unwrap()
    }

    fn edge_through(k: &Kernel, b: &Brep, at: Point3) -> EdgeId {
        b.edge_list()
            .iter()
            .copied()
            .find(|&e| edge_closest_point(k, b, e, at).unwrap().closest.distance < 1e-9)
            .unwrap()
    }

    fn rail(a: Point3, b: Point3) -> Rail {
        Rail {
            curve: Curve::from(create_line_segment(a, b).unwrap()),
            range: [0.0, 1.0],
            pseudo_edge: None,
        }
    }

    fn event(id: u32, t: f64, kind: EventKind, resolution: Resolution) -> Event {
        Event {
            id: EventId(id),
            at: Place {
                t,
                point: p(t, 0.0, 20.0),
            },
            kind,
            source: EventSource::Trace,
            margin: 0.0,
            first_size: None,
            resolution,
        }
    }

    /// A round r 4 on a top edge of the 40 x 30 x 20 box, `y` its edge's side (0 or 30):
    /// one piece, an end at its start and `last` at its end.
    fn track(k: &Kernel, b: &Brep, id: u32, y: f64, last: EventKind) -> BlendTrack {
        let top = face_on(b, p(20.0, 15.0, 20.0), Z);
        let wall = face_on(b, p(20.0, y, 10.0), Vec3::new(0.0, 1.0, 0.0));
        let inward = if y == 0.0 { 4.0 } else { -4.0 };
        BlendTrack {
            id: TrackId(id),
            chain: Chain {
                edges: vec![ChainEdge {
                    edge: edge_through(k, b, p(20.0, y, 20.0)),
                    reversed: false,
                    t0: 0.0,
                    t1: 40.0,
                }],
                closed: false,
            },
            size: SizeLaw::Constant(4.0),
            section: SectionKind::Circle,
            pieces: vec![Piece {
                id: PieceId(0),
                spine: SpineRange { t0: 0.0, t1: 40.0 },
                support: [Support::Face { face: top }, Support::Face { face: wall }],
                across: [Vec::new(), Vec::new()],
                rails: [
                    rail(p(0.0, y + inward, 20.0), p(40.0, y + inward, 20.0)),
                    rail(p(0.0, y, 16.0), p(40.0, y, 16.0)),
                ],
                enclosure: Enclosure::Exact,
                ends: [EventId(0), EventId(1)],
                solver: None,
                geom: None,
            }],
            events: vec![
                event(
                    0,
                    0.0,
                    EventKind::End {
                        end: BlendEnd::OnEndFace,
                        vertex: None,
                        on: Vec::new(),
                        across: Vec::new(),
                    },
                    Resolution::Continues,
                ),
                event(
                    1,
                    40.0,
                    last,
                    Resolution::Refuses(NoRoomReason::RailLeavesFace),
                ),
            ],
        }
    }

    /// The front top edge's round: its top foot reaches the back edge, a rim, first at 30, and
    /// a split of the top face is no limit at all.
    #[test]
    fn a_switch_at_a_rim_is_sized_from_the_plan() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, p(0.0, 0.0, 0.0), 40.0, 30.0, 20.0).unwrap();
        let back_edge = edge_through(&k, &b, p(20.0, 30.0, 20.0));
        let back = face_on(&b, p(20.0, 30.0, 10.0), Vec3::new(0.0, 1.0, 0.0));
        let rim = EventKind::Switch {
            side: Side::A,
            border: Border::Convex {
                edge: back_edge,
                beyond: back,
            },
            choice: SwitchChoice::Stop,
        };
        let tracks = [track(&k, &b, 0, 0.0, rim)];
        let fit = first_size(&k, &b, &tracks, TrackId(0), EventId(1))
            .unwrap()
            .unwrap();
        close(fit.size, 30.0);
        assert_eq!(fit.edge, Some(edge_through(&k, &b, p(20.0, 0.0, 20.0))));
        assert_eq!(fit.kind, FitKind::Radius);
        let all = first_sizes(&k, &b, &tracks, TrackId(0)).unwrap();
        assert_eq!(all.len(), 1);

        let split = EventKind::Switch {
            side: Side::A,
            border: Border::Smooth {
                edge: back_edge,
                beyond: back,
                same_surface: true,
            },
            choice: SwitchChoice::Next,
        };
        let tracks = [track(&k, &b, 0, 0.0, split)];
        assert_eq!(
            first_size(&k, &b, &tracks, TrackId(0), EventId(1)).unwrap(),
            None
        );
        assert!(first_size(&k, &b, &tracks, TrackId(1), EventId(1)).is_err());
        assert!(first_size(&k, &b, &tracks, TrackId(0), EventId(9)).is_err());
    }

    /// The two long top edges' rounds meet on the top face at 15.
    #[test]
    fn a_meet_of_two_tracks_is_sized_from_the_plan() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, p(0.0, 0.0, 0.0), 40.0, 30.0, 20.0).unwrap();
        let top = face_on(&b, p(20.0, 15.0, 20.0), Z);
        let whole = SpineRange { t0: 0.0, t1: 40.0 };
        let meet = |other| EventKind::Meet {
            other: TrackId(other),
            on: top,
            range: whole,
            other_range: whole,
            contact: MeetContact::Overlap,
        };
        let tracks = [
            track(&k, &b, 0, 0.0, meet(1)),
            track(&k, &b, 1, 30.0, meet(0)),
        ];
        for id in [0, 1] {
            let fit = first_size(&k, &b, &tracks, TrackId(id), EventId(1))
                .unwrap()
                .unwrap();
            close(fit.size, 15.0);
        }
    }
}
