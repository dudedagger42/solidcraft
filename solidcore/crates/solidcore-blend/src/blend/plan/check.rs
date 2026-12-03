//! The plan's invariants as `BlendPlan::check`: invariants 1, 2 and 6, and the static half
//! of 4.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Deviations: not ported. [`BlendPlan::check`] finds no defect until BT-03 (invariants 1 and
//! 2) and BT-53 (invariant 6) build it; [`super::track::TrackBuilder::finish`] checks
//! invariant 2 on each track it finishes.

use super::blend_plan::BlendPlan;
use crate::error::blend::PlanDefect;
use crate::kernel::Kernel;
use crate::topology::Brep;

impl BlendPlan {
    /// Invariants 1, 2 and 6, and the static half of 4. The first defect found, in track
    /// order.
    ///
    /// # Errors
    /// The first [`PlanDefect`] found. Until BT-03 builds it, none.
    pub fn check(&self, _k: &Kernel, _b: &mut Brep) -> core::result::Result<(), PlanDefect> {
        Ok(())
    }
}
