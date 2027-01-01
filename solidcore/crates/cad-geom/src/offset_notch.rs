//! Offsets of an outline whose copies close over a notch: a slot narrower than twice the distance,
//! offset outward, or a tab that narrow, offset inward. [`closed_notch`] proposes the lines that
//! get no copy, [`notch_corner`] is where the copies beside them meet, and [`is_whole_offset`]
//! compares what comes out with the exact boundary, so that no part of an offset is lost or made up.

use cad_values::{Seg2, Vec2};

use crate::sketch::{
    line_copy, line_meets_circle, runs_along, seg_hull, seg_point_at, seg_polyline,
};
use crate::vec_geom::Vec2Geom;

/// The most lines [`closed_notch`] looks for in one notch.
const NOTCH_LINES: usize = 64;
/// The most pieces of an outline [`is_whole_offset`] checks.
const MOST_PIECES: usize = 1000;
/// Copies this near one line, in mm, run on in it.
const IN_LINE: f64 = 1e-6;
/// How far off a copy, in mm, its outer side is looked at. Two copies that only touch have nothing
/// between them there.
const BESIDE: f64 = 2e-6;
/// Shorter pieces of a copy than this, in mm, are rounding.
const SPECK: f64 = 1e-5;

/// A line from its start to its end.
type Line = [Vec2; 2];

fn copy_of([a, b]: Line, distance: f64) -> Option<Line> {
    line_copy(a, b, distance).map(|(a, b)| [a, b])
}

fn way(line: Line) -> Option<Vec2> {
    (line[1] - line[0]).normalized()
}

/// Whether the lines `x` and `y` run the same way along one line.
pub fn runs_on_in_line(x: Line, y: Line) -> bool {
    let (Some(d), Some(e)) = (way(x), way(y)) else {
        return false;
    };
    let off = |p: Vec2| d.cross(p - x[0]).abs();
    d.dot(e) > 0.0 && off(y[0]) <= IN_LINE && off(y[1]) <= IN_LINE
}

/// Where the line `x` ends and `y` starts when both are carried on until they meet: their
/// crossing, or the end of `x` where `y` runs on in line with it. `None` for other parallel lines.
fn joint(x: Line, y: Line) -> Option<Vec2> {
    if runs_on_in_line(x, y) {
        return Some(x[1]);
    }
    let (d, e) = (way(x)?, way(y)?);
    let across = d.cross(e);
    if across.abs() <= 1e-6 {
        return None;
    }
    let at = x[0] + d * ((y[0] - x[0]).cross(e) / across);
    at.is_finite().then_some(at)
}

/// Whether the lines `x` and `y`, carried on, cross: not when they are parallel within rounding, as
/// the sides of a slot placed by a solve are.
pub fn lines_cross(x: Line, y: Line) -> bool {
    !runs_on_in_line(x, y) && joint(x, y).is_some()
}

/// Whether an outline that runs along `x` and then `y` turns back on itself between them: the two
/// run opposite ways, parallel within rounding. Their copies, one on either side, meet nowhere,
/// though rounding can make them cross far away.
pub fn turns_back(x: Line, y: Line) -> bool {
    way(x)
        .zip(way(y))
        .is_some_and(|(d, e)| d.dot(e) < 0.0 && d.cross(e).abs() <= 1e-6)
}

/// Where the copies of the lines `before` and `after` a closed notch meet, `distance` to the left
/// of the way the outline runs (negative: right). It says nothing about whether the notch is
/// closed: that is for [`is_whole_offset`].
pub fn notch_corner(before: Line, after: Line, distance: f64) -> Option<Vec2> {
    joint(copy_of(before, distance)?, copy_of(after, distance)?)
}

