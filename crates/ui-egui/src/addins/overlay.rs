//! What an add-in draws over the design (`overlay@0`), in the view and in pictures of it.
//!
//! - A set of results is polylines coloured by a value along them. It belongs to one mesh of a body
//!   and goes when that body changes.
//! - A move set is the moves of a machining setup, a colour for each kind and rapids dashed. It
//!   belongs to the setup: when a body it was computed for changes it stays, dimmed, the legend says
//!   so, and the add-in is told (`overlay.outdated`).
//!
//! The view draws one colour per line, so a result line is cut into runs of one step of the ramp.
//! Glyphs are not drawn yet.
use std::collections::BTreeSet;
use std::sync::Arc;

use cad_values::Vec3;
use craft_addin_host::AddinProcess;
use craft_addin_host::craft_channel::overlay::{self as wire, FieldInfo, Legend, MoveKind, MoveSet, Outdated, Set};
use serde_json::Value;
use solidcraft_engine::geom::Vec3Geom as _;
use solidcraft_theme::Tokens;

use super::design::{Sent, SentBody};
use crate::SolveApp;
use crate::ui_kit::{DetailKey, Details};

/// Most sets one add-in shows of one design.
const MAX_SETS: usize = 16;
/// Most points one add-in shows of one design, over all its sets.
const MAX_POINTS: usize = 1_000_000;
/// Most lines and most segments one set of results draws.
const MAX_LINES: usize = 20_000;
const MAX_SEGMENTS: usize = 200_000;
/// The ramp's steps, finest first; a set over the caps tries each in turn.
const STEPS: [usize; 4] = [32, 16, 8, 4];
/// Most dashes one set draws. Zoomed in so far that it would take more, its rapids are drawn solid.
const MAX_DASHES: f64 = 20_000.0;
/// How wide the lines are, in pixels.
const RESULT_WIDTH: f64 = 3.0;
const MOVE_WIDTH: f64 = 1.6;
/// How opaque a set that is out of date is.
const DIMMED: f32 = 0.35;
/// A point without a value is this grey.
const NO_VALUE: [u8; 3] = [140, 140, 140];

/// What a run's colour stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Paint {
    /// Where on the ramp, 0 to 1; `None` without a value.
    Value(Option<f32>),
    Move(MoveKind),
}

/// Consecutive points drawn in one colour.
#[derive(Debug, Clone, PartialEq)]
struct Run {
    points: Vec<Vec3>,
    paint: Paint,
}

/// What a set was computed for.
enum Bound {
    /// One mesh of a body.
    Body { body: String, revision: u64 },
    /// A setup, with each body it was computed for: the mesh is `None` when it had changed already.
    Setup { setup: String, bodies: Vec<(String, u64, Option<SentBody>)>, outdated: bool },
}

struct Overlay {
    addin: String,
    /// The design it was made in: a set shows over no other.
    document: String,
    id: String,
    title: String,
    bound: Bound,
    runs: Arc<Vec<Run>>,
    points: usize,
    /// How far its rapids go in all, in millimetres.
    rapid: f64,
    /// The kinds of move in it.
    kinds: BTreeSet<MoveKind>,
    /// The field that colours it, of a set of results.
    field: Option<(FieldInfo, Legend)>,
    generation: u64,
}

impl Overlay {
    fn outdated(&self) -> bool {
        matches!(self.bound, Bound::Setup { outdated: true, .. })
    }
}

/// Every set the running add-ins show.
#[derive(Default)]
pub(super) struct Shown {
    sets: Vec<Overlay>,
    /// Counts every set shown and every one that went out of date or back.
    changes: u64,
}

pub(super) fn takes(method: &str) -> bool {
    [wire::SHOW, wire::SHOW_MOVES, wire::CLEAR].contains(&method)
}

/// Tells the add-in whether a move set still fits the design, if it knows the message.
pub(super) fn tell(process: &AddinProcess, told: &Outdated) {
    if process.negotiated.minor(wire::OVERLAY, wire::MAJOR).is_some_and(|minor| minor >= 1)
        && let Err(e) = process.conn.notify(wire::OUTDATED, told)
    {
        log::warn!("add-in {}: {} was not sent: {}", process.hello.addin.id, wire::OUTDATED, e.message());
    }
}

