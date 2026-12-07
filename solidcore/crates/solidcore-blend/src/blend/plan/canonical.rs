//! The canonical form of a plan, for split invariance: every representation-only border
//! removed, ids replaced by the surface's analytic class and a point.
//!
//! Upstream: none (solidcore's; the blend track, BT-03).
//!
//! Deviations: not ported. A foot is told by its support's kind and surface class and by the
//! two ends of its rail over the merged piece (sorted, so neither the rail's direction nor
//! the piece's side matters; the rail between its ends is not compared); a track's two feet
//! are ordered by its first piece, and tracks by length and first foot. An open track runs
//! from its lower end. A closed track's places are measured from its event at the lowest
//! point other than `Closes` (its `Closes` lies at the lowest vertex, which a split may move);
//! a closed track with no other event has no place to measure from, and its feet are told by
//! kind and class only. A closed track's direction is the chain's. Points are compared
//! rounded to a micrometre where they order things.

use core::fmt::Write as _;

use super::blend_plan::{BlendPlan, SectionKind, SizeLaw};
use super::event::{CornerClass, Event, EventKind, JoinKind, Resolution};
use super::piece::Piece;
use super::support::Support;
use super::track::BlendTrack;
use crate::kernel::Kernel;
use crate::math::Point3;
use crate::query::border::Border;
use crate::surface::surface::SurfaceKind;
use crate::topology::face::p2::surface;
use crate::topology::{Brep, FaceId};
use crate::Result;

/// A plan with every representation-only border removed: `Switch` events whose border
/// `is_representation_only()` are dropped and the pieces on either side merged; `across`
/// lists lose those borders; face, edge and vertex ids are replaced by the surface's
/// analytic class and a point. Two plans of congruent input have equal canonical forms.
#[derive(Debug, Clone, PartialEq)]
pub struct CanonicalPlan {
    tracks: Vec<CanonicalTrack>,
}

#[derive(Debug, Clone, PartialEq)]
struct CanonicalTrack {
    closed: bool,
    length: f64,
    section: SectionKind,
    size: SizeLaw,
    pieces: Vec<CanonicalPiece>,
    events: Vec<CanonicalEvent>,
}

#[derive(Debug, Clone, PartialEq)]
struct CanonicalPiece {
    t: Option<[f64; 2]>,
    feet: [Foot; 2],
}

#[derive(Debug, Clone, PartialEq)]
struct Foot {
    support: &'static str,
    class: &'static str,
    across: Vec<String>,
    ends: Option<[[f64; 3]; 2]>,
}

#[derive(Debug, Clone, PartialEq)]
struct CanonicalEvent {
    t: Option<f64>,
    what: String,
    point: [f64; 3],
}

impl BlendPlan {
    /// The plan's canonical form, its ids read on `b` (the body the plan was recorded on).
    ///
    /// # Errors
    /// A face's surface or a rail cannot be read.
    pub fn canonical(&self, k: &Kernel, b: &Brep) -> Result<CanonicalPlan> {
        let tol = b.tolerance();
        let mut tracks: Vec<CanonicalTrack> = self
            .tracks
            .iter()
            .map(|t| track(k, b, t, tol))
            .collect::<Result<_>>()?;
        // tracks in a canonical order, not the picks'
        tracks.sort_by(|a, b| {
            a.key()
                .partial_cmp(&b.key())
                .unwrap_or(core::cmp::Ordering::Equal)
        });
        Ok(CanonicalPlan { tracks })
    }
}

impl CanonicalPlan {
    /// Equal within `tol` on every `t`, point and size; equal exactly on every kind and
    /// count.
    #[must_use]
    pub fn agrees(&self, other: &Self, tol: f64) -> bool {
        self.tracks.len() == other.tracks.len()
            && self
                .tracks
                .iter()
                .zip(&other.tracks)
                .all(|(a, b)| a.agrees(b, tol))
    }

