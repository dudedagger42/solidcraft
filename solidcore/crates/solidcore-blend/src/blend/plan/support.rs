//! What each foot of the rolling ball rests on over one piece of a track.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Deviations: not ported.

use super::piece::SpineRange;
use super::track::TrackId;
use crate::blend::edge_support::FanParameter;
use crate::query::border::Border;
use crate::topology::{EdgeId, FaceId};

/// One of the ball's two feet. `A` is the side of the chain's first edge's first edge use
/// (`FilletSolver::edgeuses[0]`); it is kept along the whole track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    /// The side of the chain's first edge's first edge use.
    A = 0,
    /// The other side.
    B = 1,
}

/// The element of `pair` for `side`.
pub(super) fn of_side<T>(pair: &[T; 2], side: Side) -> &T {
    let [a, b] = pair;
    match side {
        Side::A => a,
        Side::B => b,
    }
}

/// The element of `pair` for `side`, to change.
pub(super) fn of_side_mut<T>(pair: &mut [T; 2], side: Side) -> &mut T {
    let [a, b] = pair;
    match side {
        Side::A => a,
        Side::B => b,
    }
}

/// What one foot of the ball rests on over one piece.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Support {
    /// The foot is inside the trimmed face `face`. A face made by an earlier feature's blend
    /// is a `Face` like any other.
    Face {
        /// The face.
        face: FaceId,
    },
    /// The foot is on `face`'s surface continued past the border `past`, outside the trimmed
    /// face: the overflow policy of `generic-blend.md` §3.4 (the blend is kept and trimmed at
    /// its crease). A named choice, never a default domain.
    Continued {
        /// The face whose surface is continued.
        face: FaceId,
        /// The border it is continued past.
        past: Border,
    },
    /// The ball rolls on the sharp edge `edge`: the foot is on the pipe of the ball's radius
    /// about the edge, over the fan between the edge's faces (`blend::edge_support`).
    EdgePipe {
        /// The sharp edge.
        edge: EdgeId,
        /// The pipe's parameter that runs over the fan.
        fan: FanParameter,
    },
    /// The foot is on the surface of another blend of this same call, over `span` of that
    /// track. This is what makes a build order a fact read from the plan.
    Blend {
        /// The other blend's track.
        track: TrackId,
        /// The stretch of that track's parameter.
        span: SpineRange,
    },
}
