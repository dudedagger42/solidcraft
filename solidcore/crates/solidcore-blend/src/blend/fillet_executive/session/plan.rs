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
//! a `VertexRegion` for any other, `Closes` at the start of a closed chain. An event that
//! already names the vertex there (or a `Closes`) is left as it is; a vertex where the trace
//! recorded a representation `Switch` carries none (the track runs through it); a corner with
//! no blend class is a `NotRecorded` defect. An open chain's end event lies at the `t` where
//! its pieces end (a corner sets them back from its vertex), its point the vertex's. BT-16,
//! BT-17 and BT-20 delete this fallback when they record these events. A chain's size and
//! section are its first solver's; a radius law's index is that solver's.

use std::cell::{Cell, RefCell};

use super::{FilletSession, SessionObjects, SolverObject};
use crate::blend::fillet_corner::p1::test_g1_continuity;
use crate::blend::fillet_solver::p1::FilletSurfaceGenerator;
use crate::blend::plan::blend_plan::{
    BlendPlan, PlanInput, PlanStage, Policy, SectionKind, SizeLaw,
};
use crate::blend::plan::canonical::CanonicalPlan;
use crate::blend::plan::event::{
    CornerClass, EventKind, EventSource, Footprint, Place, RegionArm, Resolution, SwitchChoice,
};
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
    /// Bumped at each clear or take: a session's slot of an earlier generation is gone.
    static GENERATION: Cell<u64> = const { Cell::new(0) };
    static RECORDED: RefCell<Vec<Option<RecordedPlan>>> = const { RefCell::new(Vec::new()) };
}

/// From now on, on this thread, each session's last plan (of its classification, or of its
/// failure) is kept for [`take_recorded_plans`], with its canonical form, until
/// [`stop_recording_blend_plans`]; the plans kept so far are dropped. A caller that runs a
/// kernel call turns it on at the call's start and off at its end.
pub fn record_blend_plans() {
    RECORDING.with(|r| r.set(true));
    GENERATION.with(|g| g.set(g.get().wrapping_add(1)));
    RECORDED.with(|r| r.borrow_mut().clear());
}

/// Stops keeping plans on this thread; those kept so far stay for [`take_recorded_plans`].
pub fn stop_recording_blend_plans() {
    RECORDING.with(|r| r.set(false));
}

