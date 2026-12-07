//! A blend track: one per smooth chain of picked edges, its pieces joined by events, and the
//! builder producers and the driver write it through.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! | Rust                     | Upstream |
//! |--------------------------|----------|
//! | [`BlendTrack`]           | none     |
//! | [`TrackBuilder`]         | none     |
//! | [`TrackBuilder::finish`] | none     |
//!
//! **The track parameter `t`** is arc length, in millimetres, along the picked chain from the
//! chain's start (for a closed chain: from the vertex of lowest `VertexId` on it, in the
//! direction of the first picked edge). It identifies a place; it is not a station grid.
//!
//! Deviations: not ported. [`TrackBuilder::finish`] links a piece's ends to events within
//! the largest tolerance any [`TrackBuilder::event`] or [`TrackBuilder::switch`] call was
//! given (`0.0` if none); on a closed chain the end `t` of the chain's length is the place
//! `t = 0`. [`TrackBuilder::switch`] takes the later part's rails (BT-03, the integration
//! owner's sign-off on BT-01's review): the earlier part keeps its rails' curves, each cut
//! at the stretch of its range proportional to its stretch of the track.
//! [`TrackBuilder::rest`] (BT-10) gives a piece a support decided before the trace with no
//! event, and [`TrackBuilder::drafts`] reads the pieces so far.

use super::blend_plan::{SectionKind, SizeLaw};
use super::event::{Event, EventKind, EventSource, Place, Resolution, SwitchChoice};
use super::piece::{Enclosure, Piece, Rail, SpineRange};
use super::support::{of_side_mut, Side, Support};
use crate::blend::fillet_geom::p1::FilletSolverId;
use crate::blend::ids::FilletGeomId;
use crate::error::blend::{FitSize, PlanDefect};
use crate::query::border::Border;
use crate::topology::EdgeId;
use crate::{Result, SolidError};

const OP: &str = "blend::plan::track::TrackBuilder";

/// A track's id in its plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TrackId(pub u32);
/// A piece's id in its track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PieceId(pub u32);
/// An event's id in its track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EventId(pub u32);

/// One picked edge in a chain, with the stretch of the track parameter it covers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChainEdge {
    /// The picked edge.
    pub edge: EdgeId,
    /// The chain runs against the edge's own direction.
    pub reversed: bool,
    /// The track parameter at the edge's start along the chain.
    pub t0: f64,
    /// The track parameter at the edge's end along the chain.
    pub t1: f64,
}

/// A maximal run of picked edges that continue each other G1. One track per chain, never
/// one per edge.
#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    /// The chain's edges, in chain order.
    pub edges: Vec<ChainEdge>,
    /// The chain closes on itself.
    pub closed: bool,
}

/// The blend of one chain: its pieces joined by its events.
#[derive(Debug, Clone)]
pub struct BlendTrack {
    /// The track's id in its plan.
    pub id: TrackId,
    /// The chain it blends.
    pub chain: Chain,
    /// The size it is built at.
    pub size: SizeLaw,
    /// The section it is built with.
    pub section: SectionKind,
    /// Ordered by `spine.t0`, contiguous: each piece starts where the one before ends.
    pub pieces: Vec<Piece>,
    /// Ordered by `at.t`, then by `id`.
    pub events: Vec<Event>,
}

/// How producers and the driver write a track. They never push to `pieces` or `events`
/// directly.
#[derive(Debug)]
pub struct TrackBuilder {
    id: TrackId,
    chain: Chain,
    size: SizeLaw,
    section: SectionKind,
    pieces: Vec<(PieceId, PieceDraft)>,
    events: Vec<Event>,
    /// The largest tolerance an `event` or `switch` call was given: `finish` links ends
    /// within it.
    tol: f64,
}

/// A piece before `finish` links its ends: every field of `Piece` but `id` and `ends`.
#[derive(Debug, Clone)]
pub struct PieceDraft {
    /// The stretch of the track's parameter.
    pub spine: SpineRange,
    /// What each foot rests on, indexed by `Side as usize`.
    pub support: [Support; 2],
    /// The borders the band crosses between the picked chain and each foot.
    pub across: [Vec<Border>; 2],
    /// The rail of each side.
    pub rails: [Rail; 2],
    /// How the rails are known to lie on the supports.
    pub enclosure: Enclosure,
    /// The solver that filled the piece (engine bookkeeping).
    pub solver: Option<FilletSolverId>,
    /// The solver geometry that filled the piece (engine bookkeeping).
    pub geom: Option<FilletGeomId>,
}

