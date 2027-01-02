//! Which placement of a component a To / From Object pick lies on, and where the pins an extrude
//! keeps for its picks ([`crate::Extent::picked_placements`]) go when parts move (#45683).

use std::collections::BTreeSet;

use cad_values::Vec3;

use crate::{Document, IDENTITY, Mat, ModelBody, ModelState, PickedPlacement, apply_point, is_identity, mat_inverse, mat_mul};

/// Whether `body`, placed by `m`, has a face at `p`, as near as a To / From Object pick is named.
fn holds(body: &ModelBody, m: &Mat, p: Vec3) -> bool {
    let reach = (body.body.size() * 1e-3).max(1e-3);
    mat_inverse(m).is_some_and(|inverse| body.body.faces_within(apply_point(&inverse, p), reach).is_ok_and(|faces| !faces.is_empty()))
}

impl Document {
    /// Where the placement `path` of `component` stands in the world: its first one for an empty
    /// path, also while it is suppressed: it moves on with the parameter that places it. `None` for a
    /// placement the design no longer has: the first one is another part.
    pub fn picked_component_frame(&self, component: u64, path: &[u64]) -> Option<Mat> {
        if path.is_empty() {
            return Some(self.component_transform(component));
        }
        let (mut frame, mut at) = (IDENTITY, 0);
        for id in path {
            let o = self.occurrences.iter().find(|o| o.id == *id && o.parent == at)?;
            frame = mat_mul(&frame, &o.transform);
            at = o.component;
        }
        (at == component).then_some(frame)
    }

    /// The component and the placement of it whose body has a face at `p`, a point in the frame of
    /// component `own`: an empty path where that is a component's first placement (or `own`), which
    /// goes before any further one. `None` where no body of `st` has a face there.
    pub fn picked_placement_at(&self, st: &ModelState, own: u64, p: Vec3) -> Option<(u64, Vec<u64>)> {
        let frame = self.component_transform(own);
        let inverse = mat_inverse(&frame)?;
        let bodies: Vec<(u64, &ModelBody)> = self.model_body_components(st).into_iter().zip(st.bodies.iter()).collect();
        let first = bodies.iter().find(|(_, body)| holds(body, &crate::body_frame_in(self, own, &frame, &inverse, &[], body), p));
        if let Some((component, _)) = first {
            return Some((*component, Vec::new()));
        }
        self.placements_as_designed().into_iter().find_map(|(component, path, m)| {
            let placed = mat_mul(&inverse, &m);
            let there = |body: &ModelBody| {
                let at = self.model_body_offset(body).map_or(placed, |offset| mat_mul(&placed, offset));
                holds(body, &at, p)
            };
            (component != own && bodies.iter().any(|(c, body)| *c == component && there(body))).then_some((component, path))
        })
    }

    /// `pins` of a feature of component `own` after parts moved from where `before` has them: each
    /// goes with the placement it stands for, as far as that one moved against `own`. A pin stays
    /// where a joint holds either part: the joints put the parts where they belong after the move,
    /// and the body must not stretch by what they do (#16732), and where its placement is gone.
    /// `None` where none moved.
    pub fn carried_pins(&self, before: &Document, own: u64, pins: &[PickedPlacement]) -> Option<Vec<PickedPlacement>> {
        if pins.is_empty() {
            return None;
        }
        let relative = |doc: &Document, pin: &PickedPlacement| {
            let inverse = mat_inverse(&doc.component_transform(own))?;
            Some(mat_mul(&inverse, &doc.picked_component_frame(pin.component, &pin.path)?))
        };
        let jointed = self.jointed_occurrences();
        if self.hangs_on(&jointed, own, &[]) {
            return None;
        }
        let mut moved = false;
        let carried = pins
            .iter()
            .map(|pin| {
                let mut pin = pin.clone();
                if !self.hangs_on(&jointed, pin.component, &pin.path)
                    && let (Some(was), Some(now)) = (relative(before, &pin), relative(self, &pin))
                    && let Some(back) = mat_inverse(&was)
                    && let step = mat_mul(&now, &back)
                    && !is_identity(&step)
                {
                    pin.placement = mat_mul(&step, &pin.placement);
                    moved = true;
                }
                pin
            })
            .collect();
        moved.then_some(carried)
    }

    /// Every occurrence a joint or a rigid group holds.
    fn jointed_occurrences(&self) -> BTreeSet<u64> {
        let joints = self.assembly.joints.iter().flat_map(|j| j.a.occurrences().chain(j.b.occurrences()));
        joints.chain(self.assembly.rigid_groups.iter().flat_map(|g| g.members.iter().copied())).collect()
    }

    /// Whether the placement `path` of `component` (its first for an empty path), or a part it is
    /// in, is one of `occurrences`.
    fn hangs_on(&self, occurrences: &BTreeSet<u64>, component: u64, path: &[u64]) -> bool {
        if occurrences.is_empty() {
            return false;
        }
        if path.iter().any(|id| occurrences.contains(id)) {
            return true;
        }
        let mut at = component;
        for _ in 0..crate::MAX_PLACEMENT_DEPTH {
            let Some(o) = self.occurrence_of(at).filter(|_| path.is_empty()) else { return false };
            if occurrences.contains(&o.id) {
                return true;
            }
            at = o.parent;
        }
        false
    }
}
