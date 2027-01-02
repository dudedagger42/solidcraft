//! Whether one of a few directions parts two sets of points: a quick look before an exact one; and
//! where two flat pieces that lie nearly in one plane meet.

use cad_values::Vec3;

use crate::values::Aabb3;
use crate::vec_geom::Vec3Geom as _;

/// Whether one of `ways` parts the points `p` from the points `q`, and so their convex hulls:
/// along it, all of one set lies past all of the other but for at most `overlap` (mm). A way may
/// have any length. An empty set is parted from any other; a way with no length, or with a number
/// that is not finite in it or in a point, parts nothing.
#[must_use]
pub fn parted(p: &[Vec3], q: &[Vec3], ways: &[Vec3], overlap: f64) -> bool {
    if p.is_empty() || q.is_empty() {
        return true;
    }
    ways.iter().any(|way| {
        let reach = |points: &[Vec3]| {
            points
                .iter()
                .map(|x| x.dot(*way))
                .try_fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), at| {
                    at.is_finite().then_some((lo.min(at), hi.max(at)))
                })
        };
        let (Some((p_lo, p_hi)), Some((q_lo, q_hi))) = (reach(p), reach(q)) else {
            return false;
        };
        let length = way.len();
        length > 0.0 && (p_hi - q_lo).min(q_hi - p_lo) <= overlap * length
    })
}

/// Where the flat convex polygons `p` and `q` (their corners in order, either way round) meet, if
/// their planes are at most `angle` radians apart: the middle of the part of `q` that lies over `p`,
/// more than `tol` inside its sides, and within `tol` of its plane. `None` where there is none, as
/// for two that share a side or a corner and lie beside each other, and for a polygon without an area.
#[must_use]
pub fn flat_pieces_meet(p: &[Vec3], q: &[Vec3], angle: f64, tol: f64) -> Option<Vec3> {
    let sides = |c: &[Vec3]| -> Vec<(Vec3, Vec3)> {
        let next = c.iter().cycle().skip(1);
        c.iter().zip(next).map(|(a, b)| (*a, *b)).collect()
    };
    let normal = |c: &[Vec3]| {
        let from = *c.first()?;
        let sum = |s: Vec3, (a, b): (Vec3, Vec3)| s + (a - from).cross(b - from);
        sides(c).into_iter().fold(Vec3::ZERO, sum).normalized()
    };
    let (up, other) = (normal(p)?, normal(q)?);
    if up.dot(other).abs() < crate::det::cos(angle) {
        return None;
    }
    // The part of the polygon `c` where `height` is not negative.
    let kept = |c: &[Vec3], height: &dyn Fn(Vec3) -> f64| -> Vec<Vec3> {
        let mut out = Vec::new();
        for (a, b) in sides(c) {
            let (h, k) = (height(a), height(b));
            if h >= 0.0 {
                out.push(a);
            }
            if (h >= 0.0) != (k >= 0.0) {
                out.push(a + (b - a) * (h / (h - k)));
            }
        }
        out
    };
    let mut over = q.to_vec();
    for (a, b) in sides(p) {
        let Some(inward) = up.cross(b - a).normalized() else {
            continue;
        };
        over = kept(&over, &|x| (x - a).dot(inward) - tol);
    }
    let on = *p.first()?;
    over = kept(&over, &|x| tol - (x - on).dot(up));
    over = kept(&over, &|x| tol + (x - on).dot(up));
    let count = u32::try_from(over.len()).ok().filter(|n| *n > 0)?;
    Some(over.into_iter().fold(Vec3::ZERO, |s, x| s + x) * (1.0 / f64::from(count)))
}

