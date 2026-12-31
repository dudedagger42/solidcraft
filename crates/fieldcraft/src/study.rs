//! A study as it is kept: a simulation, its setup and where it stands with FieldCraft's own app.
use fieldcraft_library::engine::schema;
use fieldcraft_library::model::DisplaySystem;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Design, Simulation, find, task};

/// The format written. A study of a later one is kept and passed on as it is, never solved: what
/// this version does not know could change the answer.
pub const FORMAT: u32 = 1;

/// A simulation and its setup, plain data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Study {
    pub format: u32,
    /// Its own among the design's studies; never changes.
    pub id: String,
    /// [`Simulation::id`].
    pub simulation: String,
    /// The setup's keys and values are those of the simulation's form ([`Simulation::form`]).
    pub setup: Map<String, Value>,
    /// The unit system the setup's bare numbers are in, by FieldCraft's name for it.
    pub units: String,
    /// The state of the design it was last solved on, as the program that keeps it names states.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design: Option<String>,
    /// The file FieldCraft's own app was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<Sent>,
    /// What a later version wrote beside these: kept, so opening and saving here loses nothing.
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

/// A study given to FieldCraft's own app as a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sent {
    pub path: String,
    /// SHA-256 of the file as it was written: another one since means it was changed over there.
    pub checksum: String,
    /// When, in seconds since 1970, UTC.
    pub at: u64,
    /// As [`Study::unknown`].
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

impl Study {
    /// A new study with the form's own defaults.
    pub fn new(id: impl Into<String>, simulation: &dyn Simulation) -> Self {
        let setup = match schema::prefill(simulation.form(), &Value::Object(Map::new())) {
            Value::Object(setup) => setup,
            _ => Map::new(),
        };
        Self {
            format: FORMAT,
            id: id.into(),
            simulation: simulation.id().to_owned(),
            setup,
            units: DisplaySystem::default().label(),
            design: None,
            sent: None,
            unknown: Map::new(),
        }
    }

    /// Whether both ask the same question, wherever they are kept or were sent.
    pub fn asks_the_same(&self, other: &Self) -> bool {
        (&self.simulation, &self.setup, &self.units) == (&other.simulation, &other.setup, &other.units)
    }

    /// What keeps it from being solved on `design`, in words for the person setting it up; empty
    /// when it can be.
    pub fn missing(&self, design: &Design) -> Vec<String> {
        if self.format > FORMAT {
            return vec!["This study was made by a newer version. Update to solve or change it.".into()];
        }
        let Some(simulation) = find(&self.simulation) else {
            return vec![task::unknown(&self.simulation)];
        };
        if DisplaySystem::from_label(&self.units).is_none() {
            return vec![format!("This version does not know the unit system {}.", self.units)];
        }
        let setup = Value::Object(self.setup.clone());
        let mut out: Vec<String> = schema::problems(simulation.form(), &setup).iter().map(|p| p.for_form()).collect();
        if out.is_empty() {
            out = simulation.missing(design, &self.setup);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::SIMULATIONS;

    #[test]
    fn a_saved_study_reads_back_the_same() {
        for simulation in SIMULATIONS {
            let mut study = Study::new("study-1", *simulation);
            study.setup.insert("force".into(), json!([0.1, -1000, 0]));
            study.design = Some("state-7".into());
            study.sent = Some(Sent { path: "Bar-study-1.fc".into(), checksum: "ab".repeat(32), at: 1_798_700_000, unknown: Map::new() });
            let saved = serde_json::to_string(&study).unwrap();
            assert_eq!(serde_json::from_str::<Study>(&saved).unwrap(), study, "{saved}");
        }
    }

    #[test]
    fn what_a_newer_version_wrote_is_kept_and_not_solved() {
        let saved = json!({
            "format": FORMAT + 1, "id": "study-1", "simulation": "static_stress", "setup": {"body": "Bar", "spin": 3},
            "units": "mm-t-s-N-MPa", "sent": {"path": "a.fc", "checksum": "00", "at": 1, "by": "x"}, "mood": {"a": [1]},
        });
        let study: Study = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(serde_json::to_value(&study).unwrap(), saved);
        let missing = study.missing(&Design::from_bodies("Empty", Vec::new()).unwrap());
        assert!(missing.len() == 1 && missing[0].contains("newer version"), "{missing:?}");
    }

    #[test]
    fn sending_a_study_leaves_its_result_valid_and_other_units_do_not() {
        let study = Study::new("study-1", SIMULATIONS[0]);
        let mut sent = study.clone();
        sent.sent = Some(Sent { path: "a.fc".into(), checksum: "00".into(), at: 1, unknown: Map::new() });
        assert!(study.asks_the_same(&sent));
        sent.units = "m-kg-s-N-Pa".into();
        assert!(!study.asks_the_same(&sent));
    }
}
