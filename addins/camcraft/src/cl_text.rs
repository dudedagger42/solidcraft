//! Reads the toolpath text CamCraft writes into a sim job (`plan/NN.cl`), for display only.
//!
//! Our own reader of the format as CamCraft's docs and header describe it: a header with version,
//! scale and move count; `START x y z`; then one move a line, whole numbers in 0.001 mm. Lines this
//! reader does not know are refused with their line number: a picture with a move missing would be
//! worse than none. Drill cycles, tilted or rotary moves and torch records are not read yet.

use craft_addin::craft_channel::overlay::{FieldInfo, Legend, MAX_POINTS, MAX_POLYLINES, PointField, Polyline, Set};

/// Millimetres in one unit of the text.
const UNIT: f64 = 0.001;
/// An arc's two ends may differ this much in radius: both are rounded to the grid.
const RADIUS_SLACK: f64 = 0.01;
/// How far a short line may stray from its arc, in mm.
pub const ARC_TOLERANCE: f64 = 0.01;
/// The largest text read.
pub const MAX_BYTES: u64 = 64 << 20;
/// The host draws at most this many coloured pieces of a set, then leaves some out.
pub const HOST_PIECES: usize = 20_000;
/// A larger overlay message would not fit the channel (16 MiB).
const MAX_MESSAGE: usize = 15 << 20;

pub const OVERLAY_ID: &str = "camcraft-path";
const FIELD: &str = "move";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Rapid,
    Plunge,
    Cut,
}

impl Kind {
    /// The host has only a colour ramp, so each kind is a place on it.
    fn value(self) -> f64 {
        match self {
            Self::Rapid => 0.0,
            Self::Plunge => 1.0,
            Self::Cut => 2.0,
        }
    }
}

type Point = [f64; 3];

/// Moves of one kind in a row; the first point is where the tool stood before.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub kind: Kind,
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Path {
    pub runs: Vec<Run>,
    pub moves: usize,
}

impl Path {
    pub fn pieces(&self) -> usize {
        self.runs.iter().map(|r| r.points.len().saturating_sub(1)).sum()
    }

    fn push(&mut self, kind: Kind, from: Point, to: Point) {
        match self.runs.last_mut() {
            Some(r) if r.kind == kind => r.points.push(to),
            _ => self.runs.push(Run { kind, points: vec![from, to] }),
        }
    }
}

/// Reads one toolpath. `tolerance` is the largest gap between an arc and its short lines, in mm.
pub fn read(text: &str, tolerance: f64) -> Result<Path, String> {
    let mut lines = text.lines().enumerate().map(|(i, l)| (i + 1, l.trim())).filter(|(_, l)| !l.is_empty());
    let (_, header) = lines.next().ok_or("the toolpath file is empty")?;
    let declared = read_header(header)?;
    let mut path = Path::default();
    let mut at: Option<Point> = None;
    let mut started = false;
    for (n, line) in lines {
        let fail = |why: String| format!("toolpath line {n}: {why}");
        if line.starts_with(';') {
            let record: String = line.chars().take(40).collect();
            return Err(fail(format!("this add-in does not know the record \"{record}\"")));
        }
        let mut words = line.split_whitespace();
        let head = words.next().unwrap_or_default();
        let words: Vec<&str> = words.collect();
        if head == "START" {
            if started {
                return Err(fail("a second START".into()));
            }
            started = true;
            at = if words.is_empty() { None } else { Some(point(&words).map_err(fail)?.0) };
            continue;
        }
        let from = at.ok_or_else(|| fail("a move before the start position".into()))?;
        let (kind, is_arc) = match head {
            "Rapid" => (Kind::Rapid, false),
            "Plunge" => (Kind::Plunge, false),
            "Feed" => (Kind::Cut, false),
            "Arc" => (Kind::Cut, true),
            other => return Err(fail(format!("this add-in does not know the move \"{other}\""))),
        };
        let (to, rest) = point(&words).map_err(fail)?;
        let extra = read_extra(rest).map_err(fail)?;
        if is_arc {
            let arc = extra.arc(from, to).map_err(fail)?;
            arc.short_lines(tolerance, |p| {
                let last = path.runs.last().filter(|r| r.kind == kind).and_then(|r| r.points.last()).copied().unwrap_or(from);
                path.push(kind, last, p);
            });
        } else {
            if !extra.centre.is_empty() || extra.ccw.is_some() {
                return Err(fail(format!("a {head} move with arc words")));
            }
            path.push(kind, from, to);
        }
        at = Some(to);
        path.moves += 1;
    }
    if path.moves != declared {
        return Err(format!("the toolpath file states {declared} moves and holds {}", path.moves));
    }
    Ok(path)
}