    /// A stable text form, one line per track, piece and event, for test failure messages.
    #[must_use]
    pub fn text(&self) -> String {
        let mut lines = Vec::new();
        for (i, t) in self.tracks.iter().enumerate() {
            lines.push(format!(
                "track {i}: {} length {:.6} {:?} {:?}",
                if t.closed { "closed" } else { "open" },
                t.length,
                t.section,
                t.size
            ));
            for p in &t.pieces {
                let feet: Vec<String> = p
                    .feet
                    .iter()
                    .map(|f| {
                        format!(
                            "{} {} across {:?} ends {}",
                            f.support,
                            f.class,
                            f.across,
                            f.ends.map_or_else(|| "-".into(), |e| format!("{e:.6?}"))
                        )
                    })
                    .collect();
                lines.push(format!("  piece {}: {}", place(p.t), feet.join(" | ")));
            }
            for e in &t.events {
                let at = e.t.map_or_else(|| "-".into(), |t| format!("{t:.6}"));
                lines.push(format!("  event {at}: {} at {:.6?}", e.what, e.point));
            }
        }
        lines.join("\n")
    }
}

fn place(t: Option<[f64; 2]>) -> String {
    t.map_or_else(|| "-".into(), |[a, b]| format!("{a:.6}..{b:.6}"))
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

fn near3(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
    a.iter().zip(&b).all(|(x, y)| near(*x, *y, tol))
}

fn size_near(a: SizeLaw, b: SizeLaw, tol: f64) -> bool {
    match (a, b) {
        (SizeLaw::Constant(x), SizeLaw::Constant(y)) => near(x, y, tol),
        (SizeLaw::Offsets(x), SizeLaw::Offsets(y)) => {
            near(x[0], y[0], tol) && near(x[1], y[1], tol)
        }
        (a, b) => a == b,
    }
}

impl CanonicalTrack {
    /// What orders tracks: open first, then by length and the first foot's end, rounded.
    fn key(&self) -> (bool, f64, [f64; 3]) {
        let first = self
            .pieces
            .first()
            .and_then(|p| p.feet[0].ends)
            .map_or([0.0; 3], |e| rounded(e[0]));
        (self.closed, (self.length * 1e3).round(), first)
    }

    fn agrees(&self, o: &Self, tol: f64) -> bool {
        // on a closed track a place just before the anchor is one just short of its length
        let opt = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => {
                near(a, b, tol) || (self.closed && near((a - b).abs(), self.length, tol))
            }
            (a, b) => a.is_none() && b.is_none(),
        };
        self.closed == o.closed
            && self.section == o.section
            && size_near(self.size, o.size, tol)
            && near(self.length, o.length, tol)
            && self.pieces.len() == o.pieces.len()
            && self.events.len() == o.events.len()
            && self.pieces.iter().zip(&o.pieces).all(|(a, b)| {
                opt(a.t.map(|t| t[0]), b.t.map(|t| t[0]))
                    && opt(a.t.map(|t| t[1]), b.t.map(|t| t[1]))
                    && a.feet.iter().zip(&b.feet).all(|(f, g)| {
                        f.support == g.support
                            && f.class == g.class
                            && f.across == g.across
                            && match (f.ends, g.ends) {
                                (Some(x), Some(y)) => {
                                    near3(x[0], y[0], tol) && near3(x[1], y[1], tol)
                                }
                                (x, y) => x.is_none() && y.is_none(),
                            }
                    })
            })
            && self
                .events
                .iter()
                .zip(&o.events)
                .all(|(a, b)| opt(a.t, b.t) && a.what == b.what && near3(a.point, b.point, tol))
    }
}

/// `p` rounded to a micrometre, so that a tie read through two splits still ties.
fn rounded(p: [f64; 3]) -> [f64; 3] {
    p.map(|x| (x * 1e3).round() / 1e3 + 0.0)
}

