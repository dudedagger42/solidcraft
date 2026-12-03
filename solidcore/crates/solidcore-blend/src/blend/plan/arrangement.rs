//! How the rails of every track cut each input face: the loops left of a face once the bands
//! are taken off. Declared by step 0; filled by BT-52.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Deviations: not ported.

use super::support::Side;
use super::track::{PieceId, TrackId};
use crate::topology::{EdgeId, FaceId, VertexId};

/// How the rails of every track cut one input face.
#[derive(Debug, Clone)]
pub struct FaceCut {
    /// The face.
    pub face: FaceId,
    /// Every rail stretch on the face: track, piece, side.
    pub rails: Vec<(TrackId, PieceId, Side)>,
    /// The loops left of the face once the bands are taken off, each a cyclic list of rail
    /// stretches and original edge stretches.
    pub loops: Vec<Vec<LoopSegment>>,
}

/// One stretch of a loop of a face's cut.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LoopSegment {
    /// A rail of a piece.
    Rail {
        /// The track.
        track: TrackId,
        /// The piece.
        piece: PieceId,
        /// The side of the rail.
        side: Side,
    },
    /// A stretch of an original edge.
    Edge {
        /// The edge.
        edge: EdgeId,
        /// The stretch of the edge's parameter.
        range: [f64; 2],
    },
    /// The boundary of a vertex region: closed by the corner construction, counted as a
    /// face in the closure check.
    Region {
        /// The vertex of the region.
        vertex: VertexId,
    },
}

/// How all rails cut each input face.
#[derive(Debug, Clone, Default)]
pub struct Arrangement {
    /// The cut of each face a rail lies on.
    pub faces: Vec<FaceCut>,
}