impl Shown {
    /// Takes one overlay message of add-in `addin`, which was sent `sent`. `Ok(Some(_))` is a move
    /// set that is out of date already; an error is why nothing of the message is drawn.
    pub fn take(&mut self, addin: &str, method: &str, params: Value, sent: &Sent) -> Result<Option<Outdated>, String> {
        match method {
            wire::CLEAR => {
                let which = serde_json::from_value::<wire::Clear>(params).map_err(|e| e.to_string())?.id;
                self.clear(addin, which.as_deref());
                Ok(None)
            }
            wire::SHOW => self.take_results(addin, serde_json::from_value(params).map_err(|e| e.to_string())?, sent).map(|()| None),
            _ => self.take_moves(addin, serde_json::from_value(params).map_err(|e| e.to_string())?, sent),
        }
    }

    fn take_results(&mut self, addin: &str, set: Set, sent: &Sent) -> Result<(), String> {
        set.check()?;
        if sent.body(&set.body, set.revision).is_none() {
            // The body changed while the add-in worked: it computes again from the new one.
            self.clear(addin, Some(&set.id));
            log::info!("add-in {addin}: overlay `{}` is for a mesh of {} that changed since", set.id, set.body);
            return Ok(());
        }
        if !set.glyphs.is_empty() {
            log::warn!("add-in {addin}: overlay `{}`: its {} glyph sets are not drawn", set.id, set.glyphs.len());
        }
        let Some(field) = set.fields.iter().find(|f| f.name == set.color_by).cloned() else { return Ok(()) };
        let (runs, thinned) = result_runs(&set, &field);
        if thinned {
            log::info!("add-in {addin}: overlay `{}` has more points than one set draws; some were left out", set.id);
        }
        self.put(Overlay {
            addin: addin.to_owned(),
            document: sent.document.clone(),
            id: set.id,
            title: set.title,
            bound: Bound::Body { body: set.body, revision: set.revision },
            points: runs.iter().map(|r| r.points.len()).sum(),
            runs: Arc::new(runs),
            rapid: 0.0,
            kinds: BTreeSet::new(),
            field: Some((field, set.legend)),
            generation: 0,
        })
    }

    fn take_moves(&mut self, addin: &str, set: MoveSet, sent: &Sent) -> Result<Option<Outdated>, String> {
        set.check()?;
        let mut document = None;
        let mut bodies = Vec::new();
        for of in set.bodies {
            let made_for =
                sent.document_of(of.revision).ok_or_else(|| format!("overlay `{}`: {} never had revision {}", set.id, of.body, of.revision))?;
            if *document.get_or_insert(made_for) != made_for {
                return Err(format!("overlay `{}`: its bodies are of different designs", set.id));
            }
            let mesh = sent.body(&of.body, of.revision).cloned();
            bodies.push((of.body, of.revision, mesh));
        }
        let document = document.unwrap_or(&sent.document).to_owned();
        let runs: Vec<Run> = set.moves.iter().map(|m| Run { points: points_of(&m.points), paint: Paint::Move(m.kind) }).collect();
        // Judged when its design is shown; the bodies sent now may be another's.
        let outdated = document == sent.document && !fits(&bodies, sent);
        let told = outdated.then(|| Outdated { id: set.id.clone(), setup: set.setup.clone(), outdated });
        self.put(Overlay {
            addin: addin.to_owned(),
            document,
            id: set.id,
            title: set.title,
            bound: Bound::Setup { setup: set.setup, bodies, outdated },
            points: runs.iter().map(|r| r.points.len()).sum(),
            kinds: set.moves.iter().map(|m| m.kind).collect(),
            rapid: runs.iter().filter(|r| r.paint == Paint::Move(MoveKind::Rapid)).map(length).sum(),
            runs: Arc::new(runs),
            field: None,
            generation: 0,
        })?;
        Ok(told)
    }

    /// Shows a set in the place of the one with its id.
    fn put(&mut self, mut set: Overlay) -> Result<(), String> {
        self.clear(&set.addin, Some(&set.id));
        let beside = || self.sets.iter().filter(|o| o.addin == set.addin && o.document == set.document);
        if beside().count() >= MAX_SETS {
            return Err(format!("overlay `{}`: more than {MAX_SETS} sets", set.id));
        }
        if beside().map(|o| o.points).sum::<usize>() + set.points > MAX_POINTS {
            return Err(format!("overlay `{}`: more than {MAX_POINTS} points in all its sets", set.id));
        }
        self.changes += 1;
        set.generation = self.changes;
        self.sets.push(set);
        Ok(())
    }

