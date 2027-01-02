//! A straight drill run along a flat panel, inside its thickness: how far along its axis it has
//! to go to take all the panel's material that its whole width meets, not only what its axis runs
//! through. On a rim square to the drill the two are the same; on a slanted or a round one, one
//! side of the drill leaves the material later than its axis does, by up to `r tan(a)` on a
//! straight rim `a` off square (#41520).

use cad_values::{Seg2, Vec2, Vec3};

use crate::det::DetMath;
use crate::sketch::{seg_chords, seg_polyline};
use crate::vec_geom::Vec2Geom;

/// The most chords [`seg_polyline`] makes of one curve.
const MOST_CHORDS: f64 = 4096.0;

/// How much narrower than the drill the band is that its rims are read in: a rim that runs along
/// the drill's side, to rounding, is not in it.
pub const SIDE_SLACK: f64 = 1e-7;

/// Lengths along a drill nearer than this are one place.
const SAME_PLACE: f64 = 1e-7;

/// A stretch of a panel's outline inside a band about a line ([`stretches_in_band`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandStretch {
    /// The least length along the line, from its point, that the stretch reaches.
    pub from: f64,
    /// The greatest length along the line the stretch reaches.
    pub to: f64,
    /// Whether the stretch meets the line itself, so that the line passes through the outline
    /// there; a stretch that keeps to one side of it does not.
    pub across: bool,
}

/// The stretch being read: the lengths along the line it covers, and its sides of the line.
struct Reading {
    along: (f64, f64),
    side: (f64, f64),
}

/// The stretches read so far, and the one that goes on.
struct Stretches {
    done: Vec<BandStretch>,
    open: Option<Reading>,
    half: f64,
}

impl Stretches {
    /// The outline runs on inside the band from `a` to `b`, each `(along, side)`.
    fn run(&mut self, a: (f64, f64), b: (f64, f64)) {
        let r = self.open.get_or_insert(Reading {
            along: (a.0, a.0),
            side: (a.1, a.1),
        });
        for (along, side) in [a, b] {
            r.along = (r.along.0.min(along), r.along.1.max(along));
            r.side = (r.side.0.min(side), r.side.1.max(side));
        }
    }

    /// The outline leaves the band, or its segment ends.
    fn close(&mut self) {
        if let Some(r) = self.open.take() {
            // Two segments that meet on the line both reach it, whichever side of it rounding
            // puts their common end.
            let on = self.half * 1e-6;
            self.done.push(BandStretch {
                from: r.along.0,
                to: r.along.1,
                across: r.side.0 <= on && r.side.1 >= -on,
            });
        }
    }

    /// The straight run from `a` to `b`, what of it lies within `half` of the line.
    fn chord(&mut self, a: (f64, f64), b: (f64, f64), half: f64) {
        let (along, side) = (b.0 - a.0, b.1 - a.1);
        if !(along.is_finite() && side.is_finite()) {
            return self.close();
        }
        let (t0, t1) = if side == 0.0 {
            if a.1.abs() >= half {
                return self.close();
            }
            (0.0, 1.0)
        } else {
            let (x, y) = ((-half - a.1) / side, (half - a.1) / side);
            (x.min(y).max(0.0), x.max(y).min(1.0))
        };
        if t0 >= t1 {
            return self.close();
        }
        let at = |t: f64| (a.0 + along * t, a.1 + side * t);
        if t0 > 0.0 {
            self.close();
        }
        self.run(at(t0), at(t1));
        if t1 < 1.0 {
            self.close();
        }
    }

    /// The arc of `radius` about `center` (`(along, side)`) over `sweep` from the angle `start`,
    /// measured from the line's direction toward its left.
    fn arc(&mut self, center: (f64, f64), radius: f64, start: f64, sweep: f64) {
        use std::f64::consts::{FRAC_PI_2, PI, TAU};
        if !(radius > 0.0 && radius.is_finite() && start.is_finite() && sweep.is_finite()) {
            return;
        }
        let sweep = sweep.clamp(-TAU, TAU);
        let (lo, hi) = (start.min(start + sweep), start.max(start + sweep));
        // Where it enters or leaves the band, and its points furthest along the line, against it
        // and to either side: between two of these it stays in the band or out of it, and runs one
        // way both along the line and across it.
        let mut stops = vec![0.0, FRAC_PI_2, PI, -FRAC_PI_2];
        for edge in [-self.half, self.half] {
            let rise = (edge - center.1) / radius;
            if rise.abs() <= 1.0 {
                let turn = rise.det_asin();
                stops.extend([turn, PI - turn]);
            }
        }
        for turn in &mut stops {
            *turn = lo + (*turn - lo).rem_euclid(TAU);
        }
        stops.retain(|turn| *turn < hi);
        stops.extend([lo, hi]);
        stops.sort_by(f64::total_cmp);
        let at = |turn: f64| {
            (
                center.0 + radius * turn.det_cos(),
                center.1 + radius * turn.det_sin(),
            )
        };
        for w in stops.windows(2) {
            let &[a, b] = w else { continue };
            if b <= a {
                continue;
            }
            if at(a + (b - a) * 0.5).1.abs() < self.half {
                self.run(at(a), at(b));
            } else {
                self.close();
            }
        }
    }
}