/// A notch the copies of an outline's lines may close over, `distance` to the left of the way it
/// runs (negative: right): the lines before and after it, by their places in `lines`. Each of
/// `lines` runs from its start to its end; `None` is a piece that is no line, or is to stay. The
/// notch is two lines or more with one among them whose copy its neighbours have run over, and the
/// copies of the lines beside it meet before the notch would turn them away. The shortest such run
/// comes first. Where that keeps no more of a line beside it than the tip of its corner, the run
/// with that line too goes before it: on a ridge, one side of a slot would else stay as a small
/// horn. A closed outline keeps three pieces, an open one two. The offset without the notch still
/// has to be checked ([`is_whole_offset`]).
pub fn closed_notch(lines: &[Option<Line>], closed: bool, distance: f64) -> Option<(usize, usize)> {
    let n = lines.len();
    let longest = n.checked_sub(if closed { 3 } else { 2 })?.min(NOTCH_LINES);
    let copies: Vec<Option<Line>> = lines
        .iter()
        .map(|line| line.and_then(|line| copy_of(line, distance)))
        .collect();
    let copy = |k: usize| copies.get(k).copied().flatten();
    // The place `by` pieces after `k`, round a closed outline.
    let after = |k: usize, by: usize| {
        if closed {
            Some((k + by) % n)
        } else {
            (k + by < n).then_some(k + by)
        }
    };
    // Where each copy ends and the next one starts.
    let joints: Vec<Option<Vec2>> = (0..n)
        .map(|k| joint(copy(k)?, copy(after(k, 1)?)?))
        .collect();
    let end = |k: usize| joints.get(k).copied().flatten();
    let start = |k: usize| end(if k > 0 { k - 1 } else { n - 1 });
    let runs = |k: usize, from: Vec2, to: Vec2| {
        copy(k).is_some_and(|[a, b]| runs_along(from, to, a, b, IN_LINE))
    };
    let run_over: Vec<bool> = (0..n)
        .map(|k| matches!((start(k), end(k)), (Some(a), Some(b)) if !runs(k, a, b)))
        .collect();
    if !run_over.contains(&true) {
        return None;
    }
    // Of the lines after each place so far: whether all are lines, and whether one is run over.
    let mut runs_after = vec![(true, false); n];
    // Whether some of the copy `[a, b]`, which runs along `d`, lies between `from` and `to`.
    let beside = |[a, b]: Line, d: Vec2, from: Vec2, to: Vec2| {
        (to - a).dot(d) > IN_LINE && (b - from).dot(d) > IN_LINE
    };
    // Whether the copies of `i` and `j` meet over the lines between them, and then whether each
    // keeps a part that lies beside its own line.
    let closes = |i: usize, j: usize| -> Option<(bool, bool)> {
        let (x, y) = (copy(i)?, copy(j)?);
        let (first, last) = (end(i)?, start(j)?);
        let (corner, d, e) = (joint(x, y)?, way(x)?, way(y)?);
        let reached = if runs_on_in_line(x, y) {
            (first - last).dot(d) >= -IN_LINE
        } else {
            (first - corner).dot(d) >= -IN_LINE && (corner - last).dot(e) >= -IN_LINE
        };
        // Beside a piece that is no line, and at the ends of an open outline, a copy starts and
        // ends across from its own ends.
        let (from, to) = (start(i).unwrap_or(x[0]), end(j).unwrap_or(y[1]));
        if !(reached && runs(i, from, corner) && runs(j, corner, to)) {
            return None;
        }
        Some((beside(x, d, from, corner), beside(y, e, corner, to)))
    };
    // Whether the copy of `k` keeps nothing beside its line, notch or not: one of a short line does.
    let only_tips = |k: usize| {
        let ends = (copy(k), start(k), end(k));
        let (Some(x), Some(from), Some(to)) = ends else {
            return false;
        };
        way(x).is_some_and(|d| !beside(x, d, from, to))
    };
    for length in 1..=longest {
        for (i, (whole, over)) in runs_after.iter_mut().enumerate() {
            let last = after(i, length);
            *whole = *whole && last.and_then(copy).is_some();
            *over = *over || last.is_some_and(|k| run_over.get(k) == Some(&true));
            if !(*whole && *over) || length < 2 {
                continue;
            }
            let Some(j) = after(i, length + 1) else {
                continue;
            };
            let Some((keeps_i, keeps_j)) = closes(i, j) else {
                continue;
            };
            if length < longest {
                let before = if i > 0 {
                    Some(i - 1)
                } else {
                    closed.then(|| n - 1)
                };
                let wider = [
                    after(j, 1).filter(|_| !keeps_j).map(|j| (i, j)),
                    before.filter(|_| !keeps_i).map(|i| (i, j)),
                ];
                let mut wider = wider.into_iter().flatten();
                let run = wider.find(|&(a, b)| {
                    closes(a, b).is_some_and(|(keeps_a, keeps_b)| {
                        (keeps_a || (a != i && only_tips(a)))
                            && (keeps_b || (b != j && only_tips(b)))
                    })
                });
                if run.is_some() {
                    return run;
                }
            }
            return Some((i, j));
        }
    }
    None
}

