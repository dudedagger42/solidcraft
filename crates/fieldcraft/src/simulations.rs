//! What can be simulated. To add one: a file in this folder with a type that implements
//! [`Simulation`], and its line in [`SIMULATIONS`]. Nothing else names a simulation.
use std::sync::Arc;

use fieldcraft_library::engine::Session;
use fieldcraft_library::engine::results::Field as ResultField;
use serde_json::{Map, Value, json};

use crate::schema::Field;
use crate::{Design, Outcome, Study, task};

mod static_stress;

/// Every simulation offered, the default first.
pub static SIMULATIONS: &[&dyn Simulation] = &[&static_stress::StaticStress];

/// The simulation with this id.
pub fn find(id: &str) -> Option<&'static dyn Simulation> {
    SIMULATIONS.iter().copied().find(|s| s.id() == id)
}

/// One kind of simulation.
pub trait Simulation: Sync {
    /// Kept in saved studies: never changed once released.
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    /// One sentence: what it answers.
    fn about(&self) -> &'static str;
    /// The setup's fields. The panel is drawn from them and a setup is checked against them.
    fn form(&self) -> &'static [Field];
    /// What the form cannot see: a face the design no longer has, say. Asked once the form has
    /// no problems.
    fn missing(&self, design: &Design, setup: &Map<String, Value>) -> Vec<String>;
    /// The names of the bodies it needs: the design it is given to solve has these alone.
    fn bodies(&self, setup: &Map<String, Value>) -> Vec<String>;
    /// The setup as FieldCraft's commands, the solve last. They are all a solve runs, and all
    /// FieldCraft's own app needs to have the same study.
    fn steps(&self, setup: &Map<String, Value>) -> Vec<Step>;
    /// What to show once they ran.
    fn results(&self, setup: &Map<String, Value>) -> Shown;
    /// The setup as it is in a model changed in FieldCraft's own app; `None` when the model holds
    /// anything the form cannot show, so that nothing is dropped unseen.
    fn read_back(&self, _session: &Session) -> Option<Map<String, Value>> {
        None
    }
}

/// One of FieldCraft's commands and its parameters.
pub type Step = (&'static str, Value);

/// The results of a simulation.
pub struct Shown {
    /// The analysis step they are of.
    pub step: &'static str,
    pub body: String,
    /// The default first.
    pub fields: &'static [ResultField],
}

/// All the commands of `study`, its units first: a bare number is in the units of the model.
pub(crate) fn steps(study: &Study) -> Result<Vec<Step>, String> {
    let simulation = find(&study.simulation).ok_or_else(|| task::unknown(&study.simulation))?;
    let mut steps = vec![("model.units", json!({"system": study.units}))];
    steps.extend(simulation.steps(&study.setup));
    Ok(steps)
}

/// Solve `study` on `design`. Runs in the worker; the commands report progress by themselves.
pub(crate) fn solve(study: &Study, design: Arc<Design>) -> Result<Outcome, String> {
    let simulation = find(&study.simulation).ok_or_else(|| task::unknown(&study.simulation))?;
    let mut session = Session::default();
    session.design = Some(design);
    for (command, params) in steps(study)? {
        session.execute(command, &params).map_err(|e| e.to_string())?;
    }
    let shown = simulation.results(&study.setup);
    Outcome::read(&session, shown.step, &shown.body, shown.fields)
}
