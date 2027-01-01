//! FieldCraft's simulations on the design that is open.
//!
//! - [`simulations`]: what can be simulated, one file each and one list. Everything else here, and
//!   the whole user interface, knows a simulation only through [`Simulation`].
//! - [`Study`]: a simulation chosen and its setup, plain data.
//! - [`hand_over`]: the evaluated design as FieldCraft's geometry, sharing the kernel's bodies.
//! - [`Task`]: a study with the bodies it needs, plain data that knows nothing of the open design.
//! - [`Job`]: a task solved in a process of its own, with its progress and a stop. [`worker`] is that
//!   process: this program, started again.
//! - [`Outcome`]: fields as one value per vertex of a mesh in the design's millimetres.
//!
//! No user interface toolkit is used here; the feature `forms` passes FieldCraft's forms on to the
//! window that draws them.
#![forbid(unsafe_code)]

mod job;
mod names;
mod outcome;
pub mod simulations;
mod study;
mod task;
mod window;
pub mod worker;

use std::sync::Arc;

pub use fieldcraft_library::engine::schema;
#[cfg(feature = "forms")]
pub use fieldcraft_library::forms;
pub use fieldcraft_library::geometry::{Design, Face};
pub use fieldcraft_library::model::geometry::Entity;
pub use fieldcraft_library::model::{DisplaySystem, GeometryRef};
pub use job::{Job, Stage, this_program};
pub use outcome::{FieldValues, NO_FACE, Number, Outcome, Reading};
pub use simulations::{DETAIL, ROW_NAME, SIMULATIONS, SUPPORTS, Simulation, cell_size, find};
pub use study::{FORMAT, Sent, Study};
pub use task::Task;
pub use window::{Picks, body_names, flat_faces, picked_face, units};

/// FieldCraft's logo, a square PNG.
pub const LOGO: &[u8] = include_bytes!("../logo.png");

/// The evaluated design as FieldCraft's geometry: the bodies where the design shows them, with
/// the persistent face names SolidCraft gives them. Nothing is rebuilt.
pub fn hand_over(doc: &solidcraft_doc::Document, model: &solidcraft_doc::Model) -> Result<Arc<Design>, String> {
    Design::from_evaluated(doc, model).map(Arc::new).map_err(|e| e.to_string())
}
