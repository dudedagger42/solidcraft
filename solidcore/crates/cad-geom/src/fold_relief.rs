//! The bend relief notches of a fold whose line lies on a step of the panel's outline.
//!
//! Not upstream (SolidCraft's fold on a sheet, the part that is plain geometry).
//!
//! Deviations: none (no upstream counterpart). No recursion.
//!
//! A bend takes a strip of the panel, half of it on either side of the line at its middle. Where
//! the line is a flap's root, that strip reaches past the corner where the outline steps in, into
//! the shoulder beside the flap. A notch beside the flap, as wide and as deep as the bend relief,
//! parts the two: the strip is then the flap's own width.

use std::f64::consts::PI;

use cad_values::{Loop2, Seg2, Vec2};

use crate::profile::{Loop2Geom, Seg2Geom};
use crate::vec_geom::Vec2Geom;

/// How far off the zone's lines (mm) a corner may lie and still be on them, not between them.
const ON_LINE: f64 = 1e-6;

/// The sine of the most a flap's side may lean and still run square to the fold's line, and of the
/// least two edges turn at a corner.
const SQUARE: f64 = 1e-6;

/// A fold's bend zone on a flat panel, in the panel's chart: the strip from the line
/// `x · across = start` to `width` further along `across`, and the fold's line as drawn.
#[derive(Clone, Copy, Debug)]
pub struct FoldZone {
    /// The unit vector across the fold's line, toward the side that folds.
    pub across: Vec2,
    /// Where the zone starts along `across`.
    pub start: f64,
    /// How wide the zone is.
    pub width: f64,
    /// The drawn line's two ends, in either order.
    pub line: [Vec2; 2],
}

/// The bend relief to cut: a slot `width` wide that reaches `depth` past the bend, its inner end a
/// half round when `round`.
#[derive(Clone, Copy, Debug)]
pub struct ReliefSlot {
    /// How wide it is along the fold's line.
    pub width: f64,
    /// How far past the bend zone it reaches into the shoulder's side.
    pub depth: f64,
    /// Whether its inner end is a half round. Such a slot reaches at least half its width past the
    /// zone, so that its sides are straight all along the bend.
    pub round: bool,
}

/// A notch beside one end of a flap (see [`step_notches`]).
#[derive(Clone, Debug)]
pub struct StepNotch {
    /// What is cut from the panel, counter-clockwise.
    pub cut: Loop2,
    /// The part of the zone beside the flap past the step's corner, as wide as the notch: open air
    /// at a plain step. Material here belongs to something else, which the notch would cut into.
    pub past: Loop2,
    /// The zone between the drawn line's end and the notch, where the line stops short of it. The
    /// notch is this flap's own only if the panel fills it: past a gap the step is another flap's.
    pub between: Option<Loop2>,
    across: Vec2,
    along_line: (f64, f64),
    across_line: (f64, f64),
}

impl StepNotch {
    /// Whether the straight stretch from `a` to `b` runs through the notch, or within `reach` of its
    /// box, by more than `tol`: touching its rim is not enough.
    #[must_use]
    pub fn reaches(&self, a: Vec2, b: Vec2, reach: f64, tol: f64) -> bool {
        let u = self.across.perp();
        let mut stretch = (0.0_f64, 1.0_f64);
        for (way, (lo, hi)) in [(u, self.along_line), (self.across, self.across_line)] {
            let (lo, hi) = (lo - reach + tol, hi + reach - tol);
            let (from, step) = (a.dot(way), (b - a).dot(way));
            if step == 0.0 {
                if from <= lo || from >= hi {
                    return false;
                }
                continue;
            }
            let (p, q) = ((lo - from) / step, (hi - from) / step);
            stretch = (stretch.0.max(p.min(q)), stretch.1.min(p.max(q)));
        }
        stretch.0 < stretch.1
    }
}