/// Whether `copy` is the offset of `source` at `distance` to the left of the way it runs (negative:
/// right) and the whole of it. `source` is a simple outline of lines and arcs, each piece from where
/// the one before it ends, and `copy` the offset's pieces in the same order. Three things are asked:
/// - no line or arc of `copy` comes nearer to the outline than the distance, or lies on its other
///   side;
/// - every piece of the boundary, which the lines' copies carried on to their sharp corners make up,
///   is on `copy`, so no pocket or island is missing. Only the tip of a corner may stand out past
///   `copy`, as the ones at the mouth of a slot do where its shoulders fall away from it;
/// - outside a closed outline, `copy` goes round it.
///
/// False also for other curves, for outlines of more than 1000 pieces, and where an open outline's
/// corner tip stands out. The arcs of `copy` are looked at in some of their points.
pub fn is_whole_offset(source: &[Seg2], closed: bool, distance: f64, copy: &[Seg2]) -> bool {
    let plain = |s: &Seg2| matches!(s, Seg2::Line { .. } | Seg2::Arc { .. });
    let few = source.len() <= MOST_PIECES && copy.len() <= 2 * MOST_PIECES;
    if !few || !source.iter().chain(copy).all(plain) || !distance.is_finite() {
        return false;
    }
    let reach = distance.abs();
    let (copies, corners) = copies_to_corners(source, closed, distance);
    let boxes = |segs: &[Seg2]| segs.iter().map(seg_hull).collect::<Vec<_>>();
    let (source_boxes, copy_boxes) = (boxes(source), boxes(copy));
    let round = |segs: &[Seg2]| -> Vec<Vec2> {
        let points = segs.iter().flat_map(|s| {
            let mut points = seg_polyline(s, reach / 8.0);
            points.pop();
            points
        });
        points.collect()
    };
    let (outline, offset) = (round(source), round(copy));
    let inner = twice_area(&outline) * distance > 0.0;
    // No line of a right copy comes near the outline, so one of its points tells for all.
    if closed && !inner && !outline.first().is_some_and(|p| inside(&offset, *p)) {
        return false;
    }
    let too_near = |near: &[&Seg2], p: Vec2| {
        near.iter()
            .any(|s| distance_to(s, p) < reach - BESIDE / 2.0)
    };
    let lines = copy.iter().filter_map(|s| match s {
        Seg2::Line { a, b } => Some([*a, *b]),
        _ => None,
    });
    let lines_right = copies.into_iter().flatten().chain(lines).all(|[a, b]| {
        let Some(d) = (b - a).normalized() else {
            return true;
        };
        let out = d.perp() * distance.signum();
        let length = (b - a).dot(d);
        // Only what a box round this line, grown by the distance, touches can matter to it.
        let grown = Vec2::new(reach + SPECK, reach + SPECK);
        let low = Vec2::new(a.x.min(b.x), a.y.min(b.y)) - grown;
        let high = Vec2::new(a.x.max(b.x), a.y.max(b.y)) + grown;
        let touches =
            |(l, h): (Vec2, Vec2)| l.x <= high.x && l.y <= high.y && h.x >= low.x && h.y >= low.y;
        let near = touched(source, &source_boxes, touches);
        let drawn = touched(copy, &copy_boxes, touches);
        let tips: Vec<&[Vec2; 4]> = corners
            .iter()
            .filter(|[p, q, r, s]| {
                let low = Vec2::new(
                    p.x.min(q.x).min(r.x).min(s.x),
                    p.y.min(q.y).min(r.y).min(s.y),
                );
                let high = Vec2::new(
                    p.x.max(q.x).max(r.x).max(s.x),
                    p.y.max(q.y).max(r.y).max(s.y),
                );
                touches((low, high))
            })
            .collect();
        let mut cuts = cuts_along(a, d, length, &near, &tips, reach);
        let marks = drawn.iter().filter_map(|s| ends(s)).flatten();
        cuts.extend(marks.map(|p| (p - a).dot(d)));
        cuts.retain(|t| (0.0..=length).contains(t));
        cuts.sort_by(f64::total_cmp);
        cuts.windows(2).all(|pair| match pair {
            [from, to] if to - from > SPECK => {
                let p = a + d * ((from + to) / 2.0);
                let beside = p + out * BESIDE;
                let bounds =
                    !too_near(&near, beside) && (!closed || inside(&outline, beside) == inner);
                if drawn.iter().any(|s| distance_to(s, p) <= BESIDE) {
                    return bounds;
                }
                !bounds
                    || tips.iter().any(|corner| in_corner(corner, beside))
                    || (closed && inside(&offset, p) == inner)
            }
            _ => true,
        })
    });
    let every: Vec<&Seg2> = source.iter().collect();
    let mut arcs = copy.iter().filter(|s| matches!(s, Seg2::Arc { .. }));
    lines_right
        && arcs.all(|s| (1..16).all(|i| !too_near(&every, seg_point_at(s, f64::from(i) / 16.0))))
}