    /// Takes away the add-in's set `which`, or all of them.
    pub fn clear(&mut self, addin: &str, which: Option<&str>) {
        self.sets.retain(|o| o.addin != addin || which.is_some_and(|which| o.id != which));
    }

    /// The revision of a mesh of body `name` that a move set of the add-in was computed for.
    pub fn known(&self, addin: &str, name: &str, is: impl Fn(&SentBody) -> bool) -> Option<u64> {
        let of = |o: &Overlay| match &o.bound {
            Bound::Setup { bodies, .. } => bodies.iter().filter(|(body, ..)| body == name).find_map(|(_, revision, mesh)| {
                let mesh = mesh.as_ref()?;
                is(mesh).then_some(*revision)
            }),
            Bound::Body { .. } => None,
        };
        self.sets.iter().filter(|o| o.addin == addin).find_map(of)
    }

    /// Judges the add-in's sets against the bodies it was sent last: results for a mesh that is
    /// gone go, move sets go out of date or come back. Returns what changed.
    pub fn refresh(&mut self, addin: &str, sent: &Sent) -> Vec<Outdated> {
        let ours = |o: &Overlay| o.addin == addin && o.document == sent.document;
        self.sets.retain(|o| match &o.bound {
            Bound::Body { body, revision } => !ours(o) || sent.body(body, *revision).is_some(),
            Bound::Setup { .. } => true,
        });
        let mut told = Vec::new();
        for o in self.sets.iter_mut().filter(|o| ours(o)) {
            let Bound::Setup { setup, bodies, outdated } = &mut o.bound else { continue };
            let now = !fits(bodies, sent);
            if now != *outdated {
                *outdated = now;
                self.changes += 1;
                o.generation = self.changes;
                told.push(Outdated { id: o.id.clone(), setup: setup.clone(), outdated: now });
            }
        }
        told
    }
}

fn fits(bodies: &[(String, u64, Option<SentBody>)], sent: &Sent) -> bool {
    bodies.iter().all(|(body, revision, _)| sent.body(body, *revision).is_some())
}

fn points_of(flat: &[f64]) -> Vec<Vec3> {
    flat.as_chunks::<3>().0.iter().map(|[x, y, z]| Vec3::new(*x, *y, *z)).collect()
}

fn length(run: &Run) -> f64 {
    run.points.array_windows::<2>().map(|[a, b]| a.dist(*b)).sum()
}

/// Where a value falls on a ramp of `steps` steps between the field's ends.
fn on_ramp(value: Option<f64>, field: &FieldInfo, steps: usize) -> Option<f32> {
    let value = value?;
    let span = field.high - field.low;
    let t = if span > 0.0 { ((value - field.low) / span).clamp(0.0, 1.0) } else { 0.5 };
    let last = (steps - 1).max(1) as f64;
    Some(((t * last).round() / last) as f32)
}

/// One line of results as runs, a segment in the middle of its ends' values: every `stride`th
/// point, and the last. Returns how many segments that is.
fn line_runs(line: &wire::Polyline, field: &FieldInfo, steps: usize, stride: usize, out: &mut Vec<Run>) -> usize {
    let values = line.fields.iter().find(|f| f.name == field.name).map_or(&[][..], |f| f.values.as_slice());
    let points = points_of(&line.points);
    let last = points.len().saturating_sub(1);
    let kept: Vec<(Vec3, Option<f64>)> =
        points.into_iter().enumerate().filter(|(i, _)| i % stride == 0 || *i == last).map(|(i, p)| (p, values.get(i).copied().flatten())).collect();
    let mut current: Option<Run> = None;
    for [(a, from), (b, to)] in kept.array_windows::<2>() {
        let value = match (from, to) {
            (Some(from), Some(to)) => Some(0.5 * (from + to)),
            (from, to) => from.or(*to),
        };
        let paint = Paint::Value(on_ramp(value, field, steps));
        match current.as_mut().filter(|run| run.paint == paint) {
            Some(run) => run.points.push(*b),
            None => out.extend(current.replace(Run { points: vec![*a, *b], paint })),
        }
    }
    out.extend(current);
    kept.len().saturating_sub(1)
}