/// The length of a closed chain (where `t` wraps round to `0`); `None` for an open one.
fn closed_length(chain: &Chain) -> Option<f64> {
    chain
        .closed
        .then(|| chain.edges.last().map(|e| e.t1))
        .flatten()
}

/// Whether `a` and `b` are one place on the track: within `tol`, or across the wrap of a
/// closed chain of length `length`.
fn same_place(a: f64, b: f64, length: Option<f64>, tol: f64) -> bool {
    (a - b).abs() <= tol || length.is_some_and(|l| ((a - b).abs() - l).abs() <= tol)
}

/// A count as an id, saturating at `u32::MAX` (no track holds that many).
fn id_of(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

impl TrackBuilder {
    /// A builder of the track `id` of `chain`, with no pieces and no events.
    #[must_use]
    pub fn new(id: TrackId, chain: Chain, size: SizeLaw, section: SectionKind) -> Self {
        Self {
            id,
            chain,
            size,
            section,
            pieces: Vec::new(),
            events: Vec::new(),
            tol: 0.0,
        }
    }

    /// Adds a piece over `spine`. Pieces may be added in any order and must not overlap:
    /// [`Self::finish`] reports an overlap past its tolerance as a negative gap.
    ///
    /// # Errors
    /// [`SolidError::InvalidInput`]: the spine is not finite or runs backwards.
    pub fn piece(&mut self, piece: PieceDraft) -> Result<PieceId> {
        let SpineRange { t0, t1 } = piece.spine;
        if !(t0.is_finite() && t1.is_finite() && t0 <= t1) {
            return Err(SolidError::invalid_input(
                OP,
                "a piece's spine is not finite, or runs backwards",
            ));
        }
        let id = PieceId(id_of(self.pieces.len()));
        self.pieces.push((id, piece));
        Ok(id)
    }

    /// Adds an event. An event at the same `t` (within `tol`) with an equal `kind` is the
    /// same event: its id is returned and nothing is added. A `tol` that is negative or not
    /// finite is taken as `0.0`.
    pub fn event(
        &mut self,
        at: Place,
        kind: EventKind,
        source: EventSource,
        margin: f64,
        resolution: Resolution,
        tol: f64,
    ) -> EventId {
        let tol = if tol.is_finite() && tol >= 0.0 {
            tol
        } else {
            0.0
        };
        if tol > self.tol {
            self.tol = tol;
        }
        if let Some(same) = self
            .events
            .iter()
            .find(|e| (e.at.t - at.t).abs() <= tol && e.kind == kind)
        {
            return same.id;
        }
        let id = EventId(id_of(self.events.len()));
        self.events.push(Event {
            id,
            at,
            kind,
            source,
            margin,
            first_size: None,
            resolution,
        });
        id
    }

    /// Records that `side`'s foot switches support at `at`: splits the piece that holds
    /// `at.t` there, adds the `Switch` event, and gives the later part the support `to`, the
    /// border appended to its `across`, and the rails `rails` (the foot on `to` runs on
    /// another curve). At a piece's start (within `tol`) the whole piece is the later part. The same switch again (an equal `Switch` within `tol`) changes
    /// nothing and gives the same event.
    ///
    /// # Errors
    /// [`SolidError::InvalidInput`]: `choice` is [`SwitchChoice::Stop`] (nothing continues
    /// it, so there is no later part: record it with [`Self::event`]), `tol` is negative or
    /// not finite, or no piece holds `at.t` short of its end.
    #[expect(
        clippy::too_many_arguments,
        reason = "the contract's signature (blend track design §2.4)"
    )]
    pub fn switch(
        &mut self,
        side: Side,
        at: Place,
        border: Border,
        choice: SwitchChoice,
        to: Support,
        rails: [Rail; 2],
        margin: f64,
        tol: f64,
    ) -> Result<EventId> {
        if choice == SwitchChoice::Stop {
            return Err(SolidError::invalid_input(
                OP,
                "a Stop switch has no later piece: record it as an event",
            ));
        }
        if !tol.is_finite() || tol < 0.0 {
            return Err(SolidError::invalid_input(
                OP,
                "a switch's tolerance is negative or not finite",
            ));
        }
        let t = at.t;
        let kind = EventKind::Switch {
            side,
            border,
            choice,
        };
        if let Some(same) = self
            .events
            .iter()
            .find(|e| (e.at.t - t).abs() <= tol && e.kind == kind)
        {
            return Ok(same.id);
        }
        let next_id = PieceId(id_of(self.pieces.len()));
        let Some((_, held)) = self
            .pieces
            .iter_mut()
            .filter(|(_, p)| p.spine.t0 - tol <= t && t < p.spine.t1 - tol)
            .min_by(|(_, a), (_, b)| a.spine.t0.total_cmp(&b.spine.t0))
        else {
            return Err(SolidError::invalid_input(
                OP,
                "no piece holds the switch's place",
            ));
        };
        let later = if t > held.spine.t0 + tol {
            let mut later = held.clone();
            let SpineRange { t0, t1 } = held.spine;
            // `t0 + tol < t < t1 - tol`, so the piece has length: the split is inside each
            // rail's range
            let fraction = (t - t0) / (t1 - t0);
            for (early, late) in held.rails.iter_mut().zip(later.rails.iter_mut()) {
                let [r0, r1] = early.range;
                let split = r0 + (r1 - r0) * fraction;
                early.range = [r0, split];
                late.range = [split, r1];
            }
            held.spine.t1 = t;
            later.spine.t0 = t;
            Some(later)
        } else {
            None
        };
        let part = match later {
            Some(later) => {
                self.pieces.push((next_id, later));
                self.pieces.last_mut().map(|(_, p)| p)
            }
            None => Some(held),
        };
        if let Some(part) = part {
            *of_side_mut(&mut part.support, side) = to;
            of_side_mut(&mut part.across, side).push(border);
            part.rails = rails;
        }
        Ok(self.event(
            at,
            kind,
            EventSource::Trace,
            margin,
            Resolution::Continues,
            tol,
        ))
    }

    /// The chain the track blends.
    #[must_use]
    pub const fn chain(&self) -> &Chain {
        &self.chain
    }

    /// The events added so far, in the order they were added.
    #[must_use]
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// The stretches of the pieces added so far, in the order they were added.
    #[must_use]
    pub fn spines(&self) -> Vec<SpineRange> {
        self.pieces.iter().map(|(_, p)| p.spine).collect()
    }

    /// The pieces added so far, with their ids, in the order they were added.
    #[must_use]
    pub fn drafts(&self) -> &[(PieceId, PieceDraft)] {
        &self.pieces
    }

    /// Records that `side`'s foot rests on `to` over the whole of piece `piece`, past `border`
    /// from the picked chain: a support decided before the trace, so no event and no split.
    /// `border` is appended to that side's `across` once.
    ///
    /// # Errors
    /// [`SolidError::InvalidInput`]: the track has no piece `piece`.
    pub fn rest(&mut self, piece: PieceId, side: Side, to: Support, border: Border) -> Result<()> {
        let (_, draft) = self
            .pieces
            .iter_mut()
            .find(|(id, _)| *id == piece)
            .ok_or_else(|| SolidError::invalid_input(OP, "the track has no such piece"))?;
        *of_side_mut(&mut draft.support, side) = to;
        let across = of_side_mut(&mut draft.across, side);
        if !across.contains(&border) {
            across.push(border);
        }
        Ok(())
    }

    /// Whether an event lies at `t` (within `tol`; on a closed chain its length is `t = 0`).
    #[must_use]
    pub fn has_event_at(&self, t: f64, tol: f64) -> bool {
        let length = closed_length(&self.chain);
        self.events
            .iter()
            .any(|e| same_place(e.at.t, t, length, tol))
    }

    /// Sets `first_size` of an event (`plan::size`).
    ///
    /// # Errors
    /// [`SolidError::InvalidInput`]: the track has no event `event`.
    pub fn size(&mut self, event: EventId, fit: FitSize<EdgeId>) -> Result<()> {
        let e = self
            .events
            .iter_mut()
            .find(|e| e.id == event)
            .ok_or_else(|| SolidError::invalid_input(OP, "the track has no such event"))?;
        e.first_size = Some(fit);
        Ok(())
    }

    /// Orders pieces and events, links each piece's `ends`, and checks invariant 2. A piece
    /// end with no event there is `PlanDefect::PieceWithoutEvent`; two consecutive pieces
    /// that do not share an end are `PlanDefect::GapBetweenPieces`; a `Fold`, a `Collapse`
    /// or a `Switch` with `SwitchChoice::Stop` that continues inside the track is
    /// `PlanDefect::EventWithoutResolution`. Each is the first found, in piece order then in
    /// event order.
    ///
    /// # Errors
    /// The first [`PlanDefect`] found.
    pub fn finish(self) -> core::result::Result<BlendTrack, PlanDefect> {
        let Self {
            id,
            chain,
            size,
            section,
            mut pieces,
            mut events,
            tol,
        } = self;
        pieces
            .sort_by(|(a_id, a), (b_id, b)| a.spine.t0.total_cmp(&b.spine.t0).then(a_id.cmp(b_id)));
        events.sort_by(|a, b| a.at.t.total_cmp(&b.at.t).then(a.id.cmp(&b.id)));
        let length = closed_length(&chain);
        let event_at = |t: f64| {
            events
                .iter()
                .find(|e| same_place(e.at.t, t, length, tol))
                .map(|e| e.id)
        };
        let mut linked: Vec<Piece> = Vec::new();
        for (piece_id, draft) in pieces {
            let mut ends = [EventId(0); 2];
            for (end, (slot, t)) in ends
                .iter_mut()
                .zip([draft.spine.t0, draft.spine.t1])
                .enumerate()
            {
                *slot = event_at(t).ok_or_else(|| PlanDefect::PieceWithoutEvent {
                    track: id.0,
                    piece: piece_id.0,
                    end: u8::from(end == 1),
                })?;
            }
            if let Some(before) = linked.last() {
                let gap = draft.spine.t0 - before.spine.t1;
                if gap.abs() > tol {
                    return Err(PlanDefect::GapBetweenPieces {
                        track: id.0,
                        after_piece: before.id.0,
                        gap,
                    });
                }
            }
            linked.push(Piece {
                id: piece_id,
                spine: draft.spine,
                support: draft.support,
                across: draft.across,
                rails: draft.rails,
                enclosure: draft.enclosure,
                ends,
                solver: draft.solver,
                geom: draft.geom,
            });
        }
        let span = linked
            .first()
            .zip(linked.last())
            .map(|(first, last)| [first.spine.t0, last.spine.t1]);
        let is_track_end =
            |t: f64| span.is_none_or(|[a, z]| (t - a).abs() <= tol || (t - z).abs() <= tol);
        for e in &events {
            let stops = matches!(
                e.kind,
                EventKind::Fold { .. }
                    | EventKind::Collapse { .. }
                    | EventKind::Switch {
                        choice: SwitchChoice::Stop,
                        ..
                    }
            );
            if stops && e.resolution == Resolution::Continues && !is_track_end(e.at.t) {
                return Err(PlanDefect::EventWithoutResolution {
                    track: id.0,
                    event: e.id.0,
                });
            }
        }
        Ok(BlendTrack {
            id,
            chain,
            size,
            section,
            pieces: linked,
            events,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curve::curve::Curve;
    use crate::math::Point3;
    use crate::primitive::api_curves::create_line_segment;
    use crate::topology::FaceId;

    const TOL: f64 = 1e-9;

    fn face(i: u32) -> Support {
        Support::Face {
            face: FaceId::from_index(i),
        }
    }

    fn rail(y: f64, x0: f64, x1: f64) -> Rail {
        let line = create_line_segment(Point3::new(x0, y, 0.0), Point3::new(x1, y, 0.0)).unwrap();
        Rail {
            curve: Curve::from(line),
            range: [x0, x1],
            pseudo_edge: None,
        }
    }

    /// Rails over `[t0, t1]`, the later part's after a switch.
    fn rails(t0: f64, t1: f64) -> [Rail; 2] {
        [rail(-1.0, t0, t1), rail(3.0, t0, t1)]
    }

    /// A piece over `[t0, t1]` of a straight chain along x, its rails on faces 1 and 2.
    fn draft(t0: f64, t1: f64) -> PieceDraft {
        PieceDraft {
            spine: SpineRange { t0, t1 },
            support: [face(1), face(2)],
            across: [Vec::new(), Vec::new()],
            rails: [rail(-1.0, t0, t1), rail(1.0, t0, t1)],
            enclosure: Enclosure::Exact,
            solver: None,
            geom: None,
        }
    }

    fn place(t: f64) -> Place {
        Place {
            t,
            point: Point3::new(t, 0.0, 0.0),
        }
    }

    fn builder() -> TrackBuilder {
        let chain = Chain {
            edges: vec![ChainEdge {
                edge: EdgeId::from_index(7),
                reversed: false,
                t0: 0.0,
                t1: 30.0,
            }],
            closed: false,
        };
        TrackBuilder::new(
            TrackId(3),
            chain,
            SizeLaw::Constant(4.0),
            SectionKind::Circle,
        )
    }

    fn end_event(b: &mut TrackBuilder, t: f64) -> EventId {
        b.event(
            place(t),
            EventKind::End {
                end: crate::blend::blend_corner::BlendEnd::OnEndFace,
                vertex: None,
                on: Vec::new(),
                across: Vec::new(),
            },
            EventSource::Topology,
            0.0,
            Resolution::Continues,
            TOL,
        )
    }

    fn vertex_event(b: &mut TrackBuilder, t: f64) -> EventId {
        b.event(
            place(t),
            EventKind::VertexRegion {
                vertex: crate::topology::VertexId::from_index(5),
                corner: crate::blend::blend_corner::BlendCorner::default(),
                tracks: vec![(TrackId(3), 0)],
            },
            EventSource::Topology,
            0.0,
            Resolution::Continues,
            TOL,
        )
    }

    /// Pieces and events added out of order come out ordered by `t` (events then by id),
    /// and each piece's ends are the events at its ends.
    #[test]
    fn finish_orders_pieces_and_events_and_links_ends() {
        let mut b = builder();
        let p_late = b.piece(draft(10.0, 30.0)).unwrap();
        let p_early = b.piece(draft(0.0, 10.0)).unwrap();
        let z = end_event(&mut b, 30.0);
        let m = vertex_event(&mut b, 10.0);
        let a = end_event(&mut b, 0.0);
        assert_eq!(
            end_event(&mut b, 0.0),
            a,
            "an equal event at the same t is the same"
        );
        let track = b.finish().unwrap();
        assert_eq!(track.id, TrackId(3));
        let pieces: Vec<PieceId> = track.pieces.iter().map(|p| p.id).collect();
        assert_eq!(pieces, [p_early, p_late]);
        let events: Vec<EventId> = track.events.iter().map(|e| e.id).collect();
        assert_eq!(events, [a, m, z]);
        assert_eq!(track.pieces[0].ends, [a, m]);
        assert_eq!(track.pieces[1].ends, [m, z]);
    }

    /// A piece whose end has no event is refused, naming the piece and the end.
    #[test]
    fn finish_rejects_a_piece_end_without_an_event() {
        let mut b = builder();
        let p = b.piece(draft(0.0, 30.0)).unwrap();
        end_event(&mut b, 0.0);
        assert_eq!(
            b.finish().unwrap_err(),
            PlanDefect::PieceWithoutEvent {
                track: 3,
                piece: p.0,
                end: 1
            }
        );
    }

    /// Two pieces that leave a gap between them are refused, naming the piece before it.
    #[test]
    fn finish_rejects_a_gap_between_pieces() {
        let mut b = builder();
        let p = b.piece(draft(0.0, 10.0)).unwrap();
        b.piece(draft(12.0, 30.0)).unwrap();
        for t in [0.0, 10.0, 12.0, 30.0] {
            end_event(&mut b, t);
        }
        assert_eq!(
            b.finish().unwrap_err(),
            PlanDefect::GapBetweenPieces {
                track: 3,
                after_piece: p.0,
                gap: 2.0
            }
        );
    }

    /// A fold that continues inside the track has no resolution; one at the track's end
    /// is where the track ends.
    #[test]
    fn finish_rejects_a_fold_that_continues_inside_the_track() {
        for (t, inside) in [(12.0, true), (30.0, false)] {
            let mut b = builder();
            b.piece(draft(0.0, 30.0)).unwrap();
            end_event(&mut b, 0.0);
            end_event(&mut b, 30.0);
            let fold = b.event(
                place(t),
                EventKind::Fold { side: Side::B },
                EventSource::Trace,
                0.0,
                Resolution::Continues,
                TOL,
            );
            let result = b.finish();
            if inside {
                assert_eq!(
                    result.unwrap_err(),
                    PlanDefect::EventWithoutResolution {
                        track: 3,
                        event: fold.0
                    }
                );
            } else {
                assert!(result.is_ok(), "{result:?}");
            }
        }
    }

    /// A spine that runs backwards is refused; overlapping pieces are a negative gap at
    /// `finish`.
    #[test]
    fn a_piece_must_not_overlap_another_or_run_backwards() {
        let mut b = builder();
        assert!(b.piece(draft(20.0, 10.0)).is_err());
        assert!(b.piece(draft(0.0, f64::NAN)).is_err());
        let p = b.piece(draft(0.0, 10.0)).unwrap();
        b.piece(draft(9.0, 30.0)).unwrap();
        for t in [0.0, 9.0, 10.0, 30.0] {
            end_event(&mut b, t);
        }
        assert_eq!(
            b.finish().unwrap_err(),
            PlanDefect::GapBetweenPieces {
                track: 3,
                after_piece: p.0,
                gap: -1.0
            }
        );
    }

    /// The same switch twice changes the piece once; a negative tolerance is refused.
    #[test]
    fn a_repeated_switch_changes_nothing() {
        let mut b = builder();
        b.piece(draft(0.0, 30.0)).unwrap();
        end_event(&mut b, 0.0);
        end_event(&mut b, 30.0);
        let border = Border::Smooth {
            edge: EdgeId::from_index(9),
            beyond: FaceId::from_index(4),
            same_surface: false,
        };
        let switch = |b: &mut TrackBuilder, tol: f64| {
            b.switch(
                Side::A,
                place(12.0),
                border,
                SwitchChoice::Next,
                face(4),
                rails(12.0, 30.0),
                0.0,
                tol,
            )
        };
        let s = switch(&mut b, TOL).unwrap();
        assert_eq!(switch(&mut b, TOL).unwrap(), s);
        assert!(switch(&mut b, -1.0).is_err());
        let track = b.finish().unwrap();
        assert_eq!(track.pieces.len(), 2);
        assert_eq!(track.pieces[1].across[0], [border]);
        assert_eq!(track.events.len(), 3);
    }

    /// A switch inside a piece splits it there: the earlier part keeps its supports, the
    /// later part takes the new support on the switching side and the border on its
    /// `across`; each part's rails cover its stretch; the switch event ends one and starts
    /// the other.
    #[test]
    fn switch_splits_the_piece_that_holds_its_place() {
        let mut b = builder();
        let whole = b.piece(draft(0.0, 30.0)).unwrap();
        let a = end_event(&mut b, 0.0);
        let z = end_event(&mut b, 30.0);
        let border = Border::Smooth {
            edge: EdgeId::from_index(9),
            beyond: FaceId::from_index(4),
            same_surface: false,
        };
        let s = b
            .switch(
                Side::B,
                place(12.0),
                border,
                SwitchChoice::Next,
                face(4),
                rails(12.0, 30.0),
                0.0,
                TOL,
            )
            .unwrap();
        let track = b.finish().unwrap();
        assert_eq!(track.pieces.len(), 2);
        let (early, late) = (&track.pieces[0], &track.pieces[1]);
        assert_eq!(early.id, whole);
        assert_eq!(early.spine, SpineRange { t0: 0.0, t1: 12.0 });
        assert_eq!(late.spine, SpineRange { t0: 12.0, t1: 30.0 });
        assert_eq!(early.support, [face(1), face(2)]);
        assert_eq!(late.support, [face(1), face(4)]);
        assert!(early.across[1].is_empty() && late.across[0].is_empty());
        assert_eq!(late.across[1], [border]);
        assert_eq!(early.ends, [a, s]);
        assert_eq!(late.ends, [s, z]);
        for side in 0..2 {
            assert_eq!(early.rails[side].range, [0.0, 12.0]);
            assert_eq!(late.rails[side].range, [12.0, 30.0]);
        }
        let k = crate::kernel::Kernel::default();
        let late_b = late.rails[1]
            .curve
            .evaluate_point(&k, late.rails[1].range[0]);
        assert!(
            (late_b.unwrap().y - 3.0).abs() < 1e-12,
            "the later part's rails are the switch's"
        );
        let switch = track.event(s).unwrap();
        assert_eq!(
            switch.kind,
            EventKind::Switch {
                side: Side::B,
                border,
                choice: SwitchChoice::Next
            }
        );
        assert_eq!(switch.resolution, Resolution::Continues);
    }

    /// A switch at a piece's start changes that whole piece; a Stop, and a place no piece
    /// holds, are refused.
    #[test]
    fn switch_at_a_piece_start_changes_the_whole_piece() {
        let mut b = builder();
        b.piece(draft(0.0, 10.0)).unwrap();
        b.piece(draft(10.0, 30.0)).unwrap();
        for t in [0.0, 30.0] {
            end_event(&mut b, t);
        }
        let border = Border::Convex {
            edge: EdgeId::from_index(9),
            beyond: FaceId::from_index(4),
        };
        let pipe = Support::EdgePipe {
            edge: EdgeId::from_index(9),
            fan: crate::blend::edge_support::FanParameter::U,
        };
        b.switch(
            Side::A,
            place(10.0),
            border,
            SwitchChoice::Pipe,
            pipe,
            rails(10.0, 30.0),
            0.0,
            TOL,
        )
        .unwrap();
        assert!(b
            .switch(
                Side::A,
                place(10.0),
                border,
                SwitchChoice::Stop,
                pipe,
                rails(10.0, 30.0),
                0.0,
                TOL
            )
            .is_err());
        assert!(b
            .switch(
                Side::A,
                place(30.0),
                border,
                SwitchChoice::Pipe,
                pipe,
                rails(10.0, 30.0),
                0.0,
                TOL
            )
            .is_err());
        let track = b.finish().unwrap();
        assert_eq!(track.pieces.len(), 2);
        assert_eq!(track.pieces[0].support, [face(1), face(2)]);
        assert_eq!(track.pieces[1].support, [pipe, face(2)]);
        assert_eq!(track.pieces[1].across[0], [border]);
    }

    /// `rest` changes one piece's support and adds its border once, with no event and no
    /// split; a piece the track does not have is refused.
    #[test]
    fn rest_changes_one_piece_with_no_event() {
        let mut b = builder();
        b.piece(draft(0.0, 10.0)).unwrap();
        let late = b.piece(draft(10.0, 30.0)).unwrap();
        for t in [0.0, 10.0, 30.0] {
            end_event(&mut b, t);
        }
        let border = Border::Smooth {
            edge: EdgeId::from_index(9),
            beyond: FaceId::from_index(4),
            same_surface: false,
        };
        for _ in 0..2 {
            b.rest(late, Side::B, face(4), border).unwrap();
        }
        assert!(b.rest(PieceId(5), Side::B, face(4), border).is_err());
        assert_eq!(b.drafts().len(), 2);
        assert_eq!(b.events().len(), 3);
        let track = b.finish().unwrap();
        assert_eq!(track.pieces[0].support, [face(1), face(2)]);
        assert!(track.pieces[0].across[1].is_empty());
        assert_eq!(track.pieces[1].support, [face(1), face(4)]);
        assert_eq!(track.pieces[1].across[1], [border]);
    }

    /// On a closed chain the end of the chain is the place `t = 0`: a piece round the whole
    /// chain starts and ends on its one `Closes` event.
    #[test]
    fn a_closed_chain_s_piece_ends_on_its_closes_event() {
        let chain = Chain {
            edges: vec![ChainEdge {
                edge: EdgeId::from_index(7),
                reversed: false,
                t0: 0.0,
                t1: 30.0,
            }],
            closed: true,
        };
        let mut b = TrackBuilder::new(
            TrackId(3),
            chain,
            SizeLaw::Constant(4.0),
            SectionKind::Circle,
        );
        b.piece(draft(0.0, 30.0)).unwrap();
        let c = b.event(
            place(0.0),
            EventKind::Closes,
            EventSource::Topology,
            0.0,
            Resolution::Continues,
            TOL,
        );
        assert!(b.has_event_at(30.0, TOL) && !b.has_event_at(15.0, TOL));
        assert_eq!(b.spines(), [SpineRange { t0: 0.0, t1: 30.0 }]);
        let track = b.finish().unwrap();
        assert_eq!(track.pieces[0].ends, [c, c]);
    }

    /// `size` sets an event's first size, and refuses an event the track does not have.
    #[test]
    fn size_sets_an_events_first_size() {
        let mut b = builder();
        let e = end_event(&mut b, 0.0);
        let fit = FitSize {
            size: 2.0,
            edge: Some(EdgeId::from_index(7)),
            kind: crate::error::blend::FitKind::Radius,
        };
        b.size(e, fit).unwrap();
        assert!(b.size(EventId(99), fit).is_err());
        let track = b.finish().unwrap();
        assert_eq!(track.event(e).unwrap().first_size, Some(fit));
    }
}
