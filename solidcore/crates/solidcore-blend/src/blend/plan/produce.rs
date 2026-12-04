//! The producers: every old support mechanism reports what it did through one function, in
//! its own file, into the track of a chain; and the registry the recorder runs them from.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! A producer reads; it decides nothing and builds nothing. While shadow (BT-10 to BT-20) the
//! old mechanism still runs where it always ran and the producer reports what it left behind;
//! once real (BT-39 to BT-44, BT-56) the track driver ([`super::build`]) decides and the
//! producer file is deleted (BT-58).
//!
//! Deviations: not ported. Every producer reports nothing until its piece fills it.

pub mod carried_face;
pub mod crease;
pub mod edge_pipe;
pub mod end;
pub mod fold_collapse;
pub mod meet;
pub mod rollover_partway;
pub mod rollover_whole;
pub mod run_out;
pub mod seam;
pub mod trace;
pub mod vertex_region;

use super::blend_plan::{PlanInput, PlanStage};
use super::track::{Chain, TrackBuilder};
use crate::blend::fillet_corner::p3::FilletCorner;
use crate::blend::fillet_executive::session::SolverObject;
use crate::blend::fillet_geom::p1::{FilletBrep, FilletSolverId};
use crate::kernel::Kernel;
use crate::topology::Brep;
use crate::Result;

/// What a producer reads: the live session, after the pipeline stage `stage`.
pub struct ProduceCx<'a> {
    /// The kernel.
    pub k: &'a Kernel,
    /// The body being blended. `&mut` for the border queries only (`query::border`): a
    /// producer edits nothing.
    pub target: &'a mut Brep,
    /// The session's pseudo B-rep: rails, cross-sections, fillet vertices, typed by
    /// `FilletEdgeType`.
    pub pseudo: &'a FilletBrep,
    /// The session's solvers, indexed by `FilletSolverId.0`.
    pub solvers: &'a [Option<SolverObject>],
    /// The solvers the executive builds from, once it has joined smooth sequences (BT-03):
    /// a producer reads these and no other. Empty: every live solver.
    pub active: &'a [FilletSolverId],
    /// The session's corners, indexed by `FilletCornerId.0`.
    pub corners: &'a [FilletCorner],
    /// What the call asked for.
    pub input: &'a PlanInput,
    /// The pipeline stage the session is past.
    pub stage: PlanStage,
    /// The body's intersection tolerance, for `TrackBuilder`'s `tol` arguments.
    pub tol: f64,
}

/// Whether the mechanism acted on the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claimed {
    /// It did not act on the chain.
    Nothing,
    /// It acted, and recorded what it did.
    Recorded,
}

/// A producer: reports into `out` the pieces, switches and events its mechanism made for
/// `chain`. It reads; it decides nothing and builds nothing.
pub type ProduceFn = fn(&mut ProduceCx<'_>, &Chain, &mut TrackBuilder) -> Result<Claimed>;

/// Every producer, in the order the recorder runs them. `trace` is first and makes the
/// pieces; the others refine them. Nobody but BT-01 edits this list.
pub const PRODUCERS: &[(&str, ProduceFn)] = &[
    ("trace", trace::produce),
    ("rollover_whole", rollover_whole::produce),
    ("rollover_partway", rollover_partway::produce),
    ("edge_pipe", edge_pipe::produce),
    ("crease", crease::produce),
    ("carried_face", carried_face::produce),
    ("run_out", run_out::produce),
    ("seam", seam::produce),
    ("end", end::produce),
    ("vertex_region", vertex_region::produce),
    ("meet", meet::produce),
    ("fold_collapse", fold_collapse::produce),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The registry runs `trace` first, names every producer file once, and each name is
    /// its file's.
    #[test]
    fn the_registry_lists_every_producer_once_trace_first() {
        let names: Vec<&str> = PRODUCERS.iter().map(|(name, _)| *name).collect();
        assert_eq!(names.first(), Some(&"trace"));
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            sorted,
            [
                "carried_face",
                "crease",
                "edge_pipe",
                "end",
                "fold_collapse",
                "meet",
                "rollover_partway",
                "rollover_whole",
                "run_out",
                "seam",
                "trace",
                "vertex_region",
            ]
        );
    }
}