/// The runs of a set of results within the caps: fewer steps on the ramp first, then fewer points.
/// The flag says points were left out.
fn result_runs(set: &Set, field: &FieldInfo) -> (Vec<Run>, bool) {
    let longest = set.lines.iter().map(|l| l.points.len() / 3).max().unwrap_or(0).max(2);
    let mut stride = 1;
    loop {
        for steps in STEPS {
            let mut runs = Vec::new();
            let segments: usize = set.lines.iter().map(|line| line_runs(line, field, steps, stride, &mut runs)).sum();
            // At the longest stride every line is one segment, and the channel caps the lines.
            if (runs.len() <= MAX_LINES && segments <= MAX_SEGMENTS) || stride >= longest {
                return (runs, stride > 1);
            }
        }
        stride *= 2;
    }
}

/// The colours of the lines, read from the theme on the window's thread.
#[derive(Clone, Copy)]
struct Inks {
    ramp: [[f32; 3]; 3],
    moves: [egui::Color32; 4],
}

impl Inks {
    /// The moves take the continuity colours: four that stay apart in every colour vision mode.
    fn of(t: &Tokens) -> Self {
        let [lead, feed, rapid, plunge] = t.continuity;
        Self { ramp: t.analysis.curvature, moves: [rapid, feed, plunge, lead] }
    }

    fn of_move(&self, kind: MoveKind) -> egui::Color32 {
        let [rapid, feed, plunge, lead] = self.moves;
        match kind {
            MoveKind::Rapid => rapid,
            MoveKind::Feed => feed,
            MoveKind::Plunge => plunge,
            MoveKind::Lead => lead,
        }
    }

    fn of_value(&self, t: Option<f32>) -> egui::Color32 {
        let [r, g, b] = NO_VALUE;
        let Some(t) = t else { return egui::Color32::from_rgb(r, g, b) };
        let [low, middle, high] = self.ramp;
        let (from, to, part) = if t < 0.5 { (low, middle, t * 2.0) } else { (middle, high, t * 2.0 - 1.0) };
        solidcraft_theme::srgb(std::array::from_fn(|k| from[k] + (to[k] - from[k]) * part))
    }

    fn of_paint(&self, paint: Paint) -> egui::Color32 {
        match paint {
            Paint::Value(t) => self.of_value(t),
            Paint::Move(kind) => self.of_move(kind),
        }
    }
}

/// The sets the window shows now, to draw on any thread: the open add-in's over the open design.
pub(crate) struct Overlays {
    inks: Inks,
    sets: Vec<Drawn>,
}

struct Drawn {
    runs: Arc<Vec<Run>>,
    alpha: f32,
    rapid: f64,
}

fn shown(app: &SolveApp) -> impl Iterator<Item = &Overlay> {
    let addin = super::workspace::active_addin(app);
    app.addins.overlays.sets.iter().filter(move |o| Some(o.addin.as_str()) == addin && o.document == app.session.document_id)
}

/// Changes with what [`overlays`] draws at this zoom, colours aside; 0 while there is nothing.
pub(crate) fn overlay_key(app: &SolveApp) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let (mut any, mut dashed) = (false, false);
    for o in shown(app) {
        o.generation.hash(&mut h);
        (any, dashed) = (true, dashed || o.rapid > 0.0);
    }
    if !any {
        return 0;
    }
    if dashed {
        crate::viewport::dash_unit(app.cam.half_height()).to_bits().hash(&mut h);
    }
    h.finish().max(1)
}

pub(crate) fn overlays(app: &SolveApp) -> Overlays {
    let drawn = |o: &Overlay| Drawn { runs: o.runs.clone(), alpha: if o.outdated() { DIMMED } else { 1.0 }, rapid: o.rapid };
    Overlays { inks: Inks::of(&Tokens::view()), sets: shown(app).map(drawn).collect() }
}

impl Overlays {
    /// The lines, for a view of the given half height. Rapids are dashed as construction lines are.
    pub(crate) fn lines(&self, half_height: f64) -> Vec<solidcraft_viewport::SceneLine> {
        let unit = crate::viewport::dash_unit(half_height);
        let pattern = [0.3 * unit, 0.2 * unit];
        let mut out = Vec::new();
        for set in &self.sets {
            let dashed = set.rapid / (0.5 * unit) <= MAX_DASHES;
            for run in set.runs.iter() {
                let ink = self.inks.of_paint(run.paint);
                let width = if matches!(run.paint, Paint::Value(_)) { RESULT_WIDTH } else { MOVE_WIDTH };
                let line = |points: Vec<Vec3>| solidcraft_viewport::SceneLine {
                    points,
                    color: solidcraft_viewport::Rgb(ink.r(), ink.g(), ink.b()),
                    alpha: set.alpha,
                    width,
                    on_top: false,
                    motion_slot: 0,
                    sides: None,
                };
                if dashed && run.paint == Paint::Move(MoveKind::Rapid) {
                    out.extend(crate::viewport::dashes(&run.points, &pattern, 0.0).into_iter().map(|(a, b)| line(vec![a, b])));
                } else {
                    out.push(line(run.points.clone()));
                }
            }
        }
        out
    }
}