/// The notches that part a flap from the shoulders beside it where its fold's `zone` reaches a
/// corner at which `outline` steps in: one at each end of the drawn line with such a corner, at the
/// one nearest that end. The flap's side must run square to the line at the corner, and the
/// shoulder leave it at 45° or less to the line, never past the corner on the flap's side; at any
/// other corner there is none.
#[must_use]
pub fn step_notches(
    outline: &Loop2,
    zone: &FoldZone,
    relief: &ReliefSlot,
    tol: f64,
) -> Vec<StepNotch> {
    let n = zone.across;
    let u = n.perp();
    let [p, q] = zone.line.map(|end| end.dot(u));
    let drawn = (p.min(q), p.max(q));
    // The nearest corner past each end of the drawn line: where it lies along the line, how deep
    // in the zone, and whether the flap is on the side that folds.
    let mut ends: [Option<(f64, f64, bool)>; 2] = [None, None];
    for (before, after) in outline.ccw().joints() {
        let (way_in, way_out) = (before.end_tangent(), after.start_tangent());
        // Round a counter-clockwise outline the material turns in at a turn to the right.
        if way_in.cross(way_out) >= -SQUARE {
            continue;
        }
        let corner = after.start();
        let deep = corner.dot(n) - zone.start;
        if deep <= ON_LINE || deep >= zone.width - ON_LINE {
            continue;
        }
        let back = way_in * -1.0;
        for (side, shoulder) in [(back, way_out), (way_out, back)] {
            let folds = side.dot(n) > 0.0;
            let past = if folds {
                shoulder.dot(n)
            } else {
                -shoulder.dot(n)
            };
            if side.dot(u).abs() > SQUARE
                || past > SQUARE
                || shoulder.dot(u).abs() < shoulder.dot(n).abs()
            {
                continue;
            }
            let at = corner.dot(u);
            let [low, high] = &mut ends;
            if shoulder.dot(u) > 0.0 {
                if at >= drawn.1 - tol && high.is_none_or(|(x, ..)| at < x) {
                    *high = Some((at, deep, folds));
                }
            } else if at <= drawn.0 + tol && low.is_none_or(|(x, ..)| at > x) {
                *low = Some((at, deep, folds));
            }
        }
    }
    let half = relief.width / 2.0;
    let depth = if relief.round {
        relief.depth.max(half)
    } else {
        relief.depth.max(0.0)
    };
    let at = |x: f64, y: f64| u * x + n * y;
    let rectangle = |(x0, x1): (f64, f64), (y0, y1): (f64, f64)| {
        Loop2::polygon(&[at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)]).ccw()
    };
    let (start, end) = (zone.start, zone.start + zone.width);
    ends.into_iter()
        .zip([(-1.0, drawn.0), (1.0, drawn.1)])
        .filter_map(|(found, (out, stop))| {
            let (corner, deep, folds) = found?;
            let far = corner + out * relief.width;
            let along_line = (corner.min(far), corner.max(far));
            // The shoulder lies on the side the flap doesn't: the notch reaches past the zone there.
            let (across_line, open) = if folds {
                ((start - depth, end), (start + deep, end))
            } else {
                ((start, end + depth), (start, start + deep))
            };
            let cut = if relief.round {
                // The half round's centre, its two ends on the slot's sides, and the slot's mouth.
                let (centre, mouth) = if folds {
                    (across_line.0 + half, end)
                } else {
                    (across_line.1 - half, start)
                };
                let (x0, x1) = along_line;
                // A quarter turn counter-clockwise from `u` is against `across`.
                let sweep = if folds { PI } else { -PI };
                Loop2 {
                    segs: vec![
                        Seg2::Arc {
                            center: at(f64::midpoint(x0, x1), centre),
                            radius: half,
                            start: u.angle(),
                            sweep,
                        },
                        Seg2::Line {
                            a: at(x0, centre),
                            b: at(x0, mouth),
                        },
                        Seg2::Line {
                            a: at(x0, mouth),
                            b: at(x1, mouth),
                        },
                        Seg2::Line {
                            a: at(x1, mouth),
                            b: at(x1, centre),
                        },
                    ],
                }
                .ccw()
            } else {
                rectangle(along_line, across_line)
            };
            Some(StepNotch {
                cut,
                past: rectangle(along_line, open),
                between: (out * (corner - stop) > tol)
                    .then(|| rectangle((stop, corner), (start, end))),
                across: n,
                along_line,
                across_line,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLOT: ReliefSlot = ReliefSlot {
        width: 2.0,
        depth: 1.0,
        round: false,
    };

    /// A 100 x 60 plate with a flap 40 wide on its right edge, y 10 to 50, and the zone of a bend
    /// 1.6 wide on the flap's root, x = 100.
    fn plate() -> (Loop2, FoldZone) {
        let v = Vec2::new;
        let outline = Loop2::polygon(&[
            v(0.0, 0.0),
            v(100.0, 0.0),
            v(100.0, 10.0),
            v(140.0, 10.0),
            v(140.0, 50.0),
            v(100.0, 50.0),
            v(100.0, 60.0),
            v(0.0, 60.0),
        ]);
        let zone = FoldZone {
            across: Vec2::X,
            start: 99.2,
            width: 1.6,
            line: [Vec2::new(100.0, 10.0), Vec2::new(100.0, 50.0)],
        };
        (outline, zone)
    }

    /// The least and the greatest x and y of a loop, read off a fine polyline of it.
    fn bounds(l: &Loop2) -> [f64; 4] {
        l.polyline(1e-7).iter().fold(
            [
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ],
            |[x0, x1, y0, y1], p| [x0.min(p.x), x1.max(p.x), y0.min(p.y), y1.max(p.y)],
        )
    }

    fn near(got: [f64; 4], want: [f64; 4]) -> bool {
        got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5)
    }

    #[test]
    fn a_flaps_root_takes_a_notch_at_each_end() {
        let (outline, zone) = plate();
        for outline in [outline.clone(), outline.reversed()] {
            let notches = step_notches(&outline, &zone, &SLOT, 1e-6);
            let [low, high] = notches.as_slice() else {
                panic!("two notches: {notches:?}");
            };
            assert!(
                near(bounds(&low.cut), [98.2, 100.8, 8.0, 10.0]),
                "{:?}",
                low.cut
            );
            assert!(
                near(bounds(&high.cut), [98.2, 100.8, 50.0, 52.0]),
                "{:?}",
                high.cut
            );
            assert!(
                near(bounds(&low.past), [100.0, 100.8, 8.0, 10.0]),
                "{:?}",
                low.past
            );
            assert!(low.between.is_none() && high.between.is_none());
            assert!(low.cut.is_ccw() && high.cut.is_ccw());
        }
    }

    /// The flap stays and the plate folds: the shoulders lie past the zone, and so do the notches.
    #[test]
    fn a_shoulder_on_the_side_that_folds_is_notched_past_the_zone() {
        let (outline, mut zone) = plate();
        zone.across = Vec2::new(-1.0, 0.0);
        zone.start = -100.8;
        for round in [false, true] {
            let slot = ReliefSlot { round, ..SLOT };
            let notches = step_notches(&outline, &zone, &slot, 1e-6);
            assert_eq!(notches.len(), 2, "{notches:?}");
            assert!(
                notches
                    .iter()
                    .any(|k| near(bounds(&k.cut), [98.2, 100.8, 8.0, 10.0])),
                "{notches:?}"
            );
        }
    }

    /// A round slot's area is the square one's less what the half round leaves in its corners,
    /// (2 - π/2) r². One too shallow for its half round is cut as deep as the half round needs.
    #[test]
    fn a_round_slot_ends_in_a_half_round_past_the_bend() {
        let (outline, zone) = plate();
        for (depth, reach) in [(1.0, 1.0), (0.2, 1.0), (3.0, 3.0)] {
            let slot = ReliefSlot {
                depth,
                round: true,
                ..SLOT
            };
            let notches = step_notches(&outline, &zone, &slot, 1e-6);
            assert_eq!(notches.len(), 2);
            for k in &notches {
                let want = 2.0 * (1.6 + reach) - (2.0 - PI / 2.0);
                assert!(k.cut.is_closed(1e-9));
                assert!(
                    (k.cut.signed_area() - want).abs() < 1e-9,
                    "{} vs {want}",
                    k.cut.signed_area()
                );
                assert!((bounds(&k.cut)[0] - (99.2 - reach)).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn a_flap_flush_with_one_side_is_notched_at_the_other_only() {
        let v = Vec2::new;
        let outline = Loop2::polygon(&[
            v(0.0, 0.0),
            v(140.0, 0.0),
            v(140.0, 50.0),
            v(100.0, 50.0),
            v(100.0, 60.0),
            v(0.0, 60.0),
        ]);
        let mut zone = plate().1;
        zone.line = [Vec2::new(100.0, 50.0), Vec2::new(100.0, 0.0)];
        let notches = step_notches(&outline, &zone, &SLOT, 1e-6);
        assert_eq!(notches.len(), 1, "{notches:?}");
        assert!(near(bounds(&notches[0].cut), [98.2, 100.8, 50.0, 52.0]));
    }

    /// No step: a line drawn on past the corners, a zone clear of them, a side that flares, and a
    /// shoulder that rises past the corner.
    #[test]
    fn other_corners_take_no_notch() {
        let (outline, zone) = plate();
        let across = |a: f64, b: f64| [Vec2::new(100.0, a), Vec2::new(100.0, b)];
        let none =
            |outline: &Loop2, zone: &FoldZone| step_notches(outline, zone, &SLOT, 1e-6).is_empty();
        assert!(none(
            &outline,
            &FoldZone {
                line: across(5.0, 55.0),
                ..zone
            }
        ));
        assert!(none(
            &outline,
            &FoldZone {
                start: 100.0,
                ..zone
            }
        ));
        let v = Vec2::new;
        let flared = Loop2::polygon(&[
            v(0.0, 0.0),
            v(100.0, 0.0),
            v(140.0, -4.0),
            v(140.0, 60.0),
            v(0.0, 60.0),
        ]);
        let wide = FoldZone {
            line: across(0.0, 60.0),
            ..zone
        };
        assert!(none(&flared, &wide));
        let rising = Loop2::polygon(&[
            v(0.0, 0.0),
            v(103.0, 0.0),
            v(100.0, 10.0),
            v(140.0, 10.0),
            v(140.0, 60.0),
            v(0.0, 60.0),
        ]);
        let one = FoldZone {
            line: across(10.0, 60.0),
            ..zone
        };
        assert!(none(&rising, &one));
    }

    #[test]
    fn a_stretch_reaches_a_notch_only_through_its_inside() {
        let (outline, zone) = plate();
        let notches = step_notches(&outline, &zone, &SLOT, 1e-6);
        let low = &notches[0];
        let v = Vec2::new;
        assert!(low.reaches(v(100.0, 0.0), v(100.0, 10.0), 0.0, 1e-6));
        assert!(!low.reaches(v(100.0, 0.0), v(100.0, 8.0), 0.0, 1e-6));
        assert!(!low.reaches(v(98.2, 0.0), v(98.2, 20.0), 0.0, 1e-6));
        assert!(low.reaches(v(97.0, 7.5), v(101.0, 11.0), 0.0, 1e-6));
        assert!(!low.reaches(v(90.0, 9.0), v(98.0, 9.0), 0.0, 1e-6));
        // A line 0.25 below the notch, as a bend's anchor lies beside the strip the bend takes.
        assert!(!low.reaches(v(0.0, 7.75), v(100.0, 7.75), 0.2, 1e-6));
        assert!(low.reaches(v(0.0, 7.75), v(100.0, 7.75), 0.3, 1e-6));
    }

    /// A line drawn short of the corners: the zone between each of its ends and the notch.
    #[test]
    fn a_line_short_of_the_step_names_the_stretch_between() {
        let (outline, mut zone) = plate();
        zone.line = [Vec2::new(100.0, 45.0), Vec2::new(100.0, 12.0)];
        let notches = step_notches(&outline, &zone, &SLOT, 1e-6);
        assert_eq!(notches.len(), 2, "{notches:?}");
        for (notch, want) in notches
            .iter()
            .zip([[99.2, 100.8, 10.0, 12.0], [99.2, 100.8, 45.0, 50.0]])
        {
            let between = notch
                .between
                .as_ref()
                .expect("the line stops short of the corner");
            assert!(near(bounds(between), want), "{between:?}");
        }
    }
}