/// Where two of the `pieces` meet as [`flat_pieces_meet`] says, each the corners of a convex polygon
/// in order: the first such place. A piece whose corners lie more than `tol` off one plane is left out.
#[must_use]
pub fn flat_pieces_crossing(pieces: &[Vec<Vec3>], angle: f64, tol: f64) -> Option<Vec3> {
    let flat = |c: &&Vec<Vec3>| {
        let &[a, b, d, ..] = c.as_slice() else {
            return false;
        };
        let up = (b - a).cross(d - a).normalized();
        up.is_some_and(|up| c.iter().all(|x| (*x - a).dot(up).abs() <= tol))
    };
    let boxed = |c: &Vec<Vec3>| c.iter().copied().collect::<Aabb3>().inflated(tol);
    let flats: Vec<(Aabb3, &Vec<Vec3>)> =
        pieces.iter().filter(flat).map(|c| (boxed(c), c)).collect();
    flats.iter().enumerate().find_map(|(i, (own, p))| {
        let mut near = flats.iter().take(i).filter(|(other, _)| own.meets(other));
        near.find_map(|(_, q)| flat_pieces_meet(p, q, angle, tol))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// The corners of a 1 mm cube at `at`.
    fn cube(at: Vec3) -> Vec<Vec3> {
        (0..8)
            .map(|k| {
                at + v(
                    f64::from(k & 1),
                    f64::from(k >> 1 & 1),
                    f64::from(k >> 2 & 1),
                )
            })
            .collect()
    }

    #[test]
    fn a_way_parts_two_cubes_only_where_a_gap_or_a_touch_lies_across_it() {
        let ways = [v(1.0, 0.0, 0.0)];
        assert!(parted(
            &cube(Vec3::ZERO),
            &cube(v(1.5, 0.0, 0.0)),
            &ways,
            0.0
        ));
        // Face on face, and either way round.
        assert!(parted(
            &cube(Vec3::ZERO),
            &cube(v(1.0, 0.0, 0.0)),
            &ways,
            0.0
        ));
        assert!(parted(
            &cube(v(1.0, 0.0, 0.0)),
            &cube(Vec3::ZERO),
            &ways,
            0.0
        ));
        // Apart along y only: the way along x does not say so, one along y does.
        assert!(!parted(
            &cube(Vec3::ZERO),
            &cube(v(0.0, 5.0, 0.0)),
            &ways,
            0.0
        ));
        assert!(parted(
            &cube(Vec3::ZERO),
            &cube(v(0.0, 5.0, 0.0)),
            &[v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0)],
            0.0
        ));
        assert!(!parted(
            &cube(Vec3::ZERO),
            &cube(v(0.5, 0.5, 0.5)),
            &[v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(1.0, 1.0, 1.0)],
            0.0
        ));
    }

    #[test]
    fn the_allowance_is_in_mm_whatever_the_way_s_length() {
        for length in [1e-3, 1.0, 1e3] {
            let ways = [v(length, 0.0, 0.0)];
            assert!(
                parted(&cube(Vec3::ZERO), &cube(v(0.99, 0.0, 0.0)), &ways, 0.02),
                "{length}"
            );
            assert!(
                !parted(&cube(Vec3::ZERO), &cube(v(0.97, 0.0, 0.0)), &ways, 0.02),
                "{length}"
            );
        }
    }

    #[test]
    fn nothing_to_measure_parts_as_said() {
        let way = [v(1.0, 0.0, 0.0)];
        assert!(parted(&[], &cube(Vec3::ZERO), &way, 0.0));
        assert!(!parted(
            &cube(Vec3::ZERO),
            &cube(v(9.0, 0.0, 0.0)),
            &[Vec3::ZERO],
            0.0
        ));
        assert!(!parted(
            &cube(Vec3::ZERO),
            &cube(v(9.0, 0.0, 0.0)),
            &[v(f64::NAN, 0.0, 0.0)],
            0.0
        ));
        assert!(!parted(
            &cube(Vec3::ZERO),
            &[v(9.0, 0.0, 0.0), v(f64::INFINITY, 0.0, 0.0)],
            &way,
            0.0
        ));
    }

    /// A rectangle 20 long from y = 0, from x = `from` to `to`, its height `rise` per mm of x from
    /// `from` on.
    fn strip(from: f64, to: f64, rise: f64) -> Vec<Vec3> {
        let z = (to - from).abs() * rise;
        vec![
            v(from, 0.0, 0.0),
            v(from, 20.0, 0.0),
            v(to, 20.0, z),
            v(to, 0.0, z),
        ]
    }

    #[test]
    fn flat_pieces_nearly_in_one_plane_meet_where_they_overlap() {
        let (angle, tol) = (0.04, 1e-6);
        // From 0 and from 5 towards each other, in one plane and rising by a hundredth.
        for rise in [0.0, 0.01] {
            let at = flat_pieces_meet(&strip(0.0, 3.0, rise), &strip(5.0, 2.0, rise), angle, tol);
            let at = at.expect("they overlap from 2 to 3");
            assert!(at.dist(v(2.5, 10.0, 2.5 * rise)) < 1e-3, "{rise}: {at:?}");
            // Turned over, and with the corners the other way round.
            let mut back = strip(5.0, 2.0, rise);
            back.reverse();
            assert!(flat_pieces_meet(&back, &strip(0.0, 3.0, rise), angle, tol).is_some());
            // Too short to reach each other, and side by side on one line.
            for to in [2.0, 2.5] {
                let (a, b) = (strip(0.0, to, rise), strip(5.0, 5.0 - to, rise));
                assert_eq!(flat_pieces_meet(&a, &b, angle, tol), None, "{rise}, {to}");
            }
        }
        // One over the other, and one that stands on it: the last is for the exact check.
        let over: Vec<Vec3> = strip(5.0, 2.0, 0.0)
            .iter()
            .map(|p| *p + v(0.0, 0.0, 1.0))
            .collect();
        assert_eq!(
            flat_pieces_meet(&strip(0.0, 3.0, 0.0), &over, angle, tol),
            None
        );
        assert_eq!(
            flat_pieces_meet(&strip(0.0, 3.0, 0.0), &strip(2.0, 3.0, 1.0), angle, tol),
            None
        );
        assert_eq!(flat_pieces_meet(&[], &over, angle, tol), None);
        // Of several pieces the two that meet, wherever they stand; a twisted one is not looked at.
        let (a, b) = (strip(0.0, 3.0, 0.0), strip(5.0, 2.0, 0.0));
        let all = [over.clone(), a.clone(), strip(30.0, 40.0, 0.0), b.clone()];
        let at = flat_pieces_crossing(&all, angle, tol).expect("the second and the last");
        assert!(at.dist(v(2.5, 10.0, 0.0)) < 1e-3, "{at:?}");
        assert_eq!(flat_pieces_crossing(&all[..3], angle, tol), None);
        let mut twisted = b;
        twisted[2].z = 0.1;
        assert_eq!(flat_pieces_crossing(&[a, twisted], angle, tol), None);
    }
}