/// The plans kept since [`record_blend_plans`] or the last take, one per session, in the
/// order the sessions first recorded.
#[must_use]
pub fn take_recorded_plans() -> Vec<RecordedPlan> {
    GENERATION.with(|g| g.set(g.get().wrapping_add(1)));
    RECORDED
        .with(|r| core::mem::take(&mut *r.borrow_mut()))
        .into_iter()
        .flatten()
        .collect()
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
                active: &self.plan_solvers,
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
            if let Err(e) = self.seed_vertex_events(&mut out, id, tol, &mut defects) {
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
        if RECORDING.with(Cell::get) && stage != PlanStage::Traced {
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
        let generation = GENERATION.with(Cell::get);
        RECORDED.with(|r| {
            let mut kept = r.borrow_mut();
            let slot = self
                .plan_slot
                .filter(|&(g, _)| g == generation)
                .and_then(|(_, i)| kept.get_mut(i));
            if let Some(old) = slot {
                *old = Some(recorded);
            } else {
                self.plan_slot = Some((generation, kept.len()));
                kept.push(Some(recorded));
            }
        });
    }

    /// Drops this session's plan, and its kept one: a call starts (`creation_smooth`).
    pub(super) fn forget_plan(&mut self) {
        self.plan = None;
        let generation = GENERATION.with(Cell::get);
        if let Some((_, i)) = self.plan_slot.filter(|&(g, _)| g == generation) {
            RECORDED.with(|r| {
                if let Some(old) = r.borrow_mut().get_mut(i) {
                    *old = None;
                }
            });
        }
    }

    /// The blended edges, each once, in the order of the solvers (the caller's order): each
    /// solver's first edge use's edge, with the solver.
    fn picked_solvers(&self) -> Result<Vec<(EdgeId, &SolverObject, usize)>> {
        let mut picks: Vec<(EdgeId, &SolverObject, usize)> = Vec::new();
        for (index, solver) in self.solvers.iter().enumerate() {
            let Some(solver) = solver else { continue };
            if !active(&self.plan_solvers, index) {
                continue;
            }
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
                let mut end = e0;
                while !closed {
                    let Some((i, e, reversed, next)) =
                        next_in_chain(k, b, &picks, &used, end, at, forward, ang_tol_deg)?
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
                    end = e;
                    if forward && at == s0 {
                        // back at the first edge's start: closed only where it continues G1
                        closed = test_g1_continuity(k, b, s0, Some(e), Some(e0), ang_tol_deg)?.0;
                        break;
                    }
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

    /// Gives each end and inner vertex of `out`'s chain that no event names yet the event the
    /// session's corner there stands for (see the module's deviations); a corner with no blend
    /// class is a defect, not an event.
    fn seed_vertex_events(
        &self,
        out: &mut TrackBuilder,
        id: TrackId,
        tol: f64,
        defects: &mut Vec<PlanDefect>,
    ) -> Result<()> {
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
        let has_closes = out
            .events()
            .iter()
            .any(|e| matches!(e.kind, EventKind::Closes));
        if chain.closed && !has_closes {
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
            // an event naming the vertex there (an open chain may start and end at one vertex)
            let named = out.events().iter().any(|e| {
                let names = match e.kind {
                    EventKind::End { vertex, .. } => vertex == Some(v),
                    EventKind::VertexRegion { vertex, .. } => vertex == v,
                    _ => false,
                };
                names && (e.at.t - t).abs() <= tol
            });
            // a vertex where the only other edges split a surface carries no event: the track
            // runs through it (design §2.4)
            let runs_through = out.events().iter().any(|e| {
                matches!(&e.kind, EventKind::Switch { border, .. } if border.is_representation_only())
                    && (e.at.t - t).abs() <= tol
            });
            if named || runs_through {
                continue;
            }
            let Some(made) = self.corners.iter().find(|c| c.vertex == Some(v)) else {
                continue;
            };
            // the tag's class: a Chamfer's kind and a Setback's fill are the vertex region
            // producer's to read from the corner
            let class = made.blend.and_then(|tag| {
                CornerClass::from_tag(
                    tag,
                    made.solver_eus.as_ref().map_or(0, Vec::len),
                    made.all_eus.as_ref().map_or(0, Vec::len),
                )
            });
            let Some(class) = class else {
                defects.push(PlanDefect::NotRecorded {
                    producer: "record_plan",
                    why: "a corner of the chain has no blend class to name its event".into(),
                });
                continue;
            };
            let kind = if let CornerClass::End(end) = class {
                EventKind::End {
                    end,
                    vertex: Some(v),
                    on: Vec::new(),
                    across: Vec::new(),
                }
            } else {
                EventKind::VertexRegion {
                    vertex: v,
                    class,
                    tracks: tracks
                        .into_iter()
                        .map(|(track, end)| RegionArm {
                            track,
                            end,
                            handover: t,
                        })
                        .collect(),
                    footprint: Footprint::default(),
                    faces: 1,
                    free_edges: 0,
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

/// Whether solver `index` is one the executive builds from (`active` empty: every one).
fn active(active: &[crate::blend::fillet_geom::p1::FilletSolverId], index: usize) -> bool {
    active.is_empty()
        || active
            .iter()
            .any(|id| usize::try_from(id.0).ok() == Some(index))
}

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
    crate::blend::plan::produce::trace::edge_arc(k, b, e, &edge::interval(b, e)?, b.tolerance())
}

/// The next unused pick at `at` that continues the chain's end edge `end` G1, with whether the chain runs
/// against it and the vertex at its other end. `forward`: the chain runs on from `at`;
/// otherwise it runs into `at`.
#[expect(clippy::too_many_arguments, reason = "the walk's state")]
fn next_in_chain(
    k: &Kernel,
    b: &Brep,
    picks: &[(EdgeId, &SolverObject, usize)],
    used: &[bool],
    end: EdgeId,
    at: Option<VertexId>,
    forward: bool,
    ang_tol_deg: f64,
) -> Result<Option<NextEdge>> {
    let Some(v) = at else { return Ok(None) };
    for (i, ((e, ..), &u)) in picks.iter().zip(used).enumerate() {
        if u {
            continue;
        }
        let [s, z] = ends(b, *e)?;
        if s != Some(v) && z != Some(v) {
            continue;
        }
        if !test_g1_continuity(k, b, Some(v), Some(end), Some(*e), ang_tol_deg)?.0 {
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
