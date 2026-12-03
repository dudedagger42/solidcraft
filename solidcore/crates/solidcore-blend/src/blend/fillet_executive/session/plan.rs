//! The blend plan of a fillet session (`crate::blend::plan`): recorded at the stages of
//! `create_fillet_brep`, read and taken by the session's caller.
//!
//! Upstream: none (solidcore's; the blend track, BT-01 and BT-03).
//!
//! | Rust                               | Upstream |
//! |------------------------------------|----------|
//! | [`FilletSession::plan`]            | none     |
//! | [`FilletSession::take_plan`]       | none     |
//! | `SessionObjects::record_plan`      | none     |
//! | [`record_blend_plans`]             | none     |
//! | [`take_recorded_plans`]            | none     |
//!
//! Recording builds the chains of the blended edges, runs every producer over each chain,
//! finishes each track and checks the plan. While the plan is an observation (until BT-37),
//! recording never fails: what it could not record is a [`PlanDefect`] on the plan, and the
//! blend's result is unchanged. At [`PlanStage::Failed`] it never fails, in every step of the
//! rebuild. A plan from an earlier call is dropped when a call starts
//! (`creation_smooth`, the first step of `create_fillet_brep`), so a refusal before the trace
//! leaves none.
//!
//! Deviations: not ported. Until the end, vertex region and closure producers record them
//! (BT-16, BT-17, BT-20), the recorder gives a chain's ends and inner vertices that no producer
//! gave an event the event the session's corner there stands for: an `End` for an End corner,
//! a `VertexRegion` for any other, `Closes` at the start of a closed chain. An open chain's end
//! event lies where its pieces end (a corner sets them back from its vertex), at the vertex's
//! point. A chain's size and
//! section are its first solver's; a radius law's index is that solver's.

use std::cell::{Cell, RefCell};

use super::{FilletSession, SessionObjects, SolverObject};
use crate::blend::fillet_corner::p1::test_g1_continuity;
use crate::blend::fillet_solver::p1::FilletSurfaceGenerator;
use crate::blend::plan::blend_plan::{
    BlendPlan, PlanInput, PlanStage, Policy, SectionKind, SizeLaw,
};
use crate::blend::plan::canonical::CanonicalPlan;
use crate::blend::plan::event::{EventKind, EventSource, Place, Resolution, SwitchChoice};
use crate::blend::plan::produce::{ProduceCx, PRODUCERS};
use crate::blend::plan::track::{Chain, ChainEdge, TrackBuilder, TrackId};
use crate::error::blend::PlanDefect;
use crate::error::Result;
use crate::kernel::Kernel;
use crate::surface::procedural_blend::chamfer::ChamferSize;
use crate::topology::{edge, edgeuse, Brep, EdgeId, VertexId};

/// A plan a session recorded while [`record_blend_plans`] was on: the plan of the session's
/// last record, and its canonical form on the body as it was then.
#[derive(Debug, Clone)]
pub struct RecordedPlan {
    /// The plan.
    pub plan: BlendPlan,
    /// Its canonical form, or why it could not be made.
    pub canonical: core::result::Result<CanonicalPlan, String>,
}

thread_local! {
    static RECORDING: Cell<bool> = const { Cell::new(false) };
    static RECORDED: RefCell<Vec<RecordedPlan>> = const { RefCell::new(Vec::new()) };
}

/// From now on, on this thread, each session's last plan is kept for
/// [`take_recorded_plans`], with its canonical form; the plans kept so far are dropped. A
/// caller that runs one blend call per kernel call turns it on at each call's start.
pub fn record_blend_plans() {
    RECORDING.with(|r| r.set(true));
    RECORDED.with(|r| r.borrow_mut().clear());
}

/// The plans kept since [`record_blend_plans`] or the last take, one per session, in the
/// order the sessions first recorded.
#[must_use]
pub fn take_recorded_plans() -> Vec<RecordedPlan> {
    RECORDED.with(|r| core::mem::take(&mut *r.borrow_mut()))
}

