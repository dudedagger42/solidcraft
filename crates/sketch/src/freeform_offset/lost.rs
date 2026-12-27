//! The curves a chain offset lost at a distance where it has no room for them (a slot that
//! closes), so that a curve that returns there gets its id back, and with it everything made on
//! it (#41904).
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::trim::{Raw, Run};
use super::{FreeformChainOffset, MAX_ASSOCIATIONS, MAX_CHAIN_PIECES, MAX_CHAIN_SOURCES, Result, bad};
use crate::{Curve, CurveKind, Sketch};

/// The curves one chain offset ([`FreeformChainOffset`]) lost. Kept beside the offset's record, not
/// in it: SolidCraft up to 0.74 refuses a design whose offset record has another field, and keeps a
/// field of the sketch it doesn't know.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LostOffsetCurves {
    /// A curve the offset has now, which says the offset these are of.
    pub offset: String,
    /// In the order they were lost.
    pub curves: Vec<LostOffsetCurve>,
}

/// One curve an offset lost.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LostOffsetCurve {
    pub id: String,
    pub kind: OffsetCurveKind,
    /// Where the stretch of the outline it came from starts and ends, the way the chain runs. It
    /// does not depend on the distance.
    pub from: OutlinePlace,
    pub to: OutlinePlace,
    /// The line type it had where the rest of the offset had another: it has it again when it
    /// returns. Without one it returns as a new curve of the offset does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_type: Option<OffsetLineType>,
}

/// The line type of an offset's curve; none of these is a normal line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OffsetLineType {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub construction: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub centerline: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub infinite: bool,
}

impl OffsetLineType {
    fn of(curve: &Curve) -> Self {
        Self { construction: curve.construction, centerline: curve.centerline, infinite: curve.infinite }
    }

    /// The line type of a new curve of an offset with `curves`: a construction or centreline curve
    /// where they all are.
    pub(super) fn common<'a>(curves: impl Iterator<Item = &'a Curve> + Clone) -> Self {
        Self { construction: curves.clone().all(|c| c.construction), centerline: curves.clone().all(|c| c.centerline), infinite: false }
    }
}

/// The form of an offset's curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OffsetCurveKind {
    Line,
    Arc,
    Spline,
}

impl OffsetCurveKind {
    /// The form of a sketch curve; none for one no chain offset makes.
    pub(super) fn of(kind: &CurveKind) -> Option<Self> {
        match kind {
            CurveKind::Line { .. } => Some(Self::Line),
            CurveKind::Arc { .. } => Some(Self::Arc),
            CurveKind::Spline { .. } => Some(Self::Spline),
            _ => None,
        }
    }

    /// The prefix of a new curve's id.
    pub(crate) fn prefix(self) -> &'static str {
        match self {
            Self::Line => "l",
            Self::Arc => "a",
            Self::Spline => "s",
        }
    }
}

/// A place along the outline: which of the offset's sources, which piece of that source (the corner
/// after it counts as its last), and how far along the piece, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutlinePlace(pub usize, pub usize, pub f64);

impl OutlinePlace {
    fn is_valid(&self) -> bool {
        self.0 < MAX_CHAIN_SOURCES && self.1 <= 2 * MAX_CHAIN_PIECES && (0.0..=1.0).contains(&self.2)
    }

    /// The place `at` along piece `piece` of the chain.
    fn on(raw: &Raw, piece: usize, at: f64) -> Option<Self> {
        let source = *raw.curves().get(piece)?;
        let first = raw.curves().iter().position(|s| *s == source)?;
        Some(Self(source, piece - first, at))
    }

    /// The piece of the chain it is on now; none where its source has fewer pieces.
    fn piece(&self, raw: &Raw) -> Option<usize> {
        let first = raw.curves().iter().position(|s| *s == self.0)?;
        let piece = first.checked_add(self.1)?;
        (raw.curves().get(piece) == Some(&self.0)).then_some(piece)
    }
}

impl LostOffsetCurve {
    /// `curve`, which covers `run`, of an offset whose other curves have the line type `rest`.
    pub(super) fn new(raw: &Raw, curve: &Curve, run: &Run, rest: OffsetLineType) -> Option<Self> {
        let kind = OffsetCurveKind::of(&curve.kind)?;
        let (&(first, from, _), &(last, _, to)) = (run.first()?, run.last()?);
        let (from, to) = (OutlinePlace::on(raw, first, from)?, OutlinePlace::on(raw, last, to)?);
        // One the checks on opening would refuse is not kept.
        (from.is_valid() && to.is_valid()).then(|| Self {
            id: curve.id.clone(),
            kind,
            from,
            to,
            line_type: Some(OffsetLineType::of(curve)).filter(|line_type| *line_type != rest),
        })
    }