/// The stretches of the outline segments `segs` that lie nearer than `half` to the line through
/// `p` along the unit `u`, as lengths along it from `p`, one or more for each segment that enters
/// the band.
///
/// The band's material ends, along the line, only at one of them: where the outline crosses no
/// part of the band's width, the band is all material or all air there, as the line itself is.
/// Lines and arcs are read in closed form; any other curve by chords within `sag` of it, in a
/// band as much wider, so a stretch of it is out by no more than `sag`.
pub fn stretches_in_band<'a>(
    segs: impl IntoIterator<Item = &'a Seg2>,
    p: Vec2,
    u: Vec2,
    half: f64,
    sag: f64,
) -> Vec<BandStretch> {
    if !(half > 0.0 && half.is_finite()) {
        return Vec::new();
    }
    let mut found = Stretches {
        done: Vec::new(),
        open: None,
        half,
    };
    let left = u.perp();
    let place = |q: Vec2| ((q - p).dot(u), (q - p).dot(left));
    for s in segs {
        match *s {
            Seg2::Line { a, b } => found.chord(place(a), place(b), half),
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } => found.arc(place(center), radius, start - u.y.det_atan2(u.x), sweep),
            Seg2::Cubic { .. } | Seg2::Conic { .. } | Seg2::Bezier { .. } => {
                // Past the most chords a curve is given, they stray as the square of how many
                // more it would take.
                let over = (seg_chords(s, sag) / MOST_CHORDS).max(1.0);
                let wide = half + sag * over * over;
                let points = seg_polyline(s, sag);
                for (a, b) in points.iter().zip(points.iter().skip(1)) {
                    found.chord(place(*a), place(*b), wide);
                }
            }
        }
        found.close();
    }
    found.done
}

/// Where a bore along a panel runs ([`bore_along`]), as lengths along the drill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoreAlong {
    /// Its two ends, the lower first.
    pub at: (f64, f64),
    /// How far it runs on past each of them, clear of the rim it comes out of.
    pub past: (f64, f64),
}

/// One end of a bore, the greater: where it ends and how far it runs on. `end` is the drill's own
/// end, `axis` where its axis last leaves the panel's material, `band` the outline within its
/// width.
fn bore_end(
    end: f64,
    axis: Option<f64>,
    band: impl Iterator<Item = BandStretch> + Clone,
    hair: f64,
) -> (f64, f64) {
    let met = |s: &BandStretch| s.from < end - SAME_PLACE;
    if let Some(axis) = axis {
        // The drill ends inside the material its axis runs through: as deep as it is drilled.
        if axis > end + SAME_PLACE {
            return (end, 0.0);
        }
        // Clear of the material a hair past its axis: a rim square to it. A drill that ends where
        // its axis leaves the material has none to take beside that.
        let more = |s: BandStretch| {
            s.to > axis + hair * 0.5 && met(&s) && (s.across || end > axis + SAME_PLACE)
        };
        if !band.clone().any(more) {
            return (axis.min(end), hair);
        }
    }
    // On until its whole width is out, never past the drill's own end.
    let last = band.filter(met).map(|s| s.to).reduce(f64::max);
    (last.map_or(end, |last| (last + hair).min(end)), 0.0)
}

/// How far a bore along a panel runs so that it takes all the drill takes from the panel, and
/// nothing else is said of it: `None` where the drill takes nothing.
///
/// Lengths are along the drill: `drill` its own two ends, the lower first; `axis` where its axis
/// first enters the panel's material and last leaves it, `None` where it misses it; `band` the
/// panel's outline within the drill's width ([`stretches_in_band`]). Where the drill comes out of
/// the material the bore runs on until its whole width is out and `hair` past that, so that no end
/// of it lies on the rim, but never past the drill's own end. A drill that ends inside the material
/// ends there, also where part of its width is outside already. What the panel leaves open in
/// between (a notch, a hole of it) the bore crosses, as the drill does: from end to end it takes
/// just what the drill takes, so one straight cylinder always says it.
///
/// Where the rim is square to the drill the ends are those of its axis, `hair` past.
pub fn bore_along(
    drill: (f64, f64),
    axis: Option<(f64, f64)>,
    band: &[BandStretch],
    hair: f64,
) -> Option<BoreAlong> {
    let on_axis = axis.is_some_and(|(a0, a1)| a0.max(drill.0) < a1.min(drill.1));
    let beside = band
        .iter()
        .any(|s| s.to.min(drill.1) - s.from.max(drill.0) > SAME_PLACE);
    if !on_axis && !beside {
        return None;
    }
    let (to, past_to) = bore_end(drill.1, axis.map(|a| a.1), band.iter().copied(), hair);
    // The lower end is the greater one of the drill turned about.
    let turned = band.iter().map(|s| BandStretch {
        from: -s.to,
        to: -s.from,
        across: s.across,
    });
    let (from, past_from) = bore_end(-drill.0, axis.map(|a| -a.0), turned, hair);
    Some(BoreAlong {
        // Less than nothing, so that an end at 0 is 0 and not -0.
        at: (0.0 - from, to),
        past: (past_from, past_to),
    })
}

