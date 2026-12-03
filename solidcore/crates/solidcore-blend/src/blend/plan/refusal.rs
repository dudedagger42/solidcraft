//! The refusal a plan's first refusing event stands for, as the kernel's existing error, so
//! no error type changes for callers.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Deviations: not ported. [`refusal`] gives `None` until its piece builds it.

use super::blend_plan::BlendPlan;
use crate::SolidError;

/// The refusal the plan's first refusing event stands for: `SolidError::FilletRefused` with
/// the event's reason and `first_size` (less the open-bound margin of `generic-blend.md`
/// §3.5), the entity the event's border or vertex names, and the event's point as the site.
/// `None` when the plan builds. Until its piece builds it, always `None`.
#[must_use]
pub fn refusal(_plan: &BlendPlan, _operation: &'static str) -> Option<SolidError> {
    None
}
