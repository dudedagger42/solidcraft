//! The canonical form of a plan, for split invariance: every representation-only border
//! removed, ids replaced by the surface's analytic class and a point.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Deviations: not ported. [`BlendPlan::canonical`] refuses until BT-03 builds it.

use super::blend_plan::BlendPlan;
use crate::kernel::Kernel;
use crate::topology::Brep;
use crate::{Result, SolidError};

/// A plan with every representation-only border removed: `Switch` events whose border
/// `is_representation_only()` are dropped and the pieces on either side merged; `across`
/// lists lose those borders; face, edge and vertex ids are replaced by the surface's
/// analytic class and a point. Two plans of congruent input have equal canonical forms.
#[derive(Debug, Clone, PartialEq)]
pub struct CanonicalPlan {
    /// One line per track, piece and event (filled by BT-03).
    lines: Vec<String>,
}

impl BlendPlan {
    /// The plan's canonical form.
    ///
    /// # Errors
    /// A query fails. Until BT-03 builds it, always [`SolidError::InvalidInput`].
    pub fn canonical(&self, _k: &Kernel, _b: &Brep) -> Result<CanonicalPlan> {
        Err(SolidError::invalid_input(
            "blend::plan::canonical",
            "canonical plan: not built",
        ))
    }
}

impl CanonicalPlan {
    /// Equal within `tol` on every `t`, point and size; equal exactly on every kind and
    /// count. Until BT-03 builds the form, equal exactly.
    #[must_use]
    pub fn agrees(&self, other: &Self, _tol: f64) -> bool {
        self == other
    }

    /// A stable text form, one line per track, piece and event, for test failure messages.
    #[must_use]
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
}