fn xyz(p: Point3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

/// The surface class of `face`.
fn class(b: &Brep, face: FaceId) -> Result<&'static str> {
    Ok(
        match surface(b, face)?.map(crate::surface::surface::Surface::kind) {
            None => "None",
            Some(SurfaceKind::Cone(_)) => "Cone",
            Some(SurfaceKind::BSpline(_)) => "BSpline",
            Some(SurfaceKind::CurveBounded(_)) => "CurveBounded",
            Some(SurfaceKind::Plane(_)) => "Plane",
            Some(SurfaceKind::SurfOfRevolution(_)) => "Revolution",
            Some(SurfaceKind::Step(_)) => "Step",
            Some(SurfaceKind::OffsetSurface(_)) => "Offset",
            Some(SurfaceKind::SrfInVolume(_)) => "InVolume",
            Some(SurfaceKind::Sphere(_)) => "Sphere",
            Some(SurfaceKind::Torus(_)) => "Torus",
            Some(SurfaceKind::SurfOfExtrusion(_)) => "Extrusion",
            Some(SurfaceKind::ProceduralBlend(_)) => "ProceduralBlend",
            Some(SurfaceKind::BallPatch(_)) => "BallPatch",
        },
    )
}

fn border(b: &Brep, border: &Border) -> Result<String> {
    Ok(match *border {
        Border::Seam { .. } => "Seam".into(),
        Border::Open { .. } => "Open".into(),
        Border::Smooth { beyond, .. } => format!("Smooth {}", class(b, beyond)?),
        Border::Convex { beyond, .. } => format!("Convex {}", class(b, beyond)?),
        Border::Concave { beyond, .. } => format!("Concave {}", class(b, beyond)?),
    })
}

fn support(b: &Brep, s: &Support) -> Result<(&'static str, &'static str)> {
    Ok(match *s {
        Support::Face { face } => ("Face", class(b, face)?),
        Support::Continued { face, .. } => ("Continued", class(b, face)?),
        Support::EdgePipe { .. } => ("EdgePipe", "Pipe"),
        Support::Blend { .. } => ("Blend", "Blend"),
    })
}

/// What an event is, with no id in it.
fn what(b: &Brep, e: &Event, swap: bool) -> Result<String> {
    let side = |s: super::support::Side| {
        let a = matches!(s, super::support::Side::A) != swap;
        if a {
            "A"
        } else {
            "B"
        }
    };
    let mut w = match &e.kind {
        EventKind::Switch {
            side: s,
            border: br,
            choice,
        } => format!("Switch {} {} {choice:?}", side(*s), border(b, br)?),
        EventKind::Meet { on, contact, .. } => format!("Meet {contact:?} on {}", class(b, *on)?),
        EventKind::End {
            end, on, across, ..
        } => {
            let across: Vec<String> = across
                .iter()
                .filter(|x| !x.is_representation_only())
                .map(|x| border(b, x))
                .collect::<Result<_>>()?;
            format!("End {end:?} on {} across {across:?}", on.len())
        }
        EventKind::Fold { side: s } => format!("Fold {}", side(*s)),
        EventKind::Collapse { side: s } => format!("Collapse {}", side(*s)),
        EventKind::Closes => "Closes".into(),
        EventKind::VertexRegion { class, tracks, .. } => {
            format!(
                "VertexRegion {} arriving {}",
                class_text(*class),
                tracks.len()
            )
        }
    };
    if let Resolution::Refuses(reason) = e.resolution {
        let _ = write!(w, " refuses {reason:?}");
    }
    if let Some(fit) = e.first_size {
        let _ = write!(w, " first size {:.6}", fit.size);
    }
    Ok(w)
}