    /// The stretch each of `curves` covers, empty where there is none. Together they are at most
    /// a few times the chain, the last lost first: a damaged file can hold hundreds of long ones.
    pub(super) fn runs(curves: &[Self], raw: &Raw) -> Vec<Run> {
        let mut room = raw.curves().len().saturating_add(curves.len()).saturating_mul(4);
        let mut runs: Vec<Run> = curves
            .iter()
            .rev()
            .map(|curve| {
                let run = curve.run(raw).filter(|run| run.len() <= room).unwrap_or_default();
                room = room.saturating_sub(run.len());
                run
            })
            .collect();
        runs.reverse();
        runs
    }

    /// The stretch of the chain it covers; none where the outline has no such stretch any more.
    fn run(&self, raw: &Raw) -> Option<Run> {
        let (first, last) = (self.from.piece(raw)?, self.to.piece(raw)?);
        if first == last && self.from.2 < self.to.2 {
            return Some(vec![(first, self.from.2, self.to.2)]);
        }
        if first >= last && !raw.closed() {
            return None;
        }
        let count = raw.curves().len();
        let mut run = vec![(first, self.from.2, 1.0)];
        let mut piece = (first + 1) % count;
        while piece != last {
            run.push((piece, 0.0, 1.0));
            piece = (piece + 1) % count;
        }
        run.push((last, 0.0, self.to.2));
        Some(run)
    }
}

impl Sketch {
    /// What the offset `record` lost.
    pub(super) fn lost_curves_of(&self, record: &FreeformChainOffset) -> &[LostOffsetCurve] {
        self.lost_offset_curves.iter().find(|lost| record.outputs.contains(&lost.offset)).map_or(&[], |lost| &lost.curves)
    }

    /// Keep `curves` as what the offset that has the curve `offset` lost, in place of what is kept
    /// for the offset `record` was. The oldest go when there are more than an offset may have curves.
    pub(super) fn keep_lost_curves(&mut self, record: &FreeformChainOffset, offset: &str, mut curves: Vec<LostOffsetCurve>) {
        self.lost_offset_curves.retain(|lost| !record.outputs.contains(&lost.offset));
        curves.drain(..curves.len().saturating_sub(MAX_CHAIN_SOURCES));
        if !curves.is_empty() {
            self.lost_offset_curves.push(LostOffsetCurves { offset: offset.to_owned(), curves });
        }
    }

    /// Forget what offsets that are gone lost, and lost curves whose id the sketch uses for something
    /// else (a design edited by an older release, which doesn't know they are kept).
    pub(crate) fn forget_dead_lost_curves(&mut self) {
        if self.lost_offset_curves.is_empty() {
            return;
        }
        let mut lost = std::mem::take(&mut self.lost_offset_curves);
        // The ids in use without those kept here.
        let used: BTreeSet<&str> = self.all_ids().collect();
        let mut kept = BTreeSet::new();
        for entry in &mut lost {
            entry.curves.retain(|c| !used.contains(c.id.as_str()) && kept.insert(c.id.clone()));
        }
        let live: BTreeSet<&str> = self.freeform_chain_offsets.iter().flat_map(|o| &o.outputs).map(String::as_str).collect();
        lost.retain(|entry| !entry.curves.is_empty() && live.contains(entry.offset.as_str()));
        self.lost_offset_curves = lost;
    }

    /// Check the kept curves of a saved sketch. One that no longer goes with an offset is no damage:
    /// it is forgotten at the next rebuild.
    pub(super) fn validate_lost_offset_curves(&self) -> Result<()> {
        let named = |id: &str| !id.is_empty() && id.len() <= 512 && !id.chars().any(char::is_control);
        let valid = self.lost_offset_curves.len() <= MAX_ASSOCIATIONS
            && self.lost_offset_curves.iter().all(|lost| {
                named(&lost.offset)
                    && lost.curves.len() <= MAX_CHAIN_SOURCES
                    && lost.curves.iter().all(|c| named(&c.id) && c.from.is_valid() && c.to.is_valid())
            });
        if valid { Ok(()) } else { Err(bad("invalid lost curves of a trimmed chain offset")) }
    }
}
