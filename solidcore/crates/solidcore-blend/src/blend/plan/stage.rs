//! The build order: the tracks built and merged together in one session pass. Declared by
//! step 0; filled by BT-54.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Deviations: not ported.

use super::track::TrackId;

/// The tracks built and merged together in one session pass.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stage {
    /// The tracks of the stage.
    pub tracks: Vec<TrackId>,
}
