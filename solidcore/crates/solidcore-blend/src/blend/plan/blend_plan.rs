//! The blend plan of one blend call: its input, its tracks, and what is known of the face
//! arrangement and the build order.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! Deviations: not ported.

use super::arrangement::Arrangement;
use super::event::SwitchChoice;
use super::stage::Stage;
use super::track::{BlendTrack, EventId, TrackId};
use crate::blend::blend_corner::{BlendChamferCorner, TurnChoice};
use crate::error::blend::PlanDefect;
use crate::topology::EdgeId;

/// The section a track is built with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    /// The rolling ball's circle (G1).
    Circle,
    /// The curvature-continuous section (G2). Recorded; its generation is a non-goal.
    Curvature,
    /// A circle sized by its chord.
    Chord,
    /// The chamfer's chord between the feet.
    Chamfer,
}

/// The size a track is built at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SizeLaw {
    /// One radius (or one chord width, with `SectionKind::Chord`).
    Constant(f64),
    /// A chamfer's two offsets, side A then side B.
    Offsets([f64; 2]),
    /// A radius law: the index of the session's law. Recorded; variable radius is a
    /// non-goal, so a track with a law is observed and never built from the plan in this
    /// rebuild.
    Law {
        /// The index of the session's law.
        index: usize,
    },
}

/// The border policy: what a foot does at each kind of border. The defaults are today's
/// behaviour, written down. Changing a default is out of scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// At `Border::Smooth`. Default `Next`.
    pub smooth: SwitchChoice,
    /// A convex blend's foot at `Border::Convex` (a rim). Default `Continue`: the blend is
    /// kept on the continued face and trimmed at its crease, so the sharp edge moves
    /// (`generic-blend.md` §3.4).
    pub convex_blend_at_rim: SwitchChoice,
    /// A concave blend's foot at `Border::Convex`. Default `Pipe`: edge contact, the edge
    /// stays sharp. Where the pipe has no construction yet (a straight wall with open ends),
    /// the event's resolution is `Refuses`.
    pub concave_blend_at_rim: SwitchChoice,
    /// At `Border::Concave` (a wall). Default `Continue`: trimmed at the crease with the
    /// wall where §3.4's conditions hold; otherwise the resolution is `Refuses`.
    pub wall: SwitchChoice,
    /// At `Border::Open`. Always `Stop`.
    pub open: SwitchChoice,
    /// How a Turn is made, as today (`FilletSession::set_turns`).
    pub turn: TurnChoice,
    /// How chamfers close an all-chamfered corner, as today.
    pub chamfer_corner: BlendChamferCorner,
}

/// What the call asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanInput {
    /// The picked edges, in the caller's order.
    pub picks: Vec<EdgeId>,
    /// The border policy.
    pub policy: Policy,
}

/// When the session records the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanStage {
    /// After `calculate_solver_geometry`: spines and rails exist.
    Traced,
    /// After `classify_solver_rails`: recovery and classification are done.
    Classified,
    /// `create_fillet_brep` returned an error: the plan as far as it got.
    Failed,
}

/// What the plan says will happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanOutcome {
    /// Every event continues.
    Builds,
    /// The first refusing event, in track order then `t` order.
    Refused {
        /// The track of the event.
        track: TrackId,
        /// The event.
        event: EventId,
    },
}

/// One per blend call (one per kernel session until BT-54 retires ops' turns).
#[derive(Debug, Clone)]
pub struct BlendPlan {
    /// What the call asked for.
    pub input: PlanInput,
    /// One per smooth chain, in the order of each chain's first pick.
    pub tracks: Vec<BlendTrack>,
    /// How all rails cut each input face. `None` until BT-52.
    pub arrangement: Option<Arrangement>,
    /// The build order. Empty means one stage holding every track. Filled by BT-54.
    pub stages: Vec<Stage>,
    /// When the plan was recorded.
    pub stage: PlanStage,
    /// Defects met while recording. While the plan is an observation (until BT-37) a defect
    /// never changes the blend's result. From BT-37 on this is always empty on `Ok`.
    pub defects: Vec<PlanDefect>,
}