/// A corner's class with what it carries, less the body's ids and the order of the arms.
fn class_text(class: CornerClass) -> String {
    let name = class.name();
    match class {
        CornerClass::End(end) => format!("{name} {end:?}"),
        CornerClass::Join(JoinKind::Cliff { .. }) => format!("{name} Cliff"),
        CornerClass::Join(kind) => format!("{name} {kind:?}"),
        CornerClass::Turn { mode, shape } => format!("{name} {mode:?} {shape:?}"),
        CornerClass::Ball(kind) => format!("{name} {kind:?}"),
        CornerClass::Chamfer(kind) => format!("{name} {kind:?}"),
        CornerClass::Mixed => name.into(),
        CornerClass::RollOver { kind, .. } => format!("{name} {kind:?}"),
        CornerClass::Setback { order, fill, why } => format!("{name} {order} {fill:?} {why:?}"),
        CornerClass::Legacy { kind, declined } => match declined {
            Some(exit) => format!("{name} {kind:?} declined {exit:?}"),
            None => format!("{name} {kind:?}"),
        },
        CornerClass::Unbuilt(why) => format!("{name} {why:?}"),
    }
}

fn dropped(e: &Event) -> bool {
    matches!(&e.kind, EventKind::Switch { border, .. } if border.is_representation_only())
}

/// The rail ends of `side` over a run of pieces: the end of the first piece's rail away from
/// the second, and of the last piece's rail away from the one before.
fn run_ends(k: &Kernel, run: &[&Piece], side: usize) -> Result<[[f64; 3]; 2]> {
    let mut ends: Vec<[Point3; 2]> = Vec::with_capacity(run.len());
    for p in run {
        let Some(r) = p.rails.get(side) else {
            continue;
        };
        ends.push([
            r.curve.evaluate_point(k, r.range[0])?,
            r.curve.evaluate_point(k, r.range[1])?,
        ]);
    }
    let away = |own: [Point3; 2], other: Option<&[Point3; 2]>| match other {
        None => own,
        Some(o) => {
            let d = |p: Point3| o[0].distance(p).min(o[1].distance(p));
            if d(own[0]) >= d(own[1]) {
                own
            } else {
                [own[1], own[0]]
            }
        }
    };
    let (Some(first), Some(last)) = (ends.first(), ends.last()) else {
        return Ok([[0.0; 3]; 2]);
    };
    let start = away(*first, ends.get(1))[0];
    let end = if ends.len() == 1 {
        first[1]
    } else {
        away(*last, ends.len().checked_sub(2).and_then(|i| ends.get(i)))[0]
    };
    let mut pair = [xyz(start), xyz(end)];
    pair.sort_by(|a, b| a.partial_cmp(b).unwrap_or(core::cmp::Ordering::Equal));
    Ok(pair)
}