/// `; HSMW-CL v2 scale=0.001mm moves=12` -> 12.
fn read_header(line: &str) -> Result<usize, String> {
    let words: Vec<&str> = line.trim_start_matches(';').split_whitespace().collect();
    let [name, version, scale, moves] = words.as_slice() else {
        return Err("the toolpath file does not start with the header this add-in knows".into());
    };
    if *name != "HSMW-CL" {
        return Err("the toolpath file does not start with the header this add-in knows".into());
    }
    match *version {
        "v1" | "v2" => {}
        "v3" => return Err("the toolpath has drill cycles, which this add-in cannot show yet".into()),
        "v4" => return Err("the toolpath has tilted or rotary moves, which this add-in cannot show yet".into()),
        other => return Err(format!("the toolpath format {other} is not one this add-in knows")),
    }
    if *scale != "scale=0.001mm" {
        return Err(format!("the toolpath's scale is not one this add-in knows: {scale}"));
    }
    moves.strip_prefix("moves=").and_then(|m| m.parse().ok()).ok_or_else(|| "the toolpath header has no move count".into())
}

fn number(word: &str) -> Result<f64, String> {
    // The grid is whole microns; 32 bits are 2 km, more than any machine.
    word.parse::<i32>().map(|n| f64::from(n) * UNIT).map_err(|_| format!("\"{word}\" is not a whole number of microns"))
}

/// The three coordinates and the words after them.
fn point<'a, 'b>(words: &'a [&'b str]) -> Result<(Point, &'a [&'b str]), String> {
    match words {
        [x, y, z, rest @ ..] => Ok(([number(x)?, number(y)?, number(z)?], rest)),
        _ => Err("three coordinates are needed".into()),
    }
}

#[derive(Default)]
struct Extra {
    centre: Vec<(char, f64)>,
    ccw: Option<bool>,
}

fn read_extra(words: &[&str]) -> Result<Extra, String> {
    let mut out = Extra::default();
    for w in words {
        let mut chars = w.chars();
        let key = chars.next().unwrap_or_default();
        let value = chars.as_str();
        match key {
            // The feed is checked and not shown.
            'F' => {
                value.parse::<i64>().map_err(|_| format!("\"{w}\" is not a feed"))?;
            }
            'I' | 'J' | 'K' => out.centre.push((key, number(value)?)),
            'S' if out.ccw.is_none() && value == "1" => out.ccw = Some(true),
            'S' if out.ccw.is_none() && value == "-1" => out.ccw = Some(false),
            _ => return Err(format!("this add-in does not know the word \"{w}\"")),
        }
    }
    Ok(out)
}

/// An arc in its own frame: `u`, `v` right-handed about the plane's positive normal `w`, so
/// counterclockwise is a growing angle in every plane (the G2/G3 rule of RS-274).
struct Arc {
    axes: Axes,
    centre: (f64, f64),
    start: (f64, f64),
    radius: (f64, f64),
    /// Signed, in radians.
    sweep: f64,
    along: (f64, f64),
    to: Point,
}

