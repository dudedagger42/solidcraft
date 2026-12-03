//! What a face's boundary is to a rolling ball's foot that reaches it, typed at the place the
//! foot reaches it: the borders of the blend plan (`solidcore_blend::blend::plan`).
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! | Rust               | Upstream |
//! |--------------------|----------|
//! | [`Border`]         | none     |
//! | [`Crossing`]       | none     |
//! | [`border_at`]      | none     |
//! | [`first_crossing`] | none     |
//! | [`borders_of`]     | none     |
//!
//! The walker works in 3D on the body: it never reads a parameter-space position to decide
//! which side of a seam something is on. It classifies at the place, so an edge whose
//! convexity changes along it gives different borders at different parameters. It is
//! read-only: nothing here edits the body's topology or geometry.
//!
//! Deviations: not ported. The three functions refuse with an invalid-input error until the
//! walker is built.

use crate::curve::curve::Curve;
use crate::error::{Result, SolidError};
use crate::kernel::Kernel;
use crate::math::Point3;
use crate::topology::{Brep, EdgeId, FaceId};

/// The reason the functions give until the walker is built.
const NOT_BUILT: &str = "border walker: not built";

/// What a face's boundary is to a rolling ball's foot that reaches it, at one place on the
/// edge. Typed from the body, at the place, never from a whole-edge sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Border {
    /// The edge is a seam of the face's own closed surface: the face is on both sides. Not a
    /// boundary of the support. Crossing it is never an event.
    Seam {
        /// The seam edge.
        edge: EdgeId,
    },
    /// The face beyond continues this one G1 at this place (within the body's tangency
    /// tolerance). `same_surface` is true when `query::faces_continue` proves both
    /// faces lie on one surface with the same outward side: then the border has no geometric
    /// content at all (a split), and the canonical plan drops it.
    Smooth {
        /// The edge between the faces.
        edge: EdgeId,
        /// The face beyond the edge.
        beyond: FaceId,
        /// Both faces lie on one surface with the same outward side.
        same_surface: bool,
    },
    /// A sharp edge the material falls away from at this place (a rim, a cliff).
    Convex {
        /// The sharp edge.
        edge: EdgeId,
        /// The face beyond the edge.
        beyond: FaceId,
    },
    /// A sharp edge a wall rises from at this place.
    Concave {
        /// The sharp edge.
        edge: EdgeId,
        /// The face beyond the edge (the wall).
        beyond: FaceId,
    },
    /// A lamina edge: nothing beyond (an open sheet's boundary).
    Open {
        /// The lamina edge.
        edge: EdgeId,
    },
}

impl Border {
    /// The edge of the border.
    #[must_use]
    pub const fn edge(self) -> EdgeId {
        match self {
            Self::Seam { edge }
            | Self::Smooth { edge, .. }
            | Self::Convex { edge, .. }
            | Self::Concave { edge, .. }
            | Self::Open { edge } => edge,
        }
    }

    /// The face beyond, where there is one. `Seam` and `Open` give `None`.
    #[must_use]
    pub const fn beyond(self) -> Option<FaceId> {
        match self {
            Self::Smooth { beyond, .. }
            | Self::Convex { beyond, .. }
            | Self::Concave { beyond, .. } => Some(beyond),
            Self::Seam { .. } | Self::Open { .. } => None,
        }
    }

    /// True for `Seam` and for `Smooth { same_surface: true, .. }`: a representation border.
    #[must_use]
    pub const fn is_representation_only(self) -> bool {
        matches!(
            self,
            Self::Seam { .. }
                | Self::Smooth {
                    same_surface: true,
                    ..
                }
        )
    }
}

/// Where a curve on a face first reaches that face's trimmed boundary.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossing {
    /// The border reached, typed at the crossing.
    pub border: Border,
    /// The crossing point.
    pub at: Point3,
    /// The curve's parameter there.
    pub curve_t: f64,
    /// The edge's parameter there.
    pub edge_t: f64,
    /// A bound on the distance between the true crossing and `at` (`0.0` in closed form).
    pub bound: f64,
}

/// The border `edge` is to `face` at the edge's parameter `edge_t`.
///
/// `b` is `&mut` only because the tangency and seam queries it calls
/// (`topology::edge::is_tangent_edge`, `topology::edge::is_seam`) make UV trim curves on
/// demand. It changes no topology and no geometry.
///
/// # Errors
/// `edge` does not bound `face`; a query fails. Until the walker is built, always
/// [`SolidError::InvalidInput`].
pub fn border_at(
    _k: &Kernel,
    _b: &mut Brep,
    _face: FaceId,
    _edge: EdgeId,
    _edge_t: f64,
) -> Result<Border> {
    Err(SolidError::invalid_input(
        "query::border::border_at",
        NOT_BUILT,
    ))
}

/// The first place `rail`, a 3D curve lying on `face`'s surface, leaves the trimmed face as
/// its parameter grows from `range[0]` to `range[1]`: solved on the face as it is, with no
/// surface extension. `Ok(None)`: it stays inside over the whole range. A `Seam` is passed
/// through and never returned.
///
/// # Errors
/// `rail` does not start inside `face` (within the body's tolerance); a root is not
/// isolated. Until the walker is built, always [`SolidError::InvalidInput`].
pub fn first_crossing(
    _k: &Kernel,
    _b: &mut Brep,
    _face: FaceId,
    _rail: &Curve,
    _range: [f64; 2],
) -> Result<Option<Crossing>> {
    Err(SolidError::invalid_input(
        "query::border::first_crossing",
        NOT_BUILT,
    ))
}

/// Every border of `face` (all loops), each edge once, in loop order. Seams included.
///
/// # Errors
/// Topology lookups. Until the walker is built, always [`SolidError::InvalidInput`].
pub fn borders_of(_b: &Brep, _face: FaceId) -> Result<Vec<EdgeId>> {
    Err(SolidError::invalid_input(
        "query::border::borders_of",
        NOT_BUILT,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(i: u32) -> EdgeId {
        EdgeId::from_index(i)
    }

    fn f(i: u32) -> FaceId {
        FaceId::from_index(i)
    }

    /// Each variant's edge and face beyond, and which are representation borders.
    #[test]
    fn a_border_names_its_edge_and_face_beyond() {
        let cases = [
            (Border::Seam { edge: e(1) }, None, true),
            (
                Border::Smooth {
                    edge: e(1),
                    beyond: f(2),
                    same_surface: true,
                },
                Some(f(2)),
                true,
            ),
            (
                Border::Smooth {
                    edge: e(1),
                    beyond: f(2),
                    same_surface: false,
                },
                Some(f(2)),
                false,
            ),
            (
                Border::Convex {
                    edge: e(1),
                    beyond: f(2),
                },
                Some(f(2)),
                false,
            ),
            (
                Border::Concave {
                    edge: e(1),
                    beyond: f(2),
                },
                Some(f(2)),
                false,
            ),
            (Border::Open { edge: e(1) }, None, false),
        ];
        for (border, beyond, representation) in cases {
            assert_eq!(border.edge(), e(1), "{border:?}");
            assert_eq!(border.beyond(), beyond, "{border:?}");
            assert_eq!(
                border.is_representation_only(),
                representation,
                "{border:?}"
            );
        }
    }
}
