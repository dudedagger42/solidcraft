//! The meet producer: reports into a track what its mechanism did for a chain.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Reads `session/touching_rails.rs`, `bands_crossing_past_ends`, `bands_meeting_at_free_ends` and
//! `run_ons_along_rails`. Writes `EventKind::Meet`.
//!
//! Deviations: not ported. Reports nothing until its piece fills it.

use crate::blend::plan::produce::{Claimed, ProduceCx};
use crate::blend::plan::track::{Chain, TrackBuilder};
use crate::Result;

/// The meet producer ([`crate::blend::plan::produce::ProduceFn`]). Until its piece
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