#[derive(Clone, Copy)]
enum Axes {
    Xy,
    Zx,
    Yz,
}

impl Axes {
    fn split(self, p: Point) -> (f64, f64, f64) {
        let [x, y, z] = p;
        match self {
            Self::Xy => (x, y, z),
            Self::Zx => (z, x, y),
            Self::Yz => (y, z, x),
        }
    }

    fn join(self, u: f64, v: f64, w: f64) -> Point {
        match self {
            Self::Xy => [u, v, w],
            Self::Zx => [v, w, u],
            Self::Yz => [w, u, v],
        }
    }
}

impl Extra {
    fn arc(&self, from: Point, to: Point) -> Result<Arc, String> {
        let ccw = self.ccw.ok_or("an arc without its direction")?;
        let (axes, centre) = match self.centre.as_slice() {
            [('I', x), ('J', y)] => (Axes::Xy, (*x, *y)),
            [('I', x), ('K', z)] => (Axes::Zx, (*z, *x)),
            [('J', y), ('K', z)] => (Axes::Yz, (*y, *z)),
            _ => return Err("an arc needs a centre of two words, I J, I K or J K".into()),
        };
        let (u0, v0, w0) = axes.split(from);
        let (u1, v1, w1) = axes.split(to);
        let polar = |u: f64, v: f64| ((v - centre.1).atan2(u - centre.0), (u - centre.0).hypot(v - centre.1));
        let ((a0, r0), (a1, r1)) = (polar(u0, v0), polar(u1, v1));
        if r0 < UNIT || r1 < UNIT || (r0 - r1).abs() > RADIUS_SLACK {
            return Err(format!("the arc's ends are {r0:.3} mm and {r1:.3} mm from its centre"));
        }
        // The same start and end is a full circle.
        let full = (u0 - u1).abs() < UNIT / 2.0 && (v0 - v1).abs() < UNIT / 2.0;
        let turn = std::f64::consts::TAU;
        let sweep = match (full, ccw) {
            (true, true) => turn,
            (true, false) => -turn,
            (false, true) => (a1 - a0).rem_euclid(turn),
            (false, false) => -(a0 - a1).rem_euclid(turn),
        };
        Ok(Arc { axes, centre, start: (a0, w0), radius: (r0, r1), sweep, along: (w0, w1), to })
    }
}

impl Arc {
    /// Every point after the start; the last is the stated end itself.
    fn short_lines(&self, tolerance: f64, mut each: impl FnMut(Point)) {
        let r = self.radius.0.max(self.radius.1);
        let widest = std::f64::consts::FRAC_PI_4;
        // A chord over the angle s strays r * (1 - cos(s / 2)).
        let step = if tolerance > 0.0 && tolerance < r { (2.0 * (1.0 - tolerance / r).acos()).clamp(1e-3, widest) } else { widest };
        let n = (self.sweep.abs() / step).ceil().clamp(1.0, 10_000.0) as u32;
        for i in 1..n {
            let t = f64::from(i) / f64::from(n);
            let a = self.start.0 + self.sweep * t;
            let r = self.radius.0 + (self.radius.1 - self.radius.0) * t;
            let w = self.along.0 + (self.along.1 - self.along.0) * t;
            each(self.axes.join(self.centre.0 + r * a.cos(), self.centre.1 + r * a.sin(), w));
        }
        each(self.to);
    }
}