/// Those of `segs` whose box, in `boxes`, `touches`.
fn touched<'a>(
    segs: &'a [Seg2],
    boxes: &[Option<(Vec2, Vec2)>],
    touches: impl Fn((Vec2, Vec2)) -> bool,
) -> Vec<&'a Seg2> {
    let near = segs.iter().zip(boxes);
    near.filter(|(_, b)| b.is_some_and(&touches))
        .map(|(s, _)| s)
        .collect()
}

/// The copies of `source`'s lines, each carried on to the sharp corner it makes with the next where
/// the outline turns away from them, and those corners: the outline's, the first copy's end, the
/// tip and the next copy's start.
fn copies_to_corners(
    source: &[Seg2],
    closed: bool,
    distance: f64,
) -> (Vec<Option<Line>>, Vec<[Vec2; 4]>) {
    let n = source.len();
    let line = |k: usize| match source.get(k) {
        Some(Seg2::Line { a, b }) => Some([*a, *b]),
        _ => None,
    };
    let mut copies: Vec<Option<Line>> = (0..n).map(|k| copy_of(line(k)?, distance)).collect();
    let mut corners: Vec<[Vec2; 4]> = Vec::new();
    for k in 0..n {
        let next = if k + 1 < n { k + 1 } else { 0 };
        if next == 0 && !closed {
            break;
        }
        let (Some(x), Some(y)) = (line(k), line(next)) else {
            continue;
        };
        let (Some(d), Some(e)) = (way(x), way(y)) else {
            continue;
        };
        // Only where the outline turns away from its copy do the two copies come apart.
        if d.cross(e) * distance >= -1e-9 {
            continue;
        }
        let (Some(u), Some(v)) = (copy_of(x, distance), copy_of(y, distance)) else {
            continue;
        };
        let Some(at) = joint(u, v) else { continue };
        corners.push([x[1], u[1], at, v[0]]);
        if let Some(Some(c)) = copies.get_mut(k) {
            c[1] = at;
        }
        if let Some(Some(c)) = copies.get_mut(next) {
            c[0] = at;
        }
    }
    (copies, corners)
}

/// Where the line from `a` along `d` passes the edge of what lies within `reach` of `source`, or a
/// side of one of `corners`: distances from `a`, with 0 and `length`.
fn cuts_along(
    a: Vec2,
    d: Vec2,
    length: f64,
    source: &[&Seg2],
    corners: &[&[Vec2; 4]],
    reach: f64,
) -> Vec<f64> {
    let mut cuts = vec![0.0, length];
    let mut cross = |p: Vec2, e: Vec2| {
        let across = d.cross(e);
        if across.abs() > 1e-9 {
            cuts.push((p - a).cross(e) / across);
        }
    };
    for s in source {
        if let Seg2::Line { a: p, b: q } = s
            && let Some(e) = (*q - *p).normalized()
        {
            cross(*p + e.perp() * reach, e);
            cross(*p - e.perp() * reach, e);
        }
    }
    for corner in corners {
        for (p, q) in corner.iter().zip(corner.iter().cycle().skip(1)) {
            if let Some(e) = (*q - *p).normalized() {
                cross(*p, e);
            }
        }
    }
    let mut round = |c: Vec2, r: f64| {
        if r > 0.0
            && let Some(met) = line_meets_circle(a, d, c, r)
        {
            cuts.extend(met.map(|p| (p - a).dot(d)));
        }
    };
    for s in source {
        for p in ends(s).into_iter().flatten() {
            round(p, reach);
        }
        if let Seg2::Arc { center, radius, .. } = s {
            round(*center, radius + reach);
            round(*center, (radius - reach).abs());
        }
    }
    cuts
}

