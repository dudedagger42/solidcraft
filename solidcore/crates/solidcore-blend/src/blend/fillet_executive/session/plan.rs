//! The blend plan of a fillet session (`crate::blend::plan`): recorded at the stages of
//! `create_fillet_brep`, read and taken by the session's caller.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! | Rust                               | Upstream |
//! |------------------------------------|----------|
//! | [`FilletSession::plan`]            | none     |
//! | [`FilletSession::take_plan`]       | none     |
//! | `SessionObjects::record_plan`      | none     |
//!
//! While the plan is an observation (until BT-37), recording never fails: what it could not
//! record is a [`PlanDefect`] on the plan, and the blend's result is unchanged. At
//! [`PlanStage::Failed`] it never fails, in every step of the rebuild.
//!
//! Deviations: not ported. Step 0 records the call's input and no tracks: BT-03 builds the
//! chains and runs the producers. The invariants are checked after every record, in every
//! build profile, while the plan is an observation: a defect is stored on the plan.

use super::{FilletSession, SessionObjects};
use crate::blend::plan::blend_plan::{BlendPlan, PlanInput, PlanStage, Policy};
use crate::blend::plan::event::SwitchChoice;
use crate::error::blend::PlanDefect;
use crate::error::Result;
use crate::kernel::Kernel;
use crate::topology::EdgeId;

impl FilletSession<'_> {
    /// The plan recorded by the last `create_fillet_brep` on this session (`do_fillet` and
    /// `do_filleting` run it), after its trace and its classification, and after a failure
    /// inside its build too (`PlanStage::Failed`). A refusal before the trace records
    /// nothing.
    #[must_use]
    pub fn plan(&self) -> Option<&BlendPlan> {
        self.objects.plan.as_ref()
    }

    /// Takes the plan out of the session.
    pub fn take_plan(&mut self) -> Option<BlendPlan> {
        self.objects.plan.take()
    }
}

impl SessionObjects<'_> {
    /// Runs every producer over every chain and stores the plan (`PlanStage` says when).
    /// Step 0 stores the call's input and no tracks.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the contract's signature (blend track design §2.9): recording fails from BT-37 on"
    )]
    pub(super) fn record_plan(&mut self, k: &Kernel, stage: PlanStage) -> Result<()> {
        let mut defects = Vec::new();
        let picks = self.picked_edges().unwrap_or_else(|e| {
            defects.push(PlanDefect::NotRecorded {
                producer: "record_plan",
                why: e.to_string(),
            });
            Vec::new()
        });
        let mut plan = BlendPlan {
            input: PlanInput {
                picks,
                policy: self.policy(),
            },
            tracks: Vec::new(),
            arrangement: None,
            stages: Vec::new(),
            stage,
            defects,
        };
        if let Err(defect) = plan.check(k, self.target) {
            plan.defects.push(defect);
        }
        self.plan = Some(plan);
        Ok(())
    }

    /// The blended edges, each once, in the order of the solvers (the caller's order): each
    /// solver's first edge use's edge.
    fn picked_edges(&self) -> Result<Vec<EdgeId>> {
        let mut picks = Vec::new();
        for solver in self.solvers.iter().flatten() {
            let Some(eu) = solver.base().edgeuse(0)? else {
                continue;
            };
            let Some(e) = crate::topology::edgeuse::p1::edge(self.target, eu)? else {
                continue;
            };
            if !picks.contains(&e) {
                picks.push(e);
            }
        }
        Ok(picks)
    }

    /// The border policy: today's behaviour, with the session's Turn and chamfer corner
    /// choices.
    fn policy(&self) -> Policy {
        Policy {
            smooth: SwitchChoice::Next,
            convex_blend_at_rim: SwitchChoice::Continue,
            concave_blend_at_rim: SwitchChoice::Pipe,
            wall: SwitchChoice::Continue,
            open: SwitchChoice::Stop,
            turn: self.turns,
            chamfer_corner: self.chamfer_corner.unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::blend_corner::{BlendChamferCorner, TurnChoice};
    use crate::math::Point3;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::{edge, Brep};

    /// The edge of `b` from `p` to `q`, either way round.
    fn edge_between(b: &Brep, p: Point3, q: Point3) -> EdgeId {
        let at = |v: Option<crate::topology::VertexId>| b.vertex(v.unwrap()).unwrap().point;
        b.edges()
            .ids()
            .find(|&e| {
                let ends = [
                    at(edge::start_vertex(b, e).unwrap()),
                    at(edge::end_vertex(b, e).unwrap()),
                ];
                (ends[0].distance(p) < 1e-9 && ends[1].distance(q) < 1e-9)
                    || (ends[0].distance(q) < 1e-9 && ends[1].distance(p) < 1e-9)
            })
            .unwrap()
    }

    /// A round on the top front edge of a box records the plan: `do_fillet` builds as
    /// before, and the session holds the plan of its last stage, with the pick, today's
    /// policy, no tracks yet and no defect. Taking it leaves none.
    #[test]
    fn a_round_records_an_empty_plan_of_its_pick() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 40.0, 30.0, 20.0).unwrap();
        let e = edge_between(
            &b,
            Point3::new(0.0, 0.0, 20.0),
            Point3::new(40.0, 0.0, 20.0),
        );
        let mut s = FilletSession::new(&mut k, &mut b).unwrap();
        assert!(s.plan().is_none());
        s.prepare_constant_radius_edges(&mut k, &[e], 4.0, 1, 1, 1.0)
            .unwrap();
        s.do_fillet(&mut k).unwrap();
        let plan = s.plan().unwrap();
        assert_eq!(plan.stage, PlanStage::Classified);
        assert_eq!(plan.input.picks, [e]);
        assert_eq!(plan.input.policy.smooth, SwitchChoice::Next);
        assert_eq!(
            plan.input.policy.convex_blend_at_rim,
            SwitchChoice::Continue
        );
        assert_eq!(plan.input.policy.concave_blend_at_rim, SwitchChoice::Pipe);
        assert_eq!(plan.input.policy.wall, SwitchChoice::Continue);
        assert_eq!(plan.input.policy.open, SwitchChoice::Stop);
        assert_eq!(plan.input.policy.turn, TurnChoice::Mitre);
        assert_eq!(plan.input.policy.chamfer_corner, BlendChamferCorner::Mitre);
        assert!(plan.tracks.is_empty());
        assert!(plan.arrangement.is_none());
        assert!(plan.stages.is_empty());
        assert!(plan.defects.is_empty(), "{:?}", plan.defects);
        assert!(s.take_plan().is_some());
        assert!(s.plan().is_none());
    }
}