/// A number of a legend, with the digits that say something.
fn short(value: f64) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

/// What the colours in the view stand for, and which setups are out of date.
pub(crate) fn overlay_legend(app: &SolveApp) -> Option<Details> {
    let inks = Inks::of(&Tokens::view());
    let key = |colour, label: String, value: String, dashed| DetailKey {
        colour,
        pattern: dashed,
        label,
        numeric: !value.is_empty(),
        value,
        pattern_colour: None,
    };
    let (mut captions, mut keys) = (Vec::new(), Vec::new());
    for row in result_rows(shown(app).filter_map(|o| o.field.as_ref().map(|(field, legend)| (o.title.as_str(), field, *legend)))) {
        for (t, value) in [(0.0, row.low), (1.0, row.high)] {
            keys.push(key(inks.of_value(Some(t)), row.title.clone(), format!("{} {}", short(value), row.unit), false));
        }
    }
    let kinds: BTreeSet<MoveKind> = shown(app).flat_map(|o| o.kinds.iter().copied()).collect();
    for kind in kinds {
        let label = match kind {
            MoveKind::Rapid => tr!("addins.move_rapid"),
            MoveKind::Feed => tr!("addins.move_feed"),
            MoveKind::Plunge => tr!("addins.move_plunge"),
            MoveKind::Lead => tr!("addins.move_lead"),
        };
        keys.push(key(inks.of_move(kind), label.to_owned(), String::new(), kind == MoveKind::Rapid));
    }
    let old: BTreeSet<&str> = shown(app)
        .filter_map(|o| match &o.bound {
            Bound::Setup { setup, outdated: true, .. } => Some(setup.as_str()),
            _ => None,
        })
        .collect();
    captions.extend(old.into_iter().map(|setup| tr!("addins.moves_outdated", setup = setup)));
    if keys.is_empty() {
        return None;
    }
    Some(Details { caption: (!captions.is_empty()).then(|| captions.join("\n")), key: keys, ..Default::default() })
}

#[derive(Debug, Clone, PartialEq)]
struct ResultRow {
    title: String,
    unit: String,
    low: f64,
    high: f64,
}

