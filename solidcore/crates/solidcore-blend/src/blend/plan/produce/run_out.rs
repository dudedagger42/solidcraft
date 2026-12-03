//! The run-out producer: reports into a track what its mechanism did for a chain.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Reads `run_out::plan`. Writes an `End` whose `on` lists the faces the run-out prism crosses.
//!
//! Deviations: not ported. Reports nothing until its piece fills it.

use crate::blend::plan::produce::{Claimed, ProduceCx};
use crate::blend::plan::track::{Chain, TrackBuilder};
use crate::Result;

/// The run-out producer ([`crate::blend::plan::produce::ProduceFn`]). Until its piece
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
