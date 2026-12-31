//! How two sheet-metal flanges meet when one stands square and the other does not, and where the
//! sheet's corner lies past a bend.
//!
//! Not upstream (SolidCraft's sheet corner, the part that is plain geometry).
//!
//! Deviations: none (no upstream counterpart). No recursion.

use cad_values::{Seg2, Vec2};

use crate::vec_geom::Vec2Geom;

/// Sine of the angle between the meeting line `m` and the bend `dir`, in one panel's flat
/// chart. `dir` is a unit vector, as a bend's direction is. `None` when `m` has no length.
#[must_use]
pub fn meeting_lean(m: Vec2, dir: Vec2) -> Option<f64> {
    m.normalized().map(|u| u.cross(dir).abs())
}

/// How far back along a straight edge the corner of the sheet lies, from the edge's end `end` =
/// (its point, the unit way the edge runs in from there), where that end lies in the band of a bend
/// that stands inside the sheet's outline: 0 where the end is the corner itself. `sharp` is the
/// bend's line on the panel (its start, unit way and length), `inward` the unit way from it into the
/// panel, and `band` how deep the bend's band runs in from it and how far out from it the outline
/// may lie. `None` where the end lies in no such band, or where no straight side of `outline` runs
/// along the bend outside its line.
#[must_use]
pub fn way_back_to_corner(
    end: (Vec2, Vec2),
    sharp: (Vec2, Vec2, f64),
    inward: Vec2,
    band: (f64, f64),
    outline: &[Seg2],
    tol: f64,
) -> Option<f64> {
    let ((p, into), (origin, dir, length)) = (end, sharp);
    let lean = into.dot(inward);
    let (along, deep) = ((p - origin).dot(dir), (p - origin).dot(inward));
    if !(lean > tol && along >= -tol && along <= length + tol && deep <= band.0 + tol) {
        return None;
    }
    // How far out from the bend's line the side of the outline it stands on lies.
    let out = outline
        .iter()
        .filter_map(|s| match *s {
            Seg2::Line { a, b } => Some((a - origin, b - origin)),
            _ => None,
        })
        .filter(|(a, b)| (a.dot(inward) - b.dot(inward)).abs() <= tol)
        .filter(|(a, b)| {
            let (a, b) = (a.dot(dir), b.dot(dir));
            a.max(b).min(length) - a.min(b).max(0.0) > tol
        })
        .map(|(a, _)| -a.dot(inward))
        .filter(|out| *out > tol && *out <= band.1 + tol)
        .fold(0.0, f64::max);
    (out > 0.0 && deep >= -out - tol).then(|| (deep + out).max(0.0) / lean)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plate 60 deep whose bend stands 2 inside its far side, y = 60, and runs 4 deep from
    /// there: the band is y = 56 to 60, its line y = 58.
    #[test]
    fn the_corner_lies_where_the_edge_meets_the_side_the_bend_stands_on() {
        let v = Vec2::new;
        let side = |y: f64| {
            [Seg2::Line {
                a: v(90.0, y),
                b: v(0.0, y),
            }]
        };
        let sharp = (v(90.0, 58.0), v(-1.0, 0.0), 90.0);
        let back = |p: Vec2, into: Vec2, outline: &[Seg2]| {
            way_back_to_corner((p, into), sharp, v(0.0, -1.0), (2.0, 2.0), outline, 1e-6)
        };
        let near = |got: Option<f64>, want: f64| {
            assert!(
                got.is_some_and(|x| (x - want).abs() < 1e-9),
                "{got:?}, not {want}"
            );
        };
        // Cut off at a slant, 3 across for 4 in: the edge ends where the band starts.
        let slant = v(0.6, -0.8);
        near(back(v(50.0, 56.0), slant, &side(60.0)), 5.0);
        // On the bend's line, and at the corner itself.
        near(back(v(50.0, 58.0), slant, &side(60.0)), 2.5);
        near(back(v(50.0, 60.0), slant, &side(60.0)), 0.0);
        // The bend stands on the side itself, or the side is no side of this bend.
        assert!(back(v(50.0, 56.0), slant, &side(58.0)).is_none());
        assert!(back(v(50.0, 56.0), slant, &side(70.0)).is_none());
        // Past the bend's end, short of its band, and an edge that runs out across the band.
        assert!(back(v(95.0, 56.0), slant, &side(60.0)).is_none());
        assert!(back(v(50.0, 50.0), slant, &side(60.0)).is_none());
        assert!(back(v(50.0, 56.0), v(0.0, 1.0), &side(60.0)).is_none());
    }

    #[test]
    fn a_meeting_line_square_to_a_unit_bend_leans_by_one() {
        let square = meeting_lean(Vec2::new(0.0, 2.0), Vec2::X).expect("a line has a lean");
        assert!((square - 1.0).abs() < 1e-12, "{square}");
        // 45° off the bend: the sine is 1/√2.
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let slant = meeting_lean(Vec2::new(1.0, 1.0), Vec2::X).expect("a line has a lean");
        assert!((slant - half).abs() < 1e-12, "{slant}");
        assert!(meeting_lean(Vec2::ZERO, Vec2::X).is_none());
    }
}
