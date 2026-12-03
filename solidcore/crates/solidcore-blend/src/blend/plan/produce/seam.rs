//! The seam producer: reports into a track what its mechanism did for a chain.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Reads `chain_seams.rs`, `seam_pieces.rs` and `FilletSolver::seam_domain`. Writes nothing but a
//! check: every seam a band crosses is a `Border::Seam` with no event; a seam that ends a piece is
//! `PlanDefect::SeamEndsPiece`.
//!
//! Deviations: not ported. Reports nothing until its piece fills it.

use crate::blend::plan::produce::{Claimed, ProduceCx};
use crate::blend::plan::track::{Chain, TrackBuilder};
use crate::Result;

/// The seam producer ([`crate::blend::plan::produce::ProduceFn`]). Until its piece
/// fills it, it claims nothing.
///
/// # Errors
/// None yet.
pub fn produce(
    _cx: &mut ProduceCx<'_>,
    _chain: &Chain,
    _out: &mut TrackBuilder,
) -> Result<Claimed> {
    Ok(Claimed::Nothing)
}
