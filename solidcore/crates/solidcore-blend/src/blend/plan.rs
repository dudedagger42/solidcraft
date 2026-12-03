//! The blend plan: per blend call, one track per smooth chain of picked edges, each an
//! ordered record of what each side of the ball rests on, over which stretch, and the typed
//! event where that changes. The trace produces it; every later stage reads it.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0).
//!
//! | Module           | Holds                                                         |
//! |------------------|---------------------------------------------------------------|
//! | [`support`]      | [`support::Side`], [`support::Support`]                       |
//! | [`event`]        | [`event::Event`] and its kinds, choices and resolutions       |
//! | [`piece`]        | [`piece::Piece`], [`piece::Rail`], [`piece::SpineRange`]      |
//! | [`track`]        | [`track::BlendTrack`], its chain, ids and [`track::TrackBuilder`] |
//! | [`blend_plan`]   | [`blend_plan::BlendPlan`], its input, policy and outcome      |
//! | `check`          | [`blend_plan::BlendPlan::check`]: the invariants              |
//! | [`canonical`]    | [`canonical::CanonicalPlan`]: the plan without representation borders |
//! | `read`           | the consumer API on [`blend_plan::BlendPlan`] and [`track::BlendTrack`] |
//! | [`produce`]      | the producers, one per old mechanism, and their registry      |
//! | [`build`]        | the track driver                                              |
//! | [`size`]         | first-event sizes                                             |
//! | [`refusal`]      | the refusal a plan's first refusing event stands for          |
//! | [`arrangement`]  | how all rails cut each input face                             |
//! | [`closure`]      | the closure gate                                              |
//! | [`stage`]        | the build order                                               |
//!
//! Nothing in this module edits the body's topology. While the plan is an observation, a
//! defect met while recording is stored on the plan and never changes the blend's result.
//!
//! Deviations: not ported.

pub mod arrangement;
pub mod blend_plan;
pub mod build;
pub mod canonical;
mod check;
pub mod closure;
pub mod event;
pub mod piece;
pub mod produce;
mod read;
pub mod refusal;
pub mod size;
pub mod stage;
pub mod support;
pub mod track;