/// Whether the rim a drill comes out of runs on, within its width, past `end`, where the drill is
/// no longer whole: what it takes beyond is not a cylinder's. `axis` is where its axis leaves the
/// material, `band` the outline within its width ([`stretches_in_band`]).
pub fn rim_passes(end: f64, axis: Option<f64>, band: &[BandStretch]) -> bool {
    let Some(axis) = axis.filter(|axis| *axis <= end + SAME_PLACE) else {
        return false;
    };
    band.iter().any(|s| {
        s.across
            && s.from < end - SAME_PLACE
            && s.from <= axis + SAME_PLACE
            && s.to > end + SAME_PLACE
    })
}

/// The greater end of what is left of a bore before `at`, where metal added to its panel starts:
/// `at` itself where the bore's own metal reaches it, else short of it, clear of the added rim. `None`
/// where only part of the bore's width is metal there.
fn left_end(
    at: f64,
    metal: impl Iterator<Item = (f64, f64)> + Clone,
    rims: impl Iterator<Item = BandStretch> + Clone,
    hair: f64,
) -> Option<f64> {
    let slanted = |s: &BandStretch| s.to - s.from > 10.0 * SAME_PLACE;
    if rims
        .clone()
        .any(|s| slanted(&s) && s.from < at - SAME_PLACE && s.to > at - SAME_PLACE)
    {
        return None;
    }
    if metal
        .clone()
        .any(|m| m.0 < at - SAME_PLACE && m.1 > at - SAME_PLACE)
    {
        return Some(at);
    }
    let before = metal
        .map(|m| m.1)
        .chain(rims.map(|s| s.to))
        .filter(|end| *end < at)
        .reduce(f64::max);
    Some(at - before.map_or(hair, |end| hair.min((at - end) * 0.5)))
}

/// The greater end of a bore that runs out of its panel under metal put on that rim later, over part
/// of its width or at a slant: where the panel's own metal ends, so that it takes none of the added
/// metal. Its own end, where no such metal is past all of the panel's.
fn end_at_rim(
    end: f64,
    metal: impl Iterator<Item = (f64, f64)>,
    rims: impl Iterator<Item = BandStretch>,
    added_rims: impl Iterator<Item = BandStretch>,
    hair: f64,
) -> f64 {
    let last = metal
        .map(|m| m.1)
        .chain(rims.map(|s| s.to))
        .reduce(f64::max);
    let Some(last) = last.filter(|last| *last < end - SAME_PLACE) else {
        return end;
    };
    let first = added_rims
        .filter(|s| s.to - s.from > 10.0 * SAME_PLACE)
        .filter(|s| s.from >= last - SAME_PLACE && s.from < end)
        .map(|s| s.from)
        .reduce(f64::min);
    first.map_or(end, |at| last + hair.min((at - last).max(0.0) * 0.5))
}

/// What is left of a bore along a panel when metal is added to the panel after it was drilled: the
/// bore crosses what the panel leaves open ([`bore_along`]), and what is put there later is whole.
/// Its parts in order, the bore as it was where the added metal is clear of it. `None` where no
/// straight cylinders with flat ends say it: between two parts of the bore, the added metal starts at
/// a slant to it or takes part of its width.
///
/// Lengths are along the bore: `bore` its two ends, the lower first; `metal` where its axis runs in
/// the panel's material before, `rims` that outline within the bore's width ([`stretches_in_band`]);
/// `added` and `added_rims` the same of the metal added, which holds none of the panel's. A part ends
/// where the added metal starts; where the panel stays open before that, up to `hair` short of it.
pub fn bore_left(
    bore: (f64, f64),
    metal: &[(f64, f64)],
    rims: &[BandStretch],
    added: &[(f64, f64)],
    added_rims: &[BandStretch],
    hair: f64,
) -> Option<Vec<(f64, f64)>> {
    let turned = |s: &BandStretch| BandStretch {
        from: -s.to,
        to: -s.from,
        across: s.across,
    };
    let back = metal.iter().map(|m| (-m.1, -m.0));
    let bore = (
        -end_at_rim(
            -bore.0,
            back.clone(),
            rims.iter().map(turned),
            added_rims.iter().map(turned),
            hair,
        ),
        end_at_rim(
            bore.1,
            metal.iter().copied(),
            rims.iter().copied(),
            added_rims.iter().copied(),
            hair,
        ),
    );
    let meets = |s: &&BandStretch| s.from < bore.1 - SAME_PLACE && s.to > bore.0 + SAME_PLACE;
    if added_rims
        .iter()
        .filter(meets)
        .any(|s| s.to - s.from > 10.0 * SAME_PLACE)
    {
        return None;
    }
    let mut taken: Vec<(f64, f64)> = added
        .iter()
        .map(|a| (a.0.max(bore.0), a.1.min(bore.1)))
        .filter(|a| a.1 - a.0 > SAME_PLACE)
        .collect();
    if taken.is_empty() {
        return Some(vec![bore]);
    }
    taken.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut left = Vec::with_capacity(taken.len() + 1);
    // From one piece of added metal to the next; `None` for the bore's own ends.
    let mut from: Option<f64> = None;
    for next in taken.iter().copied().map(Some).chain([None]) {
        let (a, b) = (from.unwrap_or(bore.0), next.map_or(bore.1, |n| n.0));
        let holds = |lo: f64, hi: f64| hi.min(b) - lo.max(a) > SAME_PLACE;
        if metal.iter().any(|m| holds(m.0, m.1)) || rims.iter().any(|s| holds(s.from, s.to)) {
            let start = match from {
                Some(at) => -left_end(-at, back.clone(), rims.iter().map(turned), hair)?,
                None => a,
            };
            let end = match next {
                Some((at, _)) => left_end(at, metal.iter().copied(), rims.iter().copied(), hair)?,
                None => b,
            };
            left.push((start, end));
        }
        if let Some((_, to)) = next {
            from = Some(from.map_or(to, |f| f.max(to)));
        }
    }
    Some(left)
}