/// The toolpath as one overlay set over the body it was made for.
pub fn overlay(path: &Path, title: &str, body: &str, revision: u64) -> Result<Set, String> {
    let flat =
        |r: &Run| -> (Vec<f64>, Vec<Option<f64>>) { (r.points.iter().flatten().copied().collect(), vec![Some(r.kind.value()); r.points.len()]) };
    let line = |(points, values): (Vec<f64>, Vec<Option<f64>>)| Polyline { points, fields: vec![PointField { name: FIELD.into(), values }] };
    let points: usize = path.runs.iter().map(|r| r.points.len()).sum();
    if path.runs.is_empty() {
        return Err("the toolpath has no moves to show".into());
    }
    if points > MAX_POINTS {
        return Err(format!("the toolpath has {points} points, more than SolidCraft can show"));
    }
    let lines = if path.runs.len() <= MAX_POLYLINES {
        path.runs.iter().map(flat).map(line).collect()
    } else {
        // Too many separate lines: one long one. Each run repeats the point it starts from, so the
        // colour still changes at a point and not along a move.
        let (mut all, mut values) = (Vec::with_capacity(points * 3), Vec::with_capacity(points));
        for (p, v) in path.runs.iter().map(flat) {
            all.extend(p);
            values.extend(v);
        }
        vec![line((all, values))]
    };
    let set = Set {
        id: OVERLAY_ID.into(),
        body: body.into(),
        revision,
        title: title.into(),
        fields: vec![FieldInfo { name: FIELD.into(), title: "0 rapid, 1 plunge, 2 cut".into(), unit: String::new(), low: 0.0, high: 2.0 }],
        color_by: FIELD.into(),
        legend: Legend::Own,
        lines,
        glyphs: vec![],
    };
    set.check()?;
    match serde_json::to_vec(&set) {
        Ok(bytes) if bytes.len() <= MAX_MESSAGE => Ok(set),
        Ok(_) => Err(format!("the toolpath has {points} points, too many to send to SolidCraft in one message")),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(version: u32, moves: usize, body: &str) -> String {
        format!("; HSMW-CL v{version} scale=0.001mm moves={moves}\n{body}\n")
    }

    fn near(a: Point, b: Point) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    #[test]
    fn straight_moves_become_runs_by_kind() {
        let t =
            text(1, 4, "START 0 0 5000\nRapid 10000 0 5000\nPlunge 10000 0 -1000 F250000\nFeed 20000 0 -1000 F800000\nFeed 20000 5000 -1000 F800000");
        let p = read(&t, ARC_TOLERANCE).unwrap();
        assert_eq!(p.moves, 4);
        assert_eq!(p.runs.iter().map(|r| r.kind).collect::<Vec<_>>(), [Kind::Rapid, Kind::Plunge, Kind::Cut]);
        assert_eq!(p.runs[2].points.len(), 3);
        assert!(near(p.runs[2].points[0], [10.0, 0.0, -1.0]));
        assert!(near(p.runs[2].points[2], [20.0, 5.0, -1.0]));
    }

    #[test]
    fn a_quarter_arc_stays_within_the_tolerance_and_turns_the_stated_way() {
        for (sense, middle) in [("S1", [7.0711, 7.0711]), ("S-1", [-7.0711, -7.0711])] {
            let p = read(&text(2, 1, &format!("START 10000 0 0\nArc 0 10000 0 F800000 I0 J0 {sense}")), 0.01).unwrap();
            let pts = &p.runs[0].points;
            assert!(pts.iter().all(|q| (q[0].hypot(q[1]) - 10.0).abs() < 1e-6), "every point is on the circle");
            for w in pts.windows(2) {
                let mid = ((w[0][0] + w[1][0]) / 2.0).hypot((w[0][1] + w[1][1]) / 2.0);
                assert!(10.0 - mid <= 0.01 + 1e-9, "a chord strays {}", 10.0 - mid);
            }
            let closest = pts.iter().map(|q| (q[0] - middle[0]).hypot(q[1] - middle[1])).fold(f64::MAX, f64::min);
            assert!(closest < 0.6, "{sense} passes {closest} mm from {middle:?}");
            assert!(near(*pts.last().unwrap(), [0.0, 10.0, 0.0]));
        }
    }

    #[test]
    fn a_helix_falls_evenly_and_equal_ends_are_a_full_circle() {
        let p = read(&text(2, 1, "START 5000 0 0\nArc 5000 0 -2000 F1 I0 J0 S-1"), 0.01).unwrap();
        let pts = &p.runs[0].points;
        assert!(pts.windows(2).all(|w| w[1][2] < w[0][2]));
        assert!(pts.iter().any(|q| q[0] < -4.9), "it goes round the far side");
        // Clockwise from +X heads for -Y.
        assert!(pts[1][1] < 0.0);
    }

    #[test]
    fn arcs_in_the_upright_planes_follow_the_g18_and_g19_rule() {
        // G18: from X10 Z0 to X0 Z10 about the origin, G2 is the short quarter.
        let p = read(&text(2, 1, "START 10000 0 0\nArc 0 0 10000 F1 I0 K0 S-1"), 0.01).unwrap();
        assert!(p.runs[0].points.iter().all(|q| q[0] > -1e-9 && q[2] > -1e-9 && q[1].abs() < 1e-9));
        // G19: from Y10 Z0 to Y0 Z10, G3 is the short quarter.
        let p = read(&text(2, 1, "START 0 10000 0\nArc 0 0 10000 F1 J0 K0 S1"), 0.01).unwrap();
        assert!(p.runs[0].points.iter().all(|q| q[1] > -1e-9 && q[2] > -1e-9 && q[0].abs() < 1e-9));
    }

    #[test]
    fn what_the_reader_does_not_know_is_refused_with_its_line() {
        let cases = [
            (text(3, 0, "START"), "drill cycles"),
            (text(4, 0, "START"), "tilted or rotary"),
            (text(9, 0, "START"), "format v9"),
            (text(1, 1, "START 0 0 0\nWarp 1 2 3"), "line 3"),
            (text(1, 1, "START 0 0 0\nFeed 1 2 3 A5000"), "\"A5000\""),
            (text(1, 1, "START 0 0 0\nFeed 1 2"), "three coordinates"),
            (text(1, 1, "START 0 0 0\nFeed 1.5 2 3"), "whole number"),
            (text(1, 1, "START\nFeed 1 2 3"), "before the start"),
            (text(1, 1, "START 0 0 0\n; TORCH ON C1\nFeed 1 2 3"), "TORCH ON"),
            (text(1, 2, "START 0 0 0\nFeed 1 2 3"), "states 2 moves and holds 1"),
            (text(2, 1, "START 10000 0 0\nArc 0 20000 0 F1 I0 J0 S1"), "from its centre"),
            (text(2, 1, "START 10000 0 0\nArc 0 10000 0 F1 I0 J0"), "direction"),
            (text(1, 1, "START 0 0 0\nFeed 1 2 3 I0 J0 S1"), "arc words"),
            ("; HSMW-CL v1 scale=1in moves=0\nSTART".into(), "scale"),
            ("G1 X0".into(), "header"),
            (String::new(), "empty"),
        ];
        for (t, what) in cases {
            let e = read(&t, 0.01).unwrap_err();
            assert!(e.contains(what), "{e:?} should mention {what}");
        }
    }

    #[test]
    fn the_overlay_obeys_the_schema_even_with_many_short_runs() {
        let p = read(&text(1, 2, "START 0 0 0\nRapid 1000 0 0\nFeed 2000 0 0"), 0.01).unwrap();
        let s = overlay(&p, "Pocket", "Part", 3).unwrap();
        assert_eq!((s.lines.len(), s.revision), (2, 3));

        let runs = (0..=MAX_POLYLINES)
            .map(|i| Run { kind: if i % 2 == 0 { Kind::Rapid } else { Kind::Cut }, points: vec![[i as f64, 0.0, 0.0], [i as f64 + 1.0, 0.0, 0.0]] })
            .collect();
        let s = overlay(&Path { runs, moves: 0 }, "Pocket", "Part", 3).unwrap();
        assert_eq!(s.lines.len(), 1);
        assert!(overlay(&Path::default(), "Pocket", "Part", 3).is_err());
    }
}
