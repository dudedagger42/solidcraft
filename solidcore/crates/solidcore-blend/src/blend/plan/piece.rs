//! A piece of a track: a stretch over which both feet rest on fixed supports, with its rails.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Deviations: not ported.

use super::support::Support;
use super::track::{EventId, PieceId};
use crate::blend::fillet_geom::p1::FilletSolverId;
use crate::blend::ids::FilletGeomId;
use crate::curve::curve::Curve;
use crate::query::border::Border;
use crate::topology::EdgeId;

/// A closed stretch `[t0, t1]` of a track's parameter, `t0 <= t1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpineRange {
    /// The start of the stretch.
    pub t0: f64,
    /// The end of the stretch.
    pub t1: f64,
}

/// How a piece's rails are known to lie on its supports (invariant 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Enclosure {
    /// Closed form: both rails are exact curves on exact supports.
    Exact,
    /// Certified: a stored bound on each rail's distance from its support over the whole
    /// range.
    Certified {
        /// The bound, per side.
        bound: [f64; 2],
    },
    /// Bracketed: the rail is within `bound` at the roots that bracket the piece and at the
    /// stations between them; not a certificate between stations.
    Bracketed {
        /// The bound, per side.
        bound: [f64; 2],
    },
}

/// One rail of one piece: the foot's curve, in 3D, on the piece's support of that side.
#[derive(Debug, Clone)]
pub struct Rail {
    /// The 3D contact curve.
    pub curve: Curve,
    /// The curve's parameter range this piece uses.
    pub range: [f64; 2],
    /// The edge of the session's pseudo B-rep (`FilletBrep`) that carries it, while the old
    /// pipeline still builds from the pseudo B-rep. Removed by BT-58.
    pub pseudo_edge: Option<EdgeId>,
}

/// A stretch of a track over which both feet rest on fixed supports.
#[derive(Debug, Clone)]
pub struct Piece {
    /// The piece's id in its track.
    pub id: PieceId,
    /// The stretch of the track's parameter.
    pub spine: SpineRange,
    /// What each foot rests on, indexed by `Side as usize`.
    pub support: [Support; 2],
    /// The borders the band crosses between the picked chain and each foot, nearest the
    /// chain first, with no length limit. Empty when the foot is on the face beside the
    /// chain. This is "the support beyond a face is a sequence": two strips inside the band
    /// are two `Smooth` borders here.
    pub across: [Vec<Border>; 2],
    /// The rail of each side, indexed by `Side as usize`.
    pub rails: [Rail; 2],
    /// How the rails are known to lie on the supports.
    pub enclosure: Enclosure,
    /// The events the piece starts and ends on (invariant 2).
    pub ends: [EventId; 2],
    /// The solver that filled the piece. Engine bookkeeping for the builder (`plan::build`)
    /// only. A consumer must not branch on it (invariant 5).
    pub solver: Option<FilletSolverId>,
    /// The solver geometry that filled the piece. Engine bookkeeping for the builder
    /// (`plan::build`) only. A consumer must not branch on it (invariant 5).
    pub geom: Option<FilletGeomId>,
}