impl FilletSession<'_> {
    /// The plan recorded by the last `create_fillet_brep` on this session (`do_fillet` and
    /// `do_filleting` run it), after its trace and its classification, and after a failure
    /// inside its build too (`PlanStage::Failed`). A refusal before the trace records
    /// nothing, and leaves no plan of an earlier call.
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
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the contract's signature (blend track design §2.9): recording fails from BT-37 on"
    )]
    pub(super) fn record_plan(&mut self, k: &Kernel, stage: PlanStage) -> Result<()> {
        let mut defects = Vec::new();
        let picks = self.picked_edges().unwrap_or_else(|e| {
            not_recorded(&mut defects, "record_plan", &e);
            Vec::new()
        });
        let input = PlanInput {
            picks,
            policy: self.policy(),
        };
        let tol = self.target.tolerance();
        let chains = self.chains(k).unwrap_or_else(|e| {
            not_recorded(&mut defects, "chains", &e);
            Vec::new()
        });
        let mut tracks = Vec::new();
        for (i, (chain, size, section)) in chains.into_iter().enumerate() {
            let id = TrackId(u32::try_from(i).unwrap_or(u32::MAX));
            let mut out = TrackBuilder::new(id, chain.clone(), size, section);
            let mut cx = ProduceCx {
                k,
                target: &mut *self.target,
                pseudo: &self.pseudo,
                solvers: &self.solvers,
                corners: &self.corners,
                input: &input,
                stage,
                tol,
            };
            for (name, produce) in PRODUCERS {
                if let Err(e) = produce(&mut cx, &chain, &mut out) {
                    not_recorded(&mut defects, name, &e);
                }
            }
            if let Err(e) = self.seed_vertex_events(&mut out, id, tol) {
                not_recorded(&mut defects, "record_plan", &e);
            }
            match out.finish() {
                Ok(track) => tracks.push(track),
                Err(defect) => defects.push(defect),
            }
        }
        let mut plan = BlendPlan {
            input,
            tracks,
            arrangement: None,
            stages: Vec::new(),
            stage,
            defects,
        };
        if let Err(defect) = plan.check(k, self.target) {
            plan.defects.push(defect);
        }
        if RECORDING.with(Cell::get) {
            self.keep_recorded(k, &plan);
        }
        self.plan = Some(plan);
        Ok(())
    }

    /// Keeps `plan` as this session's recorded plan (replacing its earlier one).
    fn keep_recorded(&mut self, k: &Kernel, plan: &BlendPlan) {
        let recorded = RecordedPlan {
            plan: plan.clone(),
            canonical: plan.canonical(k, self.target).map_err(|e| e.to_string()),
        };
        RECORDED.with(|r| {
            let mut kept = r.borrow_mut();
            if let Some(old) = self.plan_slot.and_then(|slot| kept.get_mut(slot)) {
                *old = recorded;
            } else {
                self.plan_slot = Some(kept.len());
                kept.push(recorded);
            }
        });
    }

    /// The blended edges, each once, in the order of the solvers (the caller's order): each
    /// solver's first edge use's edge, with the solver.
    fn picked_solvers(&self) -> Result<Vec<(EdgeId, &SolverObject, usize)>> {
        let mut picks: Vec<(EdgeId, &SolverObject, usize)> = Vec::new();
        for (index, solver) in self.solvers.iter().enumerate() {
            let Some(solver) = solver else { continue };
            let Some(eu) = solver.base().edgeuse(0)? else {
                continue;
            };
            let Some(e) = edgeuse::p1::edge(self.target, eu)? else {
                continue;
            };
            if !picks.iter().any(|(p, ..)| *p == e) {
                picks.push((e, solver, index));
            }
        }
        Ok(picks)
    }

    /// The blended edges, each once, in the order of the solvers.
    fn picked_edges(&self) -> Result<Vec<EdgeId>> {
        Ok(self
            .picked_solvers()?
            .into_iter()
            .map(|(e, ..)| e)
            .collect())
    }

    /// The chains of the blended edges (design §2.4): maximal runs joined at vertices where
    /// they continue each other G1 (`test_g1_continuity`, the solvers' angular tolerance), in
    /// the order of each chain's first pick, each with its first solver's size and section.
    fn chains(&self, k: &Kernel) -> Result<Vec<(Chain, SizeLaw, SectionKind)>> {
        let picks = self.picked_solvers()?;
        let b: &Brep = self.target;
        let ang_tol_deg = picks
            .first()
            .map_or(0.0, |(_, s, _)| s.base().ang_tol_rad.to_degrees());
        let mut used = vec![false; picks.len()];
        let mut chains = Vec::new();
        for first in 0..picks.len() {
            if used.get(first).copied().unwrap_or(true) {
                continue;
            }
            if let Some(u) = used.get_mut(first) {
                *u = true;
            }
            let Some(&(e0, solver, index)) = picks.get(first) else {
                continue;
            };
            let [s0, z0] = ends(b, e0)?;
            // walk on from the first edge's end, then back from its start
            let mut run = vec![(e0, false)];
            let mut closed = s0 == z0;
            for forward in [true, false] {
                let mut at = if forward { z0 } else { s0 };
                while !closed {
                    let Some((i, e, reversed, next)) =
                        next_in_chain(k, b, &picks, &used, at, forward, ang_tol_deg)?
                    else {
                        break;
                    };
                    if let Some(u) = used.get_mut(i) {
                        *u = true;
                    }
                    if forward {
                        run.push((e, reversed));
                    } else {
                        run.insert(0, (e, reversed));
                    }
                    at = next;
                    closed = forward && at == s0;
                }
            }
            if closed && run.len() > 1 {
                // a closed chain starts at its lowest vertex (design §2.4)
                let starts: Vec<Option<VertexId>> = run
                    .iter()
                    .map(|&(e, reversed)| ends(b, e).map(|[s, z]| if reversed { z } else { s }))
                    .collect::<Result<_>>()?;
                if let Some(lowest) =
                    (0..starts.len()).min_by_key(|&i| starts.get(i).copied().flatten())
                {
                    run.rotate_left(lowest);
                }
            }
            let mut edges = Vec::with_capacity(run.len());
            let mut t = 0.0;
            for (e, reversed) in run {
                let length = edge_length(k, b, e)?;
                edges.push(ChainEdge {
                    edge: e,
                    reversed,
                    t0: t,
                    t1: t + length,
                });
                t += length;
            }
            let (size, section) = law_of(solver, index);
            chains.push((Chain { edges, closed }, size, section));
        }
        Ok(chains)
    }

    /// Gives each end and inner vertex of `out`'s chain that no producer gave an event the
    /// event the session's corner there stands for (see the module's deviations).
    fn seed_vertex_events(&self, out: &mut TrackBuilder, id: TrackId, tol: f64) -> Result<()> {
        let chain = out.chain().clone();
        let b: &Brep = self.target;
        // an open chain's ends lie where its pieces end (a corner sets them back from the
        // vertex)
        let spines = out.spines();
        let first = spines.iter().map(|s| s.t0).reduce(f64::min);
        let last_t = spines.iter().map(|s| s.t1).reduce(f64::max);
        let mut places: Vec<VertexPlace> = Vec::new();
        for (i, ce) in chain.edges.iter().enumerate() {
            let [s, z] = ends(b, ce.edge)?;
            let (from, to) = if ce.reversed { (z, s) } else { (s, z) };
            if i == 0 && !chain.closed {
                places.push((first.unwrap_or(ce.t0), from, vec![(id, 0)]));
            }
            let last = i + 1 == chain.edges.len();
            if !last {
                places.push((ce.t1, to, vec![(id, 0), (id, 1)]));
            } else if !chain.closed {
                places.push((last_t.unwrap_or(ce.t1), to, vec![(id, 1)]));
            }
        }
        if chain.closed && !out.has_event_at(0.0, tol) {
            let start = chain
                .edges
                .first()
                .map(|ce| ends(b, ce.edge).map(|[s, z]| if ce.reversed { z } else { s }))
                .transpose()?;
            if let Some(v) = start.flatten() {
                out.event(
                    Place {
                        t: 0.0,
                        point: b.vertex(v)?.point,
                    },
                    EventKind::Closes,
                    EventSource::Topology,
                    0.0,
                    Resolution::Continues,
                    tol,
                );
            }
        }
        for (t, v, tracks) in places {
            let Some(v) = v else { continue };
            if out.has_event_at(t, tol) {
                continue;
            }
            let Some(corner) = self
                .corners
                .iter()
                .find(|c| c.vertex == Some(v))
                .map(|c| c.blend.unwrap_or_default())
            else {
                continue;
            };
            let kind = if corner.is_end() {
                EventKind::End {
                    end: corner.end,
                    vertex: Some(v),
                    on: Vec::new(),
                    across: Vec::new(),
                }
            } else {
                EventKind::VertexRegion {
                    vertex: v,
                    corner,
                    tracks,
                }
            };
            out.event(
                Place {
                    t,
                    point: b.vertex(v)?.point,
                },
                kind,
                EventSource::Topology,
                0.0,
                Resolution::Continues,
                tol,
            );
        }
        Ok(())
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

/// A vertex of a chain, at its `t`, with the tracks that arrive there and by which end.
type VertexPlace = (f64, Option<VertexId>, Vec<(TrackId, u8)>);

/// The next pick of a chain: its index among the picks, its edge, whether the chain runs
/// against it, and the vertex at its far end.
type NextEdge = (usize, EdgeId, bool, Option<VertexId>);

/// What a producer or the recorder could not record, as a defect of the plan.
fn not_recorded(defects: &mut Vec<PlanDefect>, producer: &'static str, e: &crate::SolidError) {
    defects.push(PlanDefect::NotRecorded {
        producer,
        why: e.to_string(),
    });
}

/// The start and end vertices of `e`.
fn ends(b: &Brep, e: EdgeId) -> Result<[Option<VertexId>; 2]> {
    Ok([edge::start_vertex(b, e)?, edge::end_vertex(b, e)?])
}

/// The length of `e`'s curve over its interval.
fn edge_length(k: &Kernel, b: &Brep, e: EdgeId) -> Result<f64> {
    let curve = edge::curve(b, e)?.ok_or_else(|| {
        crate::SolidError::invalid_input("blend::plan::record", "a picked edge has no curve")
    })?;
    curve.length(k, &edge::interval(b, e)?, b.tolerance())
}

/// The next unused pick at `at` that continues the chain G1, with whether the chain runs
/// against it and the vertex at its other end. `forward`: the chain runs on from `at`;
/// otherwise it runs into `at`.
fn next_in_chain(
    k: &Kernel,
    b: &Brep,
    picks: &[(EdgeId, &SolverObject, usize)],
    used: &[bool],
    at: Option<VertexId>,
    forward: bool,
    ang_tol_deg: f64,
) -> Result<Option<NextEdge>> {
    let Some(v) = at else { return Ok(None) };
    let touching: Vec<EdgeId> = picks
        .iter()
        .zip(used)
        .filter(|(_, &u)| u)
        .map(|((e, ..), _)| *e)
        .collect();
    for (i, ((e, ..), &u)) in picks.iter().zip(used).enumerate() {
        if u {
            continue;
        }
        let [s, z] = ends(b, *e)?;
        if s != Some(v) && z != Some(v) {
            continue;
        }
        let mut g1 = false;
        for &done in &touching {
            let [ds, dz] = ends(b, done)?;
            if ds == Some(v) || dz == Some(v) {
                g1 |= test_g1_continuity(k, b, Some(v), Some(done), Some(*e), ang_tol_deg)?.0;
            }
        }
        if !g1 {
            continue;
        }
        // running on from `v`, the chain runs with the edge when the edge starts at `v`;
        // running into `v`, when it ends there
        let starts_here = s == Some(v);
        let reversed = if forward { !starts_here } else { starts_here };
        let other = if starts_here { z } else { s };
        return Ok(Some((i, *e, reversed, other)));
    }
    Ok(None)
}

/// The size and section a solver builds.
fn law_of(solver: &SolverObject, index: usize) -> (SizeLaw, SectionKind) {
    let base = solver.base();
    if let Some(chamfer) = &base.chamfer {
        let size = match chamfer.size {
            ChamferSize::Distances(d) => SizeLaw::Offsets(d),
            ChamferSize::DistanceAngle { distance, .. } => SizeLaw::Constant(distance),
            ChamferSize::Chord(c) => SizeLaw::Constant(c),
        };
        return (size, SectionKind::Chamfer);
    }
    let section = if matches!(base.fsg, Some(FilletSurfaceGenerator::GnSection(_))) {
        SectionKind::Curvature
    } else {
        SectionKind::Circle
    };
    match solver {
        SolverObject::ConstantRadius(s) => (SizeLaw::Constant(s.fillet_radii[0].abs()), section),
        SolverObject::SurfaceSurface(s) => {
            (SizeLaw::Constant(s.base.fillet_radii[0].abs()), section)
        }
        SolverObject::ConstantDistance(s) => (SizeLaw::Constant(s.distance), SectionKind::Chord),
        SolverObject::VariableRadius(_) => (SizeLaw::Law { index }, section),
    }
}
