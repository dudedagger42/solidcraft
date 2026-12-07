//! The defects of a blend plan (`solidcore_blend::blend::plan`): a plan that breaks one of its
//! invariants.
//!
//! Upstream: none. One of the modules of the blend error causes, re-exported from
//! [`super`]. Not a cause of a blend failure: while the plan is an observation, a defect is
//! stored on the plan and never changes the blend's result.

/// A blend plan that breaks one of its invariants. Ids are the plan's and the body's raw
/// indices (`TrackId.0`, `PieceId.0`, `EventId.0`, `FaceId::index`, `EdgeId::index`).
#[derive(Debug, Clone, PartialEq)]
pub enum PlanDefect {
    /// `Support::Blend` names a track or span the plan does not have.
    DanglingSupport {
        /// The track of the piece.
        track: u32,
        /// The piece.
        piece: u32,
        /// The side of the foot (`0` A, `1` B).
        side: u8,
    },
    /// Invariant 6: the cut complex, vertex regions counted as faces, fails Euler's formula.
    EulerFails {
        /// The complex's vertices.
        vertices: usize,
        /// The complex's edges.
        edges: usize,
        /// The complex's faces, vertex regions included.
        faces: usize,
        /// The complex's shells.
        shells: usize,
        /// Twice the genus.
        genus_twice: i64,
    },
    /// Invariant 2: a `Switch` with `SwitchChoice::Stop`, a `Fold` or a `Collapse` whose
    /// resolution is `Continues`.
    EventWithoutResolution {
        /// The track of the event.
        track: u32,
        /// The event.
        event: u32,
    },
    /// Invariant 2: two consecutive pieces do not share an end.
    GapBetweenPieces {
        /// The track of the pieces.
        track: u32,
        /// The piece before the gap.
        after_piece: u32,
        /// The gap, in the track parameter.
        gap: f64,
    },
    /// Invariant 6: a loop of a face's cut does not close.
    LoopOpen {
        /// The face of the cut.
        face: u32,
        /// The gap in the loop.
        gap: f64,
    },
    /// A producer or the driver could not record (its message), while the plan is an
    /// observation only.
    NotRecorded {
        /// The producer, or the recorder's step, that could not record.
        producer: &'static str,
        /// Why: the error's message.
        why: String,
    },
    /// Invariant 2: a piece starts or ends where no event is.
    PieceWithoutEvent {
        /// The track of the piece.
        track: u32,
        /// The piece.
        piece: u32,
        /// The end of the piece (`0` start, `1` end).
        end: u8,
    },
    /// Invariant 1: a rail is farther than its enclosure's bound from its named support.
    RailOffSupport {
        /// The track of the piece.
        track: u32,
        /// The piece.
        piece: u32,
        /// The side of the rail (`0` A, `1` B).
        side: u8,
        /// The rail's parameter where it is off its support.
        rail_t: f64,
        /// The rail's distance from its support there.
        distance: f64,
    },
    /// Invariant 4 (static half): a refusing event with no `first_size` whose kind is not in
    /// the `UNSIZED` table.
    RefusalWithoutSize {
        /// The track of the event.
        track: u32,
        /// The event.
        event: u32,
    },
    /// A track reaches a blended vertex that no event of it names with a class: neither an
    /// `End` nor a `VertexRegion` there, or a region that lists no arm for the track.
    RegionWithoutClass {
        /// The track that reaches the vertex.
        track: u32,
        /// The vertex.
        vertex: u32,
    },
    /// A seam ends a piece (a parameterisation boundary taken for a support boundary).
    SeamEndsPiece {
        /// The track of the piece.
        track: u32,
        /// The piece.
        piece: u32,
        /// The seam edge.
        edge: u32,
    },
    /// The stages have a cycle: two tracks each rest on the other.
    StageCycle {
        /// The tracks on the cycle.
        tracks: Vec<u32>,
    },
}