/// What is left of a bore along a panel once bends are put on the panel: it is in the panel's own metal,
/// and not in a bend that starts at a rim it comes out of. Its parts in order, none where a bend took
/// all the metal it was in; the bore as it was where no bend starts within its width. An end past the
/// panel stays, where none of `starts` is on the next rim on that side: a bore runs on so in metal
/// folded up before.
///
/// Lengths are along the bore: `bore` its two ends, the lower first; `metal` where its axis runs in the
/// panel's material, `rims` the outline of that within the bore's width ([`stretches_in_band`]), and
/// `starts` the lines the bends start at, as far as they lie in it. At a bend that starts square to the
/// bore a part ends on that line; at a slant, `hair` past where its whole width is out, for
/// [`ground_past_rim`] to give back what the bend has of it.
pub fn bore_between_bends(
    bore: (f64, f64),
    metal: &[(f64, f64)],
    rims: &[BandStretch],
    starts: &[BandStretch],
    hair: f64,
) -> Vec<(f64, f64)> {
    if starts.is_empty() {
        return vec![bore];
    }
    // The runs of the panel's metal within the bore's width: where its axis is in it, and where a rim
    // at a slant leaves part of the width in it.
    let mut cells: Vec<(f64, f64)> = metal
        .iter()
        .copied()
        .chain(rims.iter().map(|s| (s.from, s.to)))
        .filter(|c| c.1 - c.0 > SAME_PLACE)
        .collect();
    cells.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut runs: Vec<(f64, f64)> = Vec::with_capacity(cells.len());
    for c in cells {
        match runs.last_mut() {
            Some(last) if c.0 <= last.1 + SAME_PLACE => last.1 = last.1.max(c.1),
            _ => runs.push(c),
        }
    }
    let near = |a: f64, b: f64| (a - b).abs() <= 10.0 * SAME_PLACE;
    // How far past the end of a run a part goes where a bend starts there.
    let past = |s: &BandStretch| {
        if s.to - s.from > 10.0 * SAME_PLACE {
            hair
        } else {
            0.0
        }
    };
    let bend_after = |r: &(f64, f64)| starts.iter().find(|s| near(s.to, r.1)).map(past);
    let bend_before = |r: &(f64, f64)| starts.iter().find(|s| near(s.from, r.0)).map(past);
    let (within, beside): (Vec<_>, Vec<_>) = runs
        .iter()
        .copied()
        .partition(|r| r.1.min(bore.1) - r.0.max(bore.0) > SAME_PLACE);
    let (Some(first), Some(last)) = (within.first(), within.last()) else {
        // In none of the panel's metal: what it was in is a new bend's where one starts at the run next
        // to it on either side.
        let left = beside.iter().rfind(|r| r.0 < bore.0);
        let right = beside.iter().find(|r| r.0 >= bore.0);
        let taken = left.and_then(bend_after).is_some() || right.and_then(bend_before).is_some();
        return if taken || beside.is_empty() {
            Vec::new()
        } else {
            vec![bore]
        };
    };
    // Past the outer runs, only a bend on the facing rim of the run next to them takes anything: the
    // bore may run on in metal folded up before, whatever is bent farther off.
    let bend_facing_first = beside
        .iter()
        .rfind(|r| r.0 < first.0)
        .and_then(bend_after)
        .is_some();
    let bend_facing_last = beside
        .iter()
        .find(|r| r.0 > last.0)
        .and_then(bend_before)
        .is_some();
    let mut parts = Vec::with_capacity(within.len());
    let mut from = match bend_before(first) {
        None if !bend_facing_first => bore.0,
        past => bore.0.max(first.0 - past.unwrap_or(hair)),
    };
    for (r, next) in within.iter().zip(within.iter().skip(1)) {
        let (after, before) = (bend_after(r), bend_before(next));
        if after.is_none() && before.is_none() {
            continue;
        }
        let half = (next.0 - r.1) * 0.5;
        parts.push((from, r.1 + after.unwrap_or(hair).min(half)));
        from = next.0 - before.unwrap_or(hair).min(half);
    }
    let to = match bend_after(last) {
        None if !bend_facing_last => bore.1,
        past => bore.1.min(last.1 + past.unwrap_or(hair)),
    };
    parts.push((from, to));
    parts
}