/// One row for each set with a legend of its own, and one for all that share a field and unit,
/// over the ends of them all.
fn result_rows<'a>(sets: impl Iterator<Item = (&'a str, &'a FieldInfo, Legend)>) -> Vec<ResultRow> {
    let mut rows: Vec<(Option<(&str, &str)>, ResultRow)> = Vec::new();
    for (title, f, legend) in sets {
        let row = |title: String| ResultRow { title, unit: f.unit.clone(), low: f.low, high: f.high };
        let shared = (f.name.as_str(), f.unit.as_str());
        match legend {
            Legend::Own => rows.push((None, row(format!("{title}: {}", f.title)))),
            Legend::Shared => match rows.iter_mut().find(|(of, _)| *of == Some(shared)) {
                Some((_, known)) => (known.low, known.high) = (known.low.min(f.low), known.high.max(f.high)),
                None => rows.push((Some(shared), row(f.title.clone()))),
            },
        }
    }
    rows.into_iter().map(|(_, row)| row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A set of lines (points, values per point), field `speed` from 0 to 10 m/s.
    fn results(id: &str, lines: &[(Vec<[f64; 3]>, Vec<Option<f64>>)], legend: &str) -> Set {
        let lines: Vec<Value> = lines
            .iter()
            .map(|(p, v)| json!({"points": p.iter().flatten().collect::<Vec<_>>(), "fields": [{"name": "speed", "values": v}]}))
            .collect();
        let set = json!({"id": id, "body": "B", "revision": 1, "title": "Streamlines",
            "fields": [{"name": "speed", "title": "Speed", "unit": "m/s", "low": 0.0, "high": 10.0}],
            "color_by": "speed", "legend": legend, "lines": lines});
        serde_json::from_value(set).unwrap()
    }

    fn runs_of(set: &Set) -> (Vec<Run>, bool) {
        result_runs(set, &set.fields[0])
    }

    fn row(n: usize, y: f64) -> Vec<[f64; 3]> {
        (0..n).map(|i| [i as f64 * 0.01, y, 0.0]).collect()
    }

    fn steps(runs: &[Run]) -> Vec<Option<f32>> {
        runs.iter()
            .map(|r| match r.paint {
                Paint::Value(t) => t,
                Paint::Move(_) => panic!("{r:?}"),
            })
            .collect()
    }

    #[test]
    fn a_line_is_drawn_as_one_run_per_step_of_the_ramp() {
        let (runs, thinned) = runs_of(&results("s", &[(row(5, 0.0), [0.0, 0.0, 10.0, 10.0, 10.0].map(Some).to_vec())], "own"));
        assert!(!thinned);
        assert_eq!(steps(&runs), [Some(0.0), Some(16.0 / 31.0), Some(1.0)]);
        assert_eq!(runs.iter().map(|r| r.points.len()).collect::<Vec<_>>(), [2, 2, 3]);
        let inks = Inks::of(&Tokens::get());
        assert_ne!(inks.of_value(Some(0.0)), inks.of_value(Some(1.0)));
    }

    #[test]
    fn a_missing_value_is_grey_and_a_neighbours_stands_in_for_it() {
        let (runs, _) = runs_of(&results("s", &[(row(4, 0.0), vec![Some(0.0), None, None, Some(10.0)])], "own"));
        assert_eq!(steps(&runs), [Some(0.0), None, Some(1.0)]);
    }

    #[test]
    fn results_over_the_caps_lose_steps_and_then_points() {
        let flicker = |n: usize| (0..n).map(|i| Some(if i % 2 == 0 { 0.0 } else { 10.0 })).collect::<Vec<_>>();
        let (runs, thinned) = runs_of(&results("s", &[(row(250_000, 0.0), flicker(250_000))], "own"));
        assert!(thinned && runs.len() <= MAX_LINES, "{} lines", runs.len());
        assert!(!runs.is_empty() && runs.iter().all(|r| r.points.len() >= 2));
        let smooth = (0..1000).map(|i| Some(i as f64 / 100.0)).collect();
        let (runs, thinned) = runs_of(&results("s", &[(row(1000, 0.0), smooth)], "own"));
        assert!(!thinned && runs.len() <= 32 && runs.iter().map(|r| r.points.len() - 1).sum::<usize>() == 999);
    }

    #[test]
    fn shared_legends_merge_by_field_and_unit_and_own_ones_stand_alone() {
        let field = |unit: &str, high| FieldInfo { name: "speed".into(), title: "Speed".into(), unit: unit.into(), low: 0.0, high };
        let (a, b, c) = (field("m/s", 10.0), field("m/s", 25.0), field("km/h", 10.0));
        let sets = [("A", &a, Legend::Shared), ("B", &b, Legend::Shared), ("C", &a, Legend::Own), ("D", &c, Legend::Shared)];
        let rows = result_rows(sets.into_iter());
        let seen: Vec<_> = rows.iter().map(|r| (r.title.as_str(), r.unit.as_str(), r.high)).collect();
        assert_eq!(seen, [("Speed", "m/s", 25.0), ("C: Speed", "m/s", 10.0), ("Speed", "km/h", 10.0)]);
    }

    #[test]
    fn each_kind_of_move_has_its_own_colour_and_only_rapids_are_dashed() {
        let inks = Inks::of(&Tokens::get());
        let kinds = [MoveKind::Rapid, MoveKind::Feed, MoveKind::Plunge, MoveKind::Lead];
        let run = |kind| Run { points: vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 0.0, 0.0)], paint: Paint::Move(kind) };
        let drawn = |rapid| Overlays { inks, sets: vec![Drawn { runs: Arc::new(kinds.map(run).to_vec()), alpha: DIMMED, rapid }] };
        let lines = drawn(100.0).lines(50.0);
        let colours: BTreeSet<_> = lines.iter().map(|l| (l.color.0, l.color.1, l.color.2)).collect();
        assert_eq!(colours.len(), 4);
        // Half the view is 50 mm: a dash and its gap are 2.5 mm, so 40 dashes and three solid lines.
        assert_eq!(lines.len(), 40 + 3);
        assert!(lines.iter().all(|l| l.alpha == DIMMED));
        // Seen so close that the dashes would be too many, the rapid is one line.
        assert_eq!(drawn(100.0).lines(0.001).len(), 4);
    }
}
