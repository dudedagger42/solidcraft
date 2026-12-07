//! The events of a track: where a foot's support changes, two bands meet, a track ends,
//! folds, collapses or closes, and the vertices where a declared corner construction joins
//! the blends.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Deviations: not ported.

use super::piece::SpineRange;
use super::support::Side;
use super::track::{EventId, TrackId};
use crate::blend::blend_corner::BlendEnd;
use crate::error::blend::{FitSize, NoRoomReason};
use crate::math::Point3;
use crate::query::border::Border;
use crate::topology::{EdgeId, FaceId, VertexId};
pub use solidcore_kernel::blend::blend_corner::class::{
    BallKind, ChamferKind, CornerClass, JoinKind, RollOverKind, SetbackDecline, SetbackFillKind,
    SetbackWhy, TurnShape, Unbuilt,
};

/// A place on a track: its parameter and the spine point there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// The track parameter.
    pub t: f64,
    /// The spine (ball centre) point there. For a `VertexRegion` or an `End` at a vertex with
    /// no spine point yet, the vertex's point.
    pub point: Point3,
}

/// What a foot does at a border it reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchChoice {
    /// It rolls on onto the face beyond (`Border::Smooth`, and `Border::Seam` never reaches
    /// here). The next piece's support is `Support::Face { beyond }`.
    Next,
    /// It rolls on the edge itself. The next piece's support is `Support::EdgePipe`.
    Pipe,
    /// It stays on the face continued past the border; the blend is trimmed at its crease
    /// with the face beyond. The next piece's support is `Support::Continued`.
    Continue,
    /// Nothing continues it: the event is a refusal, or the track's `End` lies here.
    Stop,
}

/// How two tracks' bands meet on a face both roll on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetContact {
    /// The rails touch at a point (their intersection proves a point).
    Touch,
    /// The rails cross transversally.
    Cross,
    /// One rail runs inside the other's band over a range.
    Overlap,
}

/// Where an event comes from. Geometric events are found along the trace; topological ones
/// are seeded at the picked chain's vertices before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventSource {
    /// Found along the trace.
    Trace,
    /// Seeded at a vertex of the picked chain.
    Topology,
}

/// What follows the event. Every event has one: there is no "trace stopped".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// A piece, a corner construction or an end construction continues from it.
    Continues,
    /// The blend is refused here, for this reason. The size comes from `Event::first_size`.
    Refuses(NoRoomReason),
}

/// What happens at an event.
#[derive(Debug, Clone, PartialEq)]
pub enum EventKind {
    /// Side `side`'s foot reaches `border`; `choice` says what it does there.
    Switch {
        /// The foot.
        side: Side,
        /// The border reached.
        border: Border,
        /// What the foot does there.
        choice: SwitchChoice,
    },
    /// This track's band meets track `other`'s on the face `on`, over `range` of this track
    /// and `other_range` of the other (a point contact has zero-length ranges).
    Meet {
        /// The other track.
        other: TrackId,
        /// The face both bands roll on.
        on: FaceId,
        /// The stretch of this track.
        range: SpineRange,
        /// The stretch of the other track.
        other_range: SpineRange,
        /// How the bands meet.
        contact: MeetContact,
    },
    /// The track ends: how (`BlendEnd`), at which vertex if at one, and on which faces its
    /// end curve lies, in order from side A to side B. More than one face means an end
    /// across a border; the borders between them are `Switch` events of the end's own short
    /// walk and are listed in `across`.
    End {
        /// How the track ends.
        end: BlendEnd,
        /// The vertex it ends at, if at one.
        vertex: Option<VertexId>,
        /// The faces its end curve lies on, from side A to side B.
        on: Vec<FaceId>,
        /// The borders between those faces.
        across: Vec<Border>,
    },
    /// The ball's section folds on `side` (the regularity check of `generic-blend.md` §3.3
    /// fails there).
    Fold {
        /// The side that folds.
        side: Side,
    },
    /// Side `side`'s offset collapses (the ball is as wide as the face curves).
    Collapse {
        /// The side whose offset collapses.
        side: Side,
    },
    /// The track closes on itself at its start. A closed track has exactly one, at `t = 0`.
    Closes,
    /// A blended vertex of the picked chain, with what is built there, chosen once
    /// ([`CornerClass`]; its tag, with a Turn's mode, is `class.as_blend_corner()`). `tracks`
    /// lists every track that arrives. Mixed-convexity and unequal-radius corners are
    /// constructions seeded here; they are not envelope events.
    VertexRegion {
        /// The vertex.
        vertex: VertexId,
        /// What is built there.
        class: CornerClass,
        /// Every track that arrives, with where it hands over to the region.
        tracks: Vec<RegionArm>,
        /// What the region takes of the faces at the vertex.
        footprint: Footprint,
        /// The faces the region's construction adds to the cut complex.
        faces: u8,
        /// The edges of the region's boundary that it leaves open, declared (an open
        /// Setback's hole).
        free_edges: u8,
    },
}

/// One track arriving at a vertex region.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegionArm {
    /// The track.
    pub track: TrackId,
    /// The end it arrives by (`0` start, `1` end).
    pub end: u8,
    /// The track parameter where its last piece ends and the region begins.
    pub handover: f64,
}

/// How far a vertex region's extent is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RegionExtent {
    /// Not measured: the handovers are where the recorded pieces end, and no reach is
    /// given.
    #[default]
    Unmeasured,
    /// From a model that does not fix it before the pieces are built: it may move.
    Provisional,
    /// Fixed before any piece is built.
    Fixed,
}

/// What a vertex region takes of the faces at its vertex.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Footprint {
    /// How far the handovers and the reaches are known.
    pub extent: RegionExtent,
    /// Each face the region lies on, with a bound on how far from the vertex it reaches
    /// along that face. In ring order about the vertex.
    pub reach: Vec<(FaceId, f64)>,
}

/// An event of a track.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// The event's id in its track.
    pub id: EventId,
    /// Where on the track it is.
    pub at: Place,
    /// What happens there.
    pub kind: EventKind,
    /// Where it comes from.
    pub source: EventSource,
    /// The scalar whose root in `t` is the event, evaluated a tolerance before it (signed
    /// distance of the foot to the border for a `Switch`, the regularity value for a `Fold`,
    /// the rails' distance for a `Meet`). `0.0` for topological events.
    pub margin: f64,
    /// The size at which this event first occurs as the blend's size grows from zero with
    /// everything else fixed, where a 1-D solve exists for this event on these supports
    /// (`plan::size`). A blend strictly smaller does not have this event. `None`: no solve
    /// exists yet for this kind on these supports; a refusal from such an event names no
    /// size and is listed in `check.rs`'s `UNSIZED` table, which only shrinks.
    pub first_size: Option<FitSize<EdgeId>>,
    /// What follows it.
    pub resolution: Resolution,
}