/// Where a bend starts on a panel: `setback` into the panel's material from the bend's line there, which
/// has the material on its left. `None` for a line of no length.
pub fn bend_start(line: [Vec2; 2], setback: f64) -> Option<[Vec2; 2]> {
    let [a, b] = line;
    let back = (b - a).normalized()?.perp() * setback;
    Some([a + back, b + back])
}

/// Of a bore that came out of a panel by a slanted rim ([`bore_along`]), the ground past that rim
/// that a bend put on it later takes up: a rectangle on the rim's outer side, as long as the rim,
/// that holds all the bore reaches there. The bore was the panel's alone, and must leave the bend
/// whole. `None` for a bore that does not end at this rim (one that ends short of it, or passes
/// it, the rim having moved back since), or ends at it square, a hair past.
///
/// The bore runs from `base` along the unit `axis` for `height`, in the panel's chart, with
/// `radius`; `line` is the bend's line on the panel, its material on the left, `setback` past the
/// line where the bend starts; `hair` is how far past a rim a bore runs. The rim the bend was put
/// on is where it starts, for a bend outside it, or its line, for one inside it.
pub fn ground_past_rim(
    base: Vec3,
    axis: Vec3,
    height: f64,
    radius: f64,
    line: [Vec2; 2],
    setback: f64,
    hair: f64,
) -> Option<[Vec2; 4]> {
    [bend_start(line, setback)?, line]
        .into_iter()
        .find_map(|rim| ground_past(base, axis, height, radius, rim, hair))
}

