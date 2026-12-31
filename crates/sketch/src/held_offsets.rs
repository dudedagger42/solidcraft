//! Offsets of free-form curves that can't be made from their curves any more (#45693): one of them
//! is no reason to lose the rest of its sketch. While a sketch holds such an offset, the offset's
//! curves stay where they were last made, and [`Sketch::failed_offsets`] says why.

use std::collections::{BTreeMap, BTreeSet};

use crate::Sketch;
use crate::model::SketchError;

/// Which offsets of a sketch may fail without failing it, and which did. Never saved, and two
/// sketches compare equal whatever it is: it says nothing about what is drawn.
#[derive(Clone, Debug, Default)]
pub struct HeldOffsets {
    /// Any of them may.
    any: bool,
    /// These may, each by its first curve's id.
    allowed: BTreeSet<String>,
    /// Those the last [`Sketch::refresh_offsets`] left as they were, with why.
    failed: BTreeMap<String, SketchError>,
    /// Those of `allowed` that must be made again by the end of the edit
    /// ([`Sketch::refresh_offsets_to_solve`]).
    owed: BTreeSet<String>,
}

impl PartialEq for HeldOffsets {
    fn eq(&self, _: &HeldOffsets) -> bool {
        true
    }
}

impl Sketch {
    /// From now on [`Sketch::refresh_offsets`] leaves a free-form offset it can't make as it is.
    pub fn hold_failing_offsets(&mut self) {
        self.held_offsets = HeldOffsets { any: true, ..HeldOffsets::default() };
    }

    /// From now on only the offsets that could not be made last time may fail: the end of
    /// [`Sketch::hold_failing_offsets`] for a sketch that is kept.
    pub fn hold_failed_offsets_only(&mut self) {
        let failed = std::mem::take(&mut self.held_offsets.failed);
        self.held_offsets = HeldOffsets { allowed: failed.keys().cloned().collect(), failed, ..HeldOffsets::default() };
    }

    /// From now on [`Sketch::refresh_offsets`] leaves those free-form offsets as they are that
    /// `other` holds, where it still can't make them. Any other one fails it.
    pub fn hold_offsets_failed_in(&mut self, other: &Sketch) {
        self.held_offsets = HeldOffsets { allowed: other.held_offsets.failed.keys().cloned().collect(), ..HeldOffsets::default() };
    }

    /// [`Sketch::refresh_offsets`] before an edit's solve, which brings the offsets' distances to the
    /// values they have now: an offset that fails here, at the distance it was stored with, may
    /// still be made after it. [`Sketch::check_owed_offsets`] says whether each one was.
    pub fn refresh_offsets_to_solve(&mut self) -> Result<(), SketchError> {
        let Err(error) = self.refresh_offsets() else { return Ok(()) };
        if !self.has_freeform_offsets() {
            return Err(error);
        }
        let mut trial = self.clone();
        trial.held_offsets.any = true;
        trial.refresh_offsets()?;
        let HeldOffsets { any, allowed, failed, owed } = &mut trial.held_offsets;
        *any = false;
        owed.extend(failed.keys().filter(|id| !allowed.contains(*id)).cloned());
        allowed.extend(owed.iter().cloned());
        *self = trial;
        Ok(())
    }

    /// Refuses a sketch with an offset that [`Sketch::refresh_offsets_to_solve`] put up with and
    /// that still can't be made.
    pub fn check_owed_offsets(&self) -> Result<(), SketchError> {
        let there = |id: &String| {
            self.freeform_offsets.iter().any(|o| o.output == *id) || self.freeform_chain_offsets.iter().any(|o| o.outputs.first() == Some(id))
        };
        let held = &self.held_offsets;
        match held.owed.iter().filter(|id| there(id)).find_map(|id| held.failed.get(id)) {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    /// Every offset must be made again: none may fail any more.
    pub fn hold_no_offsets(&mut self) {
        self.held_offsets = HeldOffsets::default();
    }

    /// The free-form offsets that could not be made and stayed as they were: the ids of each one's
    /// curves, with why.
    pub fn failed_offsets(&self) -> Vec<(Vec<String>, String)> {
        let curves = |first: &String| {
            let chain = self.freeform_chain_offsets.iter().find(|o| o.outputs.first() == Some(first));
            chain.map_or_else(|| vec![first.clone()], |o| o.outputs.clone())
        };
        self.held_offsets.failed.iter().map(|(first, why)| (curves(first), why.to_string())).collect()
    }

    /// Run `rebuild` for the offsets `ids` (each by its first curve's id), again without each one
    /// that fails and may. `rebuild` leaves out those it is given, changes nothing when it fails,
    /// and sets the id of the offset it is at.
    pub(crate) fn rebuild_holding(
        &mut self,
        ids: &[String],
        rebuild: impl Fn(&mut Sketch, &BTreeMap<String, SketchError>, &mut Option<String>) -> Result<(), SketchError>,
    ) -> Result<(), SketchError> {
        let mut held = BTreeMap::new();
        loop {
            let mut at = None;
            let Err(error) = rebuild(self, &held, &mut at) else { break };
            let may = |id: &String| (self.held_offsets.any || self.held_offsets.allowed.contains(id)) && !held.contains_key(id);
            let Some(id) = at.filter(may) else { return Err(error) };
            held.insert(id, error);
        }
        self.held_offsets.failed.retain(|id, _| !ids.contains(id));
        self.held_offsets.failed.extend(held);
        Ok(())
    }
}
