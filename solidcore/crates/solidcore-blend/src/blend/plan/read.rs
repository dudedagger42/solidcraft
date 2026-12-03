//! The consumer API: later stages read the plan through these functions only. A consumer
//! never matches on `Piece::solver`, `Piece::geom`, `FilletGeomType`, `FilletEdgeType`,
//! `rolled_faces`, `rolled_edges` or a producer's name.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Deviations: not ported. Pure lookups on the plan's data; none reads the body.

use super::arrangement::FaceCut;
use super::blend_plan::{BlendPlan, PlanOutcome};
use super::event::{Event, EventKind, Resolution};
use super::piece::{Piece, Rail, SpineRange};
use super::stage::Stage;
use super::support::{Side, Support};
use super::track::{BlendTrack, EventId, PieceId, TrackId};
use crate::query::border::Border;
use crate::topology::{EdgeId, FaceId, VertexId};

/// The element of `pair` for `side`.
fn of_side<T>(pair: &[T; 2], side: Side) -> &T {
    let [a, b] = pair;
    match side {
        Side::A => a,
        Side::B => b,
    }
}

impl BlendPlan {
    /// The track `id`.
    #[must_use]
    pub fn track(&self, id: TrackId) -> Option<&BlendTrack> {
        self.tracks.iter().find(|t| t.id == id)
    }

    /// The track that blends `edge`, and the stretch of its parameter the edge covers.
    #[must_use]
    pub fn track_of_edge(&self, edge: EdgeId) -> Option<(&BlendTrack, SpineRange)> {
        self.tracks.iter().find_map(|track| {
            track
                .chain
                .edges
                .iter()
                .find(|e| e.edge == edge)
                .map(|e| (track, SpineRange { t0: e.t0, t1: e.t1 }))
        })
    }

    /// Every piece with a foot on `face` (as `Face` or `Continued`), with its track and side.
    #[must_use]
    pub fn pieces_on_face(&self, face: FaceId) -> Vec<(TrackId, &Piece, Side)> {
        let mut out = Vec::new();
        for track in &self.tracks {
            for piece in &track.pieces {
                for side in [Side::A, Side::B] {
                    if let Support::Face { face: f } | Support::Continued { face: f, .. } =
                        *of_side(&piece.support, side)
                    {
                        if f == face {
                            out.push((track.id, piece, side));
                        }
                    }
                }
            }
        }
        out
    }

    /// Every face any band touches: supports and every face behind an `across` border.
    /// Sorted, each once.
    #[must_use]
    pub fn band_faces(&self) -> Vec<FaceId> {
        let mut faces = Vec::new();
        for piece in self.tracks.iter().flat_map(|t| &t.pieces) {
            for support in &piece.support {
                if let Support::Face { face } | Support::Continued { face, .. } = *support {
                    faces.push(face);
                }
            }
            faces.extend(
                piece
                    .across
                    .iter()
                    .flatten()
                    .copied()
                    .filter_map(Border::beyond),
            );
        }
        faces.sort_unstable();
        faces.dedup();
        faces
    }

    /// The vertex region at `vertex`, with the track that holds it.
    #[must_use]
    pub fn vertex_region(&self, vertex: VertexId) -> Option<(TrackId, &Event)> {
        self.tracks.iter().find_map(|track| {
            track
                .events
                .iter()
                .find(
                    |e| matches!(e.kind, EventKind::VertexRegion { vertex: v, .. } if v == vertex),
                )
                .map(|e| (track.id, e))
        })
    }

    /// Every `Meet` between the two tracks, from `a`'s side.
    #[must_use]
    pub fn meets(&self, a: TrackId, b: TrackId) -> Vec<&Event> {
        self.track(a).map_or_else(Vec::new, |track| {
            track
                .events
                .iter()
                .filter(|e| matches!(e.kind, EventKind::Meet { other, .. } if other == b))
                .collect()
        })
    }

    /// The plan's outcome: `Builds`, or the first refusing event, in track order then `t`
    /// order.
    #[must_use]
    pub fn outcome(&self) -> PlanOutcome {
        self.tracks
            .iter()
            .find_map(|track| {
                track
                    .events
                    .iter()
                    .find(|e| matches!(e.resolution, Resolution::Refuses(_)))
                    .map(|e| PlanOutcome::Refused {
                        track: track.id,
                        event: e.id,
                    })
            })
            .unwrap_or(PlanOutcome::Builds)
    }

    /// The build order (one stage of every track when `stages` is empty).
    #[must_use]
    pub fn stages(&self) -> Vec<Stage> {
        if self.stages.is_empty() {
            vec![Stage {
                tracks: self.tracks.iter().map(|t| t.id).collect(),
            }]
        } else {
            self.stages.clone()
        }
    }

    /// The cut of `face`, once the arrangement exists.
    #[must_use]
    pub fn face_cut(&self, face: FaceId) -> Option<&FaceCut> {
        self.arrangement
            .as_ref()?
            .faces
            .iter()
            .find(|cut| cut.face == face)
    }
}

impl BlendTrack {
    /// The piece `id`.
    #[must_use]
    pub fn piece(&self, id: PieceId) -> Option<&Piece> {
        self.pieces.iter().find(|p| p.id == id)
    }

    /// The event `id`.
    #[must_use]
    pub fn event(&self, id: EventId) -> Option<&Event> {
        self.events.iter().find(|e| e.id == id)
    }

    /// The piece holding `t`. At a piece boundary: the later piece.
    #[must_use]
    pub fn piece_at(&self, t: f64) -> Option<&Piece> {
        self.pieces
            .iter()
            .rev()
            .find(|p| p.spine.t0 <= t && t <= p.spine.t1)
    }

    /// What `side`'s foot rests on at `t` (at a piece boundary: on the later piece).
    #[must_use]
    pub fn support_at(&self, side: Side, t: f64) -> Option<&Support> {
        self.piece_at(t).map(|p| of_side(&p.support, side))
    }

    /// The events with `range.t0 <= at.t <= range.t1`, in order.
    #[must_use]
    pub fn events_in(&self, range: SpineRange) -> Vec<&Event> {
        self.events
            .iter()
            .filter(|e| range.t0 <= e.at.t && e.at.t <= range.t1)
            .collect()
    }

    /// The track's first and last event: `End`, `VertexRegion`, or `Closes` twice for a
    /// closed track.
    #[must_use]
    pub fn ends(&self) -> Option<[&Event; 2]> {
        let first = self.events.first()?;
        if self.chain.closed {
            if let Some(closes) = self
                .events
                .iter()
                .find(|e| matches!(e.kind, EventKind::Closes))
            {
                return Some([closes, closes]);
            }
        }
        Some([first, self.events.last()?])
    }

    /// The rail of `side` as a sequence of pieces' rails, in order: what trim, classify and
    /// the face builder walk.
    #[must_use]
    pub fn rail(&self, side: Side) -> Vec<(&Piece, &Rail)> {
        self.pieces
            .iter()
            .map(|p| (p, of_side(&p.rails, side)))
            .collect()
    }
}
