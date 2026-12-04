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
use super::support::{of_side, Side, Support};
use super::track::{BlendTrack, EventId, PieceId, TrackId};
use crate::query::border::Border;
use crate::topology::{EdgeId, FaceId, VertexId};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::plan::blend_plan::{PlanInput, PlanStage, Policy, SectionKind, SizeLaw};
    use crate::blend::plan::event::{EventSource, Place, SwitchChoice};
    use crate::blend::plan::piece::Enclosure;
    use crate::blend::plan::track::{Chain, ChainEdge, PieceDraft, TrackBuilder};
    use crate::curve::curve::Curve;
    use crate::error::blend::NoRoomReason;
    use crate::math::Point3;
    use crate::primitive::api_curves::create_line_segment;

    const TOL: f64 = 1e-9;

    fn face(i: u32) -> Support {
        Support::Face {
            face: FaceId::from_index(i),
        }
    }

    fn rails(_t0: f64, _t1: f64) -> [Rail; 2] {
        [rail(-1.0), rail(1.0)]
    }

    fn rail(y: f64) -> Rail {
        let line =
            create_line_segment(Point3::new(0.0, y, 0.0), Point3::new(30.0, y, 0.0)).unwrap();
        Rail {
            curve: Curve::from(line),
            range: [0.0, 30.0],
            pseudo_edge: None,
        }
    }

    fn place(t: f64) -> Place {
        Place {
            t,
            point: Point3::new(t, 0.0, 0.0),
        }
    }

    /// A track over `[0, 30]` on faces 1 and 2 whose side B switches onto face 4 across a
    /// border with face 3 behind it at 12, ending in `last`'s resolution at 30.
    fn track(id: u32, closed: bool, last: Resolution) -> BlendTrack {
        let chain = Chain {
            edges: vec![ChainEdge {
                edge: EdgeId::from_index(7 + id),
                reversed: false,
                t0: 0.0,
                t1: 30.0,
            }],
            closed,
        };
        let mut b = TrackBuilder::new(
            TrackId(id),
            chain,
            SizeLaw::Constant(4.0),
            SectionKind::Circle,
        );
        b.piece(PieceDraft {
            spine: SpineRange { t0: 0.0, t1: 30.0 },
            support: [face(1), face(2)],
            across: [Vec::new(), Vec::new()],
            rails: [rail(-1.0), rail(1.0)],
            enclosure: Enclosure::Exact,
            solver: None,
            geom: None,
        })
        .unwrap();
        let start = if closed {
            EventKind::Closes
        } else {
            EventKind::Fold { side: Side::A }
        };
        b.event(
            place(0.0),
            start,
            EventSource::Trace,
            0.0,
            Resolution::Continues,
            TOL,
        );
        b.event(
            place(30.0),
            EventKind::Fold { side: Side::B },
            EventSource::Trace,
            0.0,
            last,
            TOL,
        );
        let border = Border::Smooth {
            edge: EdgeId::from_index(9),
            beyond: FaceId::from_index(3),
            same_surface: false,
        };
        b.switch(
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
        b.finish().unwrap()
    }

    fn plan(tracks: Vec<BlendTrack>) -> BlendPlan {
        BlendPlan {
            input: PlanInput {
                picks: Vec::new(),
                policy: Policy {
                    smooth: SwitchChoice::Next,
                    convex_blend_at_rim: SwitchChoice::Continue,
                    concave_blend_at_rim: SwitchChoice::Pipe,
                    wall: SwitchChoice::Continue,
                    open: SwitchChoice::Stop,
                    turn: crate::blend::blend_corner::TurnChoice::Mitre,
                    chamfer_corner: crate::blend::blend_corner::BlendChamferCorner::Mitre,
                },
            },
            tracks,
            arrangement: None,
            stages: Vec::new(),
            stage: PlanStage::Traced,
            defects: Vec::new(),
        }
    }

    /// At a piece boundary the later piece holds `t`; a closed track's ends are its `Closes`
    /// twice; the outcome is the first refusal in track order; the band faces are sorted,
    /// each once, faces behind an `across` border included.
    #[test]
    fn the_consumer_api_reads_boundaries_ends_outcome_and_band_faces() {
        let open = track(0, false, Resolution::Continues);
        assert_eq!(open.piece_at(12.0).unwrap().spine.t0, 12.0);
        assert_eq!(open.piece_at(5.0).unwrap().spine.t0, 0.0);
        assert_eq!(open.support_at(Side::B, 12.0), Some(&face(4)));
        assert_eq!(open.support_at(Side::B, 11.0), Some(&face(2)));
        assert_eq!(open.rail(Side::A).len(), 2);
        let [first, last] = open.ends().unwrap();
        assert_eq!((first.at.t, last.at.t), (0.0, 30.0));
        assert_eq!(open.events_in(SpineRange { t0: 5.0, t1: 30.0 }).len(), 2);

        let closed = track(1, true, Resolution::Continues);
        let [a, z] = closed.ends().unwrap();
        assert!(matches!(a.kind, EventKind::Closes) && matches!(z.kind, EventKind::Closes));

        let refusing = Resolution::Refuses(NoRoomReason::BallDoesNotFit);
        let p = plan(vec![
            open.clone(),
            track(1, false, refusing),
            track(2, false, refusing),
        ]);
        let refused = p.track(TrackId(1)).unwrap().events.last().unwrap().id;
        assert_eq!(
            p.outcome(),
            PlanOutcome::Refused {
                track: TrackId(1),
                event: refused
            }
        );
        assert_eq!(plan(vec![open]).outcome(), PlanOutcome::Builds);
        let faces: Vec<u32> = p.band_faces().iter().map(|f| f.index()).collect();
        assert_eq!(faces, [1, 2, 3, 4]);
        assert_eq!(p.pieces_on_face(FaceId::from_index(4)).len(), 3);
        assert_eq!(
            p.track_of_edge(EdgeId::from_index(8)).unwrap().0.id,
            TrackId(1)
        );
        assert_eq!(
            p.stages(),
            [Stage {
                tracks: vec![TrackId(0), TrackId(1), TrackId(2)]
            }]
        );
    }
}