fn track(k: &Kernel, b: &Brep, t: &BlendTrack, tol: f64) -> Result<CanonicalTrack> {
    let length = t.chain.edges.last().map_or(0.0, |e| e.t1);
    let kept: Vec<&Event> = t.events.iter().filter(|e| !dropped(e)).collect();
    let closed = t.chain.closed.then_some(length);
    let same =
        |a: f64, b: f64| near(a, b, tol) || closed.is_some_and(|l| near((a - b).abs(), l, tol));
    let boundary = |at: f64| {
        kept.iter()
            .any(|e| !matches!(e.kind, EventKind::Closes) && same(e.at.t, at))
    };
    // runs of pieces with no kept event between them
    let mut runs: Vec<Vec<&Piece>> = Vec::new();
    for p in &t.pieces {
        match runs.last_mut() {
            Some(run) if !boundary(p.spine.t0) => run.push(p),
            _ => runs.push(vec![p]),
        }
    }
    // a closed track's places are measured from its event at the lowest point
    let anchor = kept
        .iter()
        .filter(|e| !matches!(e.kind, EventKind::Closes))
        .min_by(|a, b| {
            rounded(xyz(a.at.point))
                .partial_cmp(&rounded(xyz(b.at.point)))
                .unwrap_or(core::cmp::Ordering::Equal)
        })
        .map(|e| e.at.t);
    if t.chain.closed && runs.len() > 1 && !boundary(0.0) {
        // the closure point is no boundary: the last run goes on into the first
        if let Some(last) = runs.pop() {
            if let Some(first) = runs.first_mut() {
                let mut joined = last;
                joined.append(first);
                *first = joined;
            }
        }
    }
    // the direction of an open track: from its lower end
    let reversed = !t.chain.closed
        && match (kept.first(), kept.last()) {
            (Some(a), Some(z)) => rounded(xyz(z.at.point)) < rounded(xyz(a.at.point)),
            _ => false,
        };
    let map = |at: f64| -> Option<f64> {
        if t.chain.closed {
            anchor.map(|a| (at - a).rem_euclid(length.max(f64::MIN_POSITIVE)))
        } else if reversed {
            Some(length - at)
        } else {
            Some(at)
        }
    };
    let positioned = !t.chain.closed || anchor.is_some();
    let mut pieces = Vec::with_capacity(runs.len());
    for run in &runs {
        let (Some(first), Some(last)) = (run.first(), run.last()) else {
            continue;
        };
        let mut feet = Vec::with_capacity(2);
        for side in 0..2 {
            let (kind, cls) = match first.support.get(side) {
                Some(s) => support(b, s)?,
                None => ("None", "None"),
            };
            let mut across = Vec::new();
            for p in run {
                for x in p.across.get(side).into_iter().flatten() {
                    if !x.is_representation_only() {
                        let x = border(b, x)?;
                        if !across.contains(&x) {
                            across.push(x);
                        }
                    }
                }
            }
            feet.push(Foot {
                support: kind,
                class: cls,
                across,
                ends: if positioned {
                    Some(run_ends(k, run, side)?)
                } else {
                    None
                },
            });
        }
        let (Some(fb), Some(fa)) = (feet.pop(), feet.pop()) else {
            continue;
        };
        let feet = [fa, fb];
        let span = if positioned {
            match (map(first.spine.t0), map(last.spine.t1)) {
                (Some(a), Some(z)) => {
                    let (a, z) = if a <= z || t.chain.closed {
                        (a, z)
                    } else {
                        (z, a)
                    };
                    Some([
                        a,
                        if t.chain.closed && z < a {
                            z + length
                        } else {
                            z
                        },
                    ])
                }
                _ => None,
            }
        } else {
            None
        };
        pieces.push(CanonicalPiece { t: span, feet });
    }
    let by_start = |a: &CanonicalPiece, b: &CanonicalPiece| {
        a.t.map_or(-1.0, |t| t[0])
            .partial_cmp(&b.t.map_or(-1.0, |t| t[0]))
            .unwrap_or(core::cmp::Ordering::Equal)
    };
    pieces.sort_by(by_start);
    // the feet are ordered by the first piece in canonical order
    let key = |f: &Foot| {
        (
            f.support,
            f.class,
            rounded(f.ends.map_or([0.0; 3], |e| e[0])),
        )
    };
    let swap = pieces.first().is_some_and(|p| {
        let [fa, fb] = &p.feet;
        key(fb).partial_cmp(&key(fa)) == Some(core::cmp::Ordering::Less)
    });
    if swap {
        for p in &mut pieces {
            p.feet.swap(0, 1);
        }
    }
    let mut events = Vec::with_capacity(kept.len());
    for e in &kept {
        let at = if matches!(e.kind, EventKind::Closes) {
            None
        } else {
            map(e.at.t)
        };
        let point = if matches!(e.kind, EventKind::Closes) {
            [0.0; 3]
        } else {
            xyz(e.at.point)
        };
        events.push(CanonicalEvent {
            t: at,
            what: what(b, e, swap)?,
            point,
        });
    }
    let by_t = |a: &Option<f64>, b: &Option<f64>| {
        a.unwrap_or(-1.0)
            .partial_cmp(&b.unwrap_or(-1.0))
            .unwrap_or(core::cmp::Ordering::Equal)
    };
    events.sort_by(|a, b| by_t(&a.t, &b.t).then_with(|| a.what.cmp(&b.what)));
    Ok(CanonicalTrack {
        closed: t.chain.closed,
        length,
        section: t.section,
        size: t.size,
        pieces,
        events,
    })
}