fn ends(s: &Seg2) -> Option<[Vec2; 2]> {
    matches!(s, Seg2::Line { .. } | Seg2::Arc { .. })
        .then(|| [seg_point_at(s, 0.0), seg_point_at(s, 1.0)])
}

/// How far `p` lies from a line or an arc.
fn distance_to(s: &Seg2, p: Vec2) -> f64 {
    let to_ends = |s: &Seg2| {
        let ends = ends(s).into_iter().flatten();
        ends.map(|e| p.dist(e)).fold(f64::INFINITY, f64::min)
    };
    match s {
        Seg2::Line { a, b } => {
            let run = *b - *a;
            let len2 = run.dot(run);
            if len2 > 0.0 {
                p.dist(*a + run * ((p - *a).dot(run) / len2).clamp(0.0, 1.0))
            } else {
                p.dist(*a)
            }
        }
        Seg2::Arc {
            center,
            radius,
            start,
            sweep,
        } => {
            let turn = ((p - *center).angle() - start) * sweep.signum();
            if turn.rem_euclid(std::f64::consts::TAU) <= sweep.abs() {
                (p.dist(*center) - radius).abs()
            } else {
                to_ends(s)
            }
        }
        _ => to_ends(s),
    }
}

/// Whether `p` is well inside the four-sided `corner`.
fn in_corner(corner: &[Vec2; 4], p: Vec2) -> bool {
    let sides = || corner.iter().zip(corner.iter().cycle().skip(1));
    let left = |(a, b): (&Vec2, &Vec2)| (*b - *a).normalized().map_or(0.0, |d| d.cross(p - *a));
    sides().all(|s| left(s) > BESIDE / 2.0) || sides().all(|s| left(s) < -BESIDE / 2.0)
}

/// Twice the area inside the closed polygon `corners`, positive when they run anticlockwise.
fn twice_area(corners: &[Vec2]) -> f64 {
    let from = corners.first().copied().unwrap_or_default();
    let turns = corners.windows(2).map(|pair| match pair {
        [a, b] => (*a - from).cross(*b - from),
        _ => 0.0,
    });
    turns.sum()
}