/// [`ground_past_rim`] of the one rim `rim`, its material on the left.
fn ground_past(
    base: Vec3,
    axis: Vec3,
    height: f64,
    radius: f64,
    rim: [Vec2; 2],
    hair: f64,
) -> Option<[Vec2; 4]> {
    let (p, u) = (Vec2::new(base.x, base.y), Vec2::new(axis.x, axis.y));
    let [a, b] = rim;
    let on = stretches_in_band(&[Seg2::Line { a, b }], p, u, radius - SIDE_SLACK, hair)
        .first()
        .copied()?;
    let slant = on.to - on.from;
    if slant <= 10.0 * SAME_PLACE {
        return None;
    }
    let out = -(b - a).normalized()?.perp();
    let end = if out.dot(u) > 0.0 {
        height.max(0.0) - (on.to + hair)
    } else {
        (on.from - hair) - height.min(0.0)
    };
    if end.abs() > 10.0 * SAME_PLACE {
        return None;
    }
    let far = out * (slant + hair + 2.0 * radius);
    Some([b, a, a + far, b + far])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_1_SQRT_2, PI};

    const HAIR: f64 = 0.08;

    fn outline(points: &[[f64; 2]]) -> Vec<Seg2> {
        points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(a, b)| Seg2::Line {
                a: (*a).into(),
                b: (*b).into(),
            })
            .collect()
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    /// A drill of radius 2 through (0, 0) along x, over `drill`, out of the panel `segs` whose
    /// material its axis runs through over `axis`.
    fn bore(segs: &[Seg2], drill: (f64, f64), axis: Option<(f64, f64)>) -> Option<BoreAlong> {
        let band = stretches_in_band(segs, Vec2::ZERO, Vec2::X, 2.0 - SIDE_SLACK, HAIR * 0.25);
        bore_along(drill, axis, &band, HAIR)
    }

    /// A panel from x = 0 to 20, both rims square to the drill: the axis's own ends, exactly, a
    /// hair past; and a blind hole 7 deep ends at 7.
    #[test]
    fn a_square_rim_ends_a_bore_where_its_axis_leaves() {
        let panel = outline(&[[0.0, -9.0], [20.0, -9.0], [20.0, 9.0], [0.0, 9.0]]);
        let through = BoreAlong {
            at: (0.0, 20.0),
            past: (HAIR, HAIR),
        };
        assert_eq!(bore(&panel, (-3.0, 30.0), Some((0.0, 20.0))), Some(through));
        let blind = BoreAlong {
            at: (0.0, 7.0),
            past: (HAIR, 0.0),
        };
        assert_eq!(bore(&panel, (-3.0, 7.0), Some((0.0, 20.0))), Some(blind));
        // A rim along the drill's side is not in its way, and a panel beside it is missed.
        let beside = outline(&[[0.0, 2.0], [20.0, 2.0], [20.0, 9.0], [0.0, 9.0]]);
        assert_eq!(bore(&beside, (-3.0, 30.0), None), None);
    }

    /// Rims at 45 degrees: x = y at the start and x = 20 + y at the end. Over the drill's sides,
    /// y = -2 to 2, the first runs from x = -2 and the second on to x = 22.
    #[test]
    fn a_slanted_rim_ends_a_bore_where_its_whole_width_is_out() {
        let panel = outline(&[[-9.0, -9.0], [11.0, -9.0], [29.0, 9.0], [9.0, 9.0]]);
        let axis = Some((0.0, 20.0));
        let run = |drill| {
            let b = bore(&panel, drill, axis).expect("it meets the panel");
            (b.at.0 - b.past.0, b.at.1 + b.past.1)
        };
        let (from, to) = run((-5.0, 30.0));
        assert!(
            near(from, -2.0 - HAIR) && near(to, 22.0 + HAIR),
            "{from} {to}"
        );
        // A drill that ends within the slant ends there, before its axis is out and after.
        for end in [19.0, 21.0] {
            assert_eq!(run((-5.0, end)).1, end);
        }
        // So does one that starts within it.
        assert_eq!(run((-1.0, 30.0)).0, -1.0);
    }

    /// A tab from x = 24 to 30 that reaches down to y = 1, past a square rim at x = 20: its lower
    /// side lies in the band. The drill takes of it what it reaches.
    #[test]
    fn a_bore_takes_what_comes_back_into_its_width() {
        let panel = outline(&[
            [0.0, -9.0],
            [20.0, -9.0],
            [20.0, 6.0],
            [24.0, 6.0],
            [24.0, 1.0],
            [30.0, 1.0],
            [30.0, 9.0],
            [0.0, 9.0],
        ]);
        let axis = Some((0.0, 20.0));
        let end = |to: f64| bore(&panel, (-3.0, to), axis).map(|b| b.at.1 + b.past.1);
        assert!(end(40.0).is_some_and(|e| near(e, 30.0 + HAIR)));
        assert_eq!(end(27.0), Some(27.0));
        assert_eq!(end(22.0), Some(20.0 + HAIR));
        // The tab alone, clear of the axis, is still met.
        let b = bore(&panel, (22.0, 40.0), axis).expect("the tab");
        assert!(b.at.0 <= 24.0 - HAIR * 0.9 && near(b.at.1 + b.past.1, 30.0 + HAIR));
    }

    /// A round end of radius 5 about (15, 3), from (15, -2) round by (20, 3) to (15, 8): the axis
    /// y = 0 leaves it at 15 + 4 = 19, and the drill's side y = 2 at 15 + sqrt(24). The bow of a
    /// circle of radius 5 about (15, 1) reaches x = 20 inside the band, at y = 1.
    #[test]
    fn a_round_rim_is_read_at_its_furthest_inside_the_band() {
        let end = |cy: f64| {
            let rim = Seg2::Arc {
                center: Vec2::new(15.0, cy),
                radius: 5.0,
                start: -PI / 2.0,
                sweep: PI,
            };
            let band = stretches_in_band(&[rim], Vec2::ZERO, Vec2::X, 2.0 - SIDE_SLACK, 0.01);
            assert!(band.iter().any(|s| s.across), "{band:?}");
            band.iter().map(|s| s.to).fold(f64::MIN, f64::max)
        };
        assert!(near(end(3.0), 15.0 + 24f64.sqrt()), "{}", end(3.0));
        assert!(near(end(1.0), 20.0), "{}", end(1.0));
        // A circle that dips into the band from above, about (15, 6): the lines y = 2 cut it at
        // 15 - 3 and 15 + 3, and it never meets the axis.
        let hole = Seg2::Arc {
            center: Vec2::new(15.0, 6.0),
            radius: 5.0,
            start: 0.3,
            sweep: -2.0 * PI,
        };
        let band = stretches_in_band(&[hole], Vec2::ZERO, Vec2::X, 2.0 - SIDE_SLACK, 0.01);
        assert!(
            matches!(band.as_slice(), [s] if near(s.from, 12.0) && near(s.to, 18.0) && !s.across),
            "{band:?}"
        );
    }

    /// A parabola x = 20 + y^2 / 4 over y = -4 to 4, a conic of weight 1 with its apex control at
    /// (16, 0): within the band it runs from 20 to 21.
    #[test]
    fn a_free_form_rim_is_read_by_its_chords() {
        let rim = Seg2::Conic {
            a: Vec2::new(24.0, -4.0),
            apex: Vec2::new(16.0, 0.0),
            b: Vec2::new(24.0, 4.0),
            w: 1.0,
        };
        let band = stretches_in_band(&[rim], Vec2::ZERO, Vec2::X, 2.0, 1e-3);
        assert!(
            matches!(band.as_slice(), [s] if s.across && (s.from - 20.0).abs() < 2e-3 && (s.to - 21.0).abs() < 4e-3),
            "{band:?}"
        );
    }

    /// The rim x = 20 + y, material before it. A bore out of it ends at 22 and a hair; one that
    /// ends short of it, runs on past it, or came out of a square rim, leaves no ground to give.
    #[test]
    fn a_bend_on_a_slanted_rim_takes_the_ground_past_it() {
        let rim = [Vec2::new(11.0, -9.0), Vec2::new(29.0, 9.0)];
        let ground =
            |height: f64, rim| ground_past_rim(Vec3::ZERO, Vec3::X, height, 2.0, rim, 0.0, HAIR);
        let [b, a, c, _] = ground(22.0 + HAIR, rim).expect("it ends at the rim");
        assert_eq!([a, b], rim);
        // Square to the rim, to its outer side, further than the drill's far corner.
        assert!(near((c - a).dot(b - a), 0.0) && (c - a).dot(Vec2::X) * FRAC_1_SQRT_2 > 2.0);
        assert_eq!(ground(20.0, rim), None);
        assert_eq!(ground(35.0, rim), None);
        let square = [Vec2::new(20.0, -9.0), Vec2::new(20.0, 9.0)];
        assert_eq!(ground(20.0 + HAIR, square), None);
    }

    /// A bend outside the rim x = 20 + y has its line `setback` past it, and one inside the rim
    /// has it on the rim: either way the ground starts at the rim. A bore that ends at neither
    /// leaves none.
    #[test]
    fn a_bend_starts_a_setback_before_its_line() {
        let rim = [Vec2::new(11.0, -9.0), Vec2::new(29.0, 9.0)];
        let past = Vec2::new(FRAC_1_SQRT_2, -FRAC_1_SQRT_2) * 3.0;
        let line = rim.map(|q| q + past);
        let ground =
            |line, height: f64| ground_past_rim(Vec3::ZERO, Vec3::X, height, 2.0, line, 3.0, HAIR);
        for line in [line, rim] {
            let [b, a, _, _] = ground(line, 22.0 + HAIR).expect("it ends at the rim");
            assert!(
                a.dist(rim[0]) < 1e-9 && b.dist(rim[1]) < 1e-9,
                "{a:?} {b:?}"
            );
        }
        assert_eq!(ground(line, 24.0), None);
    }

    /// A rectangle from `x0` to `x1` along the drill and `y0` to `y1` across it, `skew` further along
    /// at its upper side: where the axis runs in it, and its outline in the drill's width.
    fn piece(x: (f64, f64), y: (f64, f64), skew: f64) -> (Vec<(f64, f64)>, Vec<BandStretch>) {
        let segs = outline(&[[x.0, y.0], [x.1, y.0], [x.1 + skew, y.1], [x.0 + skew, y.1]]);
        let shift = skew * -y.0 / (y.1 - y.0);
        let axis = (y.0 < 0.0 && y.1 > 0.0).then_some((x.0 + shift, x.1 + shift));
        let band = stretches_in_band(&segs, Vec2::ZERO, Vec2::X, 2.0 - SIDE_SLACK, HAIR * 0.25);
        (axis.into_iter().collect(), band)
    }

    /// A bore through a panel from x = 0 to 30 and on from 40 to 70, and what is added in the notch
    /// between: the whole of it, one side of it, its middle, and a strip past the rim.
    #[test]
    fn a_bore_ends_where_metal_added_later_starts() {
        let (one, other) = (
            piece((0.0, 30.0), (-9.0, 9.0), 0.0),
            piece((40.0, 70.0), (-9.0, 9.0), 0.0),
        );
        let metal = [one.0, other.0].concat();
        let rims = [one.1, other.1].concat();
        let whole = (-HAIR, 70.0 + HAIR);
        let left = |x, y, skew| {
            let (added, band) = piece(x, y, skew);
            bore_left(whole, &metal, &rims, &added, &band, HAIR)
        };
        let wide = (-9.0, 9.0);
        assert_eq!(
            left((30.0, 40.0), wide, 0.0),
            Some(vec![(-HAIR, 30.0), (40.0, 70.0 + HAIR)])
        );
        // Open beside it, the rest ends short of the added rim.
        assert_eq!(
            left((30.0, 35.0), wide, 0.0),
            Some(vec![(-HAIR, 30.0), (35.0 + HAIR, 70.0 + HAIR)])
        );
        assert_eq!(
            left((34.0, 36.0), wide, 0.0),
            Some(vec![(-HAIR, 34.0 - HAIR), (36.0 + HAIR, 70.0 + HAIR)])
        );
        // The hair a bore runs past the rim is in no strip put on there.
        assert_eq!(left((70.0, 80.0), wide, 0.0), Some(vec![(-HAIR, 70.0)]));
        // Beside the bore, along its side too, nothing changes.
        assert_eq!(left((30.0, 40.0), (2.0, 9.0), 0.0), Some(vec![whole]));
        // At a slant, or over half its width, no cylinder says it.
        assert_eq!(left((32.0, 36.0), wide, 1.0), None);
        assert_eq!(left((30.0, 40.0), (0.5, 9.0), 0.0), None);
        // Put on a rim over half its width, or at a slant, it leaves the bore up to that rim.
        assert_eq!(
            left((70.0, 80.0), (0.5, 9.0), 0.0),
            Some(vec![(-HAIR, 70.0)])
        );
        assert_eq!(
            left((-10.0, 0.0), (-9.0, 0.5), 0.0),
            Some(vec![(0.0, 70.0 + HAIR)])
        );
        // A blind hole of which only the run before the rim lies in the notch.
        let (added, band) = piece((30.0, 40.0), wide, 0.0);
        let blind = bore_left((39.0, 52.0), &metal, &rims, &added, &band, HAIR);
        assert_eq!(blind, Some(vec![(40.0, 52.0)]));
    }

    /// The panel of x = 0 to 30 and 40 to 70 again, and bends that start at its rims.
    #[test]
    fn a_bore_ends_where_a_bend_starts() {
        let (one, other) = (
            piece((0.0, 30.0), (-9.0, 9.0), 0.0),
            piece((40.0, 70.0), (-9.0, 9.0), 0.0),
        );
        let metal = [one.0, other.0].concat();
        let rims = [one.1, other.1].concat();
        let whole = (-HAIR, 70.0 + HAIR);
        let at = |x: f64| BandStretch {
            from: x,
            to: x,
            across: true,
        };
        let cut =
            |bore, starts: &[BandStretch]| bore_between_bends(bore, &metal, &rims, starts, HAIR);
        assert_eq!(cut(whole, &[]), vec![whole]);
        // On one side of the gap, and on both.
        assert_eq!(
            cut(whole, &[at(30.0)]),
            vec![(-HAIR, 30.0), (40.0 - HAIR, 70.0 + HAIR)]
        );
        assert_eq!(
            cut(whole, &[at(30.0), at(40.0)]),
            vec![(-HAIR, 30.0), (40.0, 70.0 + HAIR)]
        );
        // On the outer rims, which the gap between has nothing to do with.
        assert_eq!(cut(whole, &[at(0.0), at(70.0)]), vec![(0.0, 70.0)]);
        // A blind hole ends at its floor, and its run before the rim is short of a bend beyond the gap.
        assert_eq!(cut((39.0, 52.0), &[at(40.0)]), vec![(40.0, 52.0)]);
        assert_eq!(cut((39.0, 52.0), &[at(30.0)]), vec![(40.0 - HAIR, 52.0)]);
        // One wholly in what a bend took is gone.
        assert_eq!(cut((32.0, 38.0), &[at(40.0)]), vec![]);
        // The plate was folded up past x = 70 before: what was drilled there stays.
        assert_eq!(
            cut((-HAIR, 95.0), &[at(0.0), at(40.0)]),
            vec![(0.0, 30.0 + HAIR), (40.0, 95.0)]
        );
        assert_eq!(cut((90.0, 95.0), &[at(0.0)]), vec![(90.0, 95.0)]);
        // So does what was drilled in a bend on the gap's side, when the far rim of the other piece is
        // bent later.
        assert_eq!(cut((18.0, 36.0), &[at(70.0)]), vec![(18.0, 36.0)]);
        assert_eq!(cut((34.0, 52.0), &[at(0.0)]), vec![(34.0, 52.0)]);
    }

    /// Two strips at a slant, their rims over 1 along the bore in its width: a bend on the first ends
    /// the bore a hair past where its whole width is out, where the ground past the rim is given back.
    #[test]
    fn a_bore_ends_past_a_slanted_rim_a_bend_starts_at() {
        let (one, other) = (
            piece((0.0, 30.0), (-8.0, 8.0), 4.0),
            piece((40.0, 70.0), (-8.0, 8.0), 4.0),
        );
        let metal = [one.0, other.0].concat();
        let rims = [one.1, other.1].concat();
        let rim = [Vec2::new(30.0, -8.0), Vec2::new(34.0, 8.0)];
        let starts = stretches_in_band(
            &[Seg2::Line {
                a: rim[0],
                b: rim[1],
            }],
            Vec2::ZERO,
            Vec2::X,
            2.0 - SIDE_SLACK,
            HAIR,
        );
        let parts = bore_between_bends((-3.0, 80.0), &metal, &rims, &starts, HAIR);
        assert!(
            matches!(parts.as_slice(), [a, b] if near(a.0, -3.0) && near(a.1, 32.5 + HAIR) && near(b.0, 41.5 - HAIR) && near(b.1, 80.0)),
            "{parts:?}"
        );
        let height = parts[0].1 - parts[0].0;
        let base = Vec3::X * parts[0].0;
        assert!(ground_past_rim(base, Vec3::X, height, 2.0, rim, 0.0, HAIR).is_some());
    }

    /// Nothing is read of a band of no width or of points that are not numbers, and nothing
    /// panics.
    #[test]
    fn hostile_numbers_read_as_nothing() {
        let bad = Vec2::new(f64::NAN, f64::INFINITY);
        let segs = [
            Seg2::Line {
                a: bad,
                b: Vec2::ZERO,
            },
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 1.0,
                start: f64::NAN,
                sweep: f64::INFINITY,
            },
        ];
        assert!(stretches_in_band(&segs, Vec2::ZERO, Vec2::X, 1.0, 0.1).is_empty());
        assert!(stretches_in_band(&segs, Vec2::ZERO, Vec2::X, f64::NAN, 0.1).is_empty());
    }
}