/// Whether `p` is inside the closed polygon `corners`.
fn inside(corners: &[Vec2], p: Vec2) -> bool {
    let sides = corners.iter().zip(corners.iter().cycle().skip(1));
    sides
        .filter(|(a, b)| {
            (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x)
        })
        .count()
        % 2
        == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(corners: &[(f64, f64)]) -> Vec<Line> {
        let at = |i: usize| Vec2::new(corners[i % corners.len()].0, corners[i % corners.len()].1);
        (0..corners.len()).map(|i| [at(i), at(i + 1)]).collect()
    }

    fn segs(lines: &[Line]) -> Vec<Seg2> {
        lines
            .iter()
            .map(|[a, b]| Seg2::Line { a: *a, b: *b })
            .collect()
    }

    /// Whether `copy`'s corners are the whole offset of the outline with the corners `source`.
    fn whole(source: &[(f64, f64)], distance: f64, copy: &[(f64, f64)]) -> bool {
        is_whole_offset(
            &segs(&outline(source)),
            true,
            distance,
            &segs(&outline(copy)),
        )
    }

    /// A 26 x 14 mm outline, anticlockwise, with a slot 4 mm wide and 9 mm deep in its top, its left
    /// shoulder at `left`.
    fn slotted(left: f64) -> Vec<(f64, f64)> {
        vec![
            (0.0, 0.0),
            (26.0, 0.0),
            (26.0, 14.0),
            (15.0, 14.0),
            (15.0, 5.0),
            (11.0, 5.0),
            (11.0, left),
            (0.0, left),
        ]
    }

    /// [`slotted`] with level shoulders, offset outward by `d` as if the slot weren't there.
    fn plain(d: f64) -> Vec<(f64, f64)> {
        vec![
            (-d, -d),
            (26.0 + d, -d),
            (26.0 + d, 14.0 + d),
            (15.0, 14.0 + d),
            (-d, 14.0 + d),
        ]
    }

    const T_SLOT: [(f64, f64); 12] = [
        (0.0, 0.0),
        (26.0, 0.0),
        (26.0, 14.0),
        (15.0, 14.0),
        (15.0, 9.0),
        (19.0, 9.0),
        (19.0, 4.6),
        (7.0, 4.6),
        (7.0, 9.0),
        (11.0, 9.0),
        (11.0, 14.0),
        (0.0, 14.0),
    ];

    /// Offset outward (to the right), the slot closes from half its width on: its three lines go,
    /// whichever way round and wherever the outline starts. Level shoulders meet straight across
    /// from the end of the first; with one 3 mm higher the side of the slot under it stays, and the
    /// corner is where it crosses the lower shoulder.
    #[test]
    fn a_slot_closes_from_half_its_width_on() {
        let v = Vec2::new;
        let near = |a: Option<Vec2>, b: Vec2| a.is_some_and(|a| a.dist(b) < 1e-9);
        let level = outline(&slotted(14.0));
        let some = |lines: &[Line]| lines.iter().copied().map(Some).collect::<Vec<_>>();
        for d in [0.5, 1.9, 1.999] {
            assert_eq!(closed_notch(&some(&level), true, -d), None, "{d}");
        }
        for d in [2.0, 2.6, 6.0, 20.0] {
            for turn in 0..8 {
                let mut turned = level.clone();
                turned.rotate_left(turn);
                let at = |k: usize| (k + 8 - turn) % 8;
                let found = closed_notch(&some(&turned), true, -d);
                assert_eq!(found, Some((at(2), at(6))), "{d} from {turn}");
            }
            let back: Vec<Line> = level.iter().rev().map(|[a, b]| [*b, *a]).collect();
            assert_eq!(closed_notch(&some(&back), true, d), Some((1, 5)), "{d}");
            assert!(whole(&slotted(14.0), -d, &plain(d)), "{d}");
        }
        assert!(near(notch_corner(level[2], level[6], -2.6), v(15.0, 16.6)));

        let step = outline(&slotted(17.0));
        assert_eq!(closed_notch(&some(&step), true, -2.6), Some((2, 5)));
        assert!(near(notch_corner(step[2], step[5], -2.6), v(13.6, 16.6)));
        let stepped = [
            (-2.6, -2.6),
            (28.6, -2.6),
            (28.6, 16.6),
            (13.6, 16.6),
            (13.6, 19.6),
            (-2.6, 19.6),
        ];
        assert!(whole(&slotted(17.0), -2.6, &stepped));
        // One piece that is no line, or is to stay, keeps the notch.
        let mut held = some(&level);
        held[4] = None;
        assert_eq!(closed_notch(&held, true, -2.6), None);
        // Pieces that are no lines beside the shoulders, such as rounded corners, don't.
        let mut rounded = some(&level);
        (rounded[1], rounded[7]) = (None, None);
        assert_eq!(closed_notch(&rounded, true, -2.6), Some((2, 6)));
        // Inward there is nothing to close.
        assert_eq!(closed_notch(&some(&level), true, 1.0), None);
        // An open outline: the same slot between its two shoulders.
        assert_eq!(closed_notch(&some(&level[2..7]), false, -2.6), Some((0, 4)));
        let shoulders = [
            [v(26.0, 16.6), v(15.0, 16.6)],
            [v(15.0, 16.6), v(0.0, 16.6)],
        ];
        assert!(is_whole_offset(
            &segs(&level[2..7]),
            false,
            -2.6,
            &segs(&shoulders)
        ));
        assert!(!is_whole_offset(
            &segs(&level[2..7]),
            false,
            -1.9,
            &segs(&shoulders)
        ));
    }

    /// Slanted sides, whose copies cross 10 + 5^0.5 d high, above the shoulders' at 20 + d from
    /// 8.09 mm on.
    #[test]
    fn a_v_closes_where_its_sides_cross_above_its_shoulders() {
        let v = [
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 20.0),
            (25.0, 20.0),
            (20.0, 10.0),
            (15.0, 20.0),
            (0.0, 20.0),
        ];
        let lines: Vec<_> = outline(&v).into_iter().map(Some).collect();
        for (d, closes) in [(8.0, false), (8.2, true), (12.0, true)] {
            assert_eq!(
                closed_notch(&lines, true, -d),
                closes.then_some((2, 5)),
                "{d}"
            );
            let copy = [
                (-d, -d),
                (40.0 + d, -d),
                (40.0 + d, 20.0 + d),
                (25.0, 20.0 + d),
                (-d, 20.0 + d),
            ];
            assert_eq!(whole(&v, -d, &copy), closes, "{d}");
        }
    }

    /// An offset that lost a part is not the whole one: the pocket of a T-slot, and of a slot with
    /// slanted sides, outward; the end of a hook, inward. Neither is one with the slot still open.
    #[test]
    fn a_lost_part_of_an_offset_is_noticed() {
        for (d, right) in [(2.6, true), (2.1, false), (1.5, false)] {
            assert_eq!(whole(&T_SLOT, -d, &plain(d)), right, "{d}");
        }
        assert!(!whole(&slotted(14.0), -1.9, &plain(1.9)));
        let dovetail = [
            (0.0, 0.0),
            (26.0, 0.0),
            (26.0, 14.0),
            (15.0, 14.0),
            (19.0, 5.0),
            (7.0, 5.0),
            (11.0, 14.0),
            (0.0, 14.0),
        ];
        assert!(!whole(&dovetail, -2.7, &plain(2.7)));
        assert!(whole(&dovetail, -6.0, &plain(6.0)));
        let hook = [
            (0.0, 0.0),
            (28.0, 0.0),
            (28.0, 36.0),
            (16.0, 36.0),
            (16.0, 48.0),
            (28.0, 48.0),
            (28.0, 56.0),
            (12.0, 56.0),
            (12.0, 36.0),
            (0.0, 36.0),
        ];
        for (d, right) in [(5.0, true), (3.0, false)] {
            let block = [
                (d, d),
                (28.0 - d, d),
                (28.0 - d, 36.0 - d),
                (16.0, 36.0 - d),
                (d, 36.0 - d),
            ];
            assert_eq!(whole(&hook, d, &block), right, "{d}");
        }
    }

    /// Shoulders that fall away from the slot: their copies meet on the ridge, and the tips of the
    /// corners at the mouth, which stand out above them, are not asked for. The slot still open is
    /// noticed.
    #[test]
    fn a_slot_on_a_ridge_closes_without_the_tips_of_its_corners() {
        for fall in [0.22, 1.0, 2.0] {
            let low = 14.0 - fall;
            let ridge = [
                (0.0, 0.0),
                (26.0, 0.0),
                (26.0, low),
                (15.0, 14.0),
                (15.0, 5.0),
                (11.0, 5.0),
                (11.0, 14.0),
                (0.0, low),
            ];
            let lines = outline(&ridge);
            let some: Vec<_> = lines.iter().copied().map(Some).collect();
            for (d, right) in [(2.05, true), (2.6, true), (6.0, true), (1.9, false)] {
                let Some(top) = notch_corner(lines[2], lines[6], -d) else {
                    panic!("no corner at {d}")
                };
                let at = |i: usize, j: usize| {
                    notch_corner(lines[i], lines[j], -d)
                        .map(|p| (p.x, p.y))
                        .unwrap()
                };
                let copy = [at(7, 0), at(0, 1), at(1, 2), (top.x, top.y), at(6, 7)];
                assert_eq!(whole(&ridge, -d, &copy), right, "fall {fall} at {d}");
                assert_eq!(
                    closed_notch(&some, true, -d),
                    right.then_some((2, 6)),
                    "fall {fall} at {d}"
                );
            }
        }
    }

    /// A tab in a sloping valley, with a shoulder shorter than the distance: neither side of the tab
    /// stays as a step.
    #[test]
    fn a_tab_beside_a_short_shoulder_leaves_no_step() {
        let valley = [
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 21.0),
            (11.0, 20.0),
            (11.0, 26.0),
            (5.0, 26.0),
            (5.0, 20.0),
            (0.0, 20.5),
        ];
        let some: Vec<_> = outline(&valley).into_iter().map(Some).collect();
        assert_eq!(closed_notch(&some, true, 6.0), Some((2, 6)));
    }

    /// The sides of a slot placed by a solve are parallel only within its tolerance.
    #[test]
    fn nearly_parallel_lines_do_not_cross() {
        let v = Vec2::new;
        let side = [v(13.6, 16.0), v(13.6, 7.6)];
        assert!(!lines_cross(side, [v(12.4, 7.6), v(12.4 + 1e-9, 16.0)]));
        assert!(!lines_cross(side, [v(13.6, 5.0), v(13.6 + 1e-9, 1.0)]));
        assert!(lines_cross(side, [v(12.4, 7.6), v(12.5, 16.0)]));
    }

    /// The way back along a line, off by what a solve or a projection leaves; a sharp corner that is
    /// no more than that, and a line that runs on, are no such turn.
    #[test]
    fn a_line_drawn_back_over_another_turns_back() {
        let v = Vec2::new;
        let first = [v(0.0, 0.0), v(10.0, 0.0)];
        for off in [0.0, 1e-11, -1e-11, 1e-9, -9e-6] {
            assert!(turns_back(first, [v(10.0, 0.0), v(0.0, off)]), "{off}");
            assert!(turns_back([v(5.0, off / 2.0), v(0.0, 0.0)], first), "{off}");
            assert!(!turns_back(first, [v(10.0, 0.0), v(20.0, off)]), "{off}");
        }
        assert!(!turns_back(first, [v(10.0, 0.0), v(0.0, 1e-4)]));
        assert!(!turns_back(first, [v(10.0, 0.0), v(10.0, 5.0)]));
    }

    /// Where nothing is left of a shape, an outline made up from its copies is not its offset: a Z
    /// of two 8 mm bars at 4 mm, and one that runs the right way round but outside its source.
    #[test]
    fn an_outline_made_up_from_copies_is_noticed() {
        let z = [
            (0.0, 0.0),
            (8.0, 0.0),
            (8.0, 10.0),
            (12.0, 10.0),
            (12.0, 20.0),
            (4.0, 20.0),
            (4.0, 10.0),
            (0.0, 10.0),
        ];
        assert!(!whole(
            &z,
            4.0,
            &[(4.0, 6.0), (4.0, 14.0), (8.0, 14.0), (8.0, 6.0)]
        ));
        let bars = [
            (76.0, 88.0),
            (52.0, 88.0),
            (52.0, 68.0),
            (72.0, 68.0),
            (72.0, 56.0),
            (76.0, 56.0),
            (76.0, 36.0),
            (80.0, 36.0),
            (80.0, 68.0),
            (92.0, 68.0),
            (92.0, 56.0),
            (96.0, 56.0),
            (96.0, 88.0),
            (92.0, 88.0),
            (92.0, 108.0),
            (76.0, 108.0),
        ];
        assert!(!whole(
            &bars,
            11.0,
            &[(83.0, 77.0), (83.0, 67.0), (85.0, 67.0), (85.0, 77.0)]
        ));
        // Beside its source and not round it.
        let source = [
            (-6.0, -52.0),
            (5.0, -25.0),
            (-5.0, -23.0),
            (1.0, -11.0),
            (8.0, -16.0),
            (-8.0, 22.0),
        ];
        let lines = outline(&source);
        let at = |i: usize, j: usize| {
            notch_corner(lines[i], lines[j], -4.6)
                .map(|p| (p.x, p.y))
                .unwrap()
        };
        assert!(!whole(&source, -4.6, &[at(1, 2), at(2, 3), at(3, 1)]));
    }

    /// The slotted outline with its lower right corner rounded by 5 mm: the round's copy, 7.6 mm,
    /// is checked with the lines, and one of another radius is noticed.
    #[test]
    fn a_rounded_outline_is_checked_with_its_arcs() {
        let v = Vec2::new;
        let mut source = segs(&outline(&slotted(14.0)));
        source[0] = Seg2::Line {
            a: v(0.0, 0.0),
            b: v(21.0, 0.0),
        };
        source[1] = Seg2::Line {
            a: v(26.0, 5.0),
            b: v(26.0, 14.0),
        };
        let start = -std::f64::consts::FRAC_PI_2;
        let round = |radius: f64| Seg2::Arc {
            center: v(21.0, 5.0),
            radius,
            start,
            sweep: std::f64::consts::FRAC_PI_2,
        };
        source.insert(1, round(5.0));
        let mut copy = segs(&outline(&plain(2.6)));
        copy[0] = Seg2::Line {
            a: v(-2.6, -2.6),
            b: v(21.0, -2.6),
        };
        copy[1] = Seg2::Line {
            a: v(28.6, 5.0),
            b: v(28.6, 16.6),
        };
        copy.insert(1, round(7.6));
        assert!(is_whole_offset(&source, true, -2.6, &copy));
        copy[1] = round(7.0);
        assert!(!is_whole_offset(&source, true, -2.6, &copy));
    }
}
