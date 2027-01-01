//! A study as it is kept: a simulation, its setup and where it stands with FieldCraft's own app.
use fieldcraft_library::engine::schema;
use fieldcraft_library::model::DisplaySystem;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Design, ROW_NAME, Simulation, find, task};

/// The format written. A study of a later one is kept and passed on as it is, never solved: what
/// this version does not know could change the answer. One of an earlier version is brought up to
/// this one ([`Study::renewed`]): format 1 took one fixed, one loaded and one heated face.
pub const FORMAT: u32 = 2;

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
        (&self.simulation, unnamed(&self.setup), &self.units) == (&other.simulation, unnamed(&other.setup), &other.units)
    }

    /// The study with its setup in the words of its simulation's form now. One of a later version, or
    /// one that mixes both forms, stays as it is: [`Self::missing`] says so.
    pub fn renewed(mut self) -> Self {
        if let Some(simulation) = find(&self.simulation).filter(|_| self.format <= FORMAT) {
            let mut setup = self.setup.clone();
            if simulation.renew(&mut setup, &Map::new()).is_ok() {
                (self.format, self.setup) = (FORMAT, setup);
            }
        }
        self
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
        let mut setup = self.setup.clone();
        if let Err(why) = simulation.renew(&mut setup, &Map::new()) {
            return vec![why];
        }
        let problems = schema::object_problems(simulation.form(), &setup);
        if problems.is_empty() {
            simulation.missing(design, &setup)
        } else {
            problems.iter().map(|p| in_words(simulation.form(), &setup, p)).collect()
        }
    }
}

/// The setup without the names a person gave its rows, which change nothing of what is asked.
fn unnamed(setup: &Map<String, Value>) -> Map<String, Value> {
    let mut setup = setup.clone();
    for row in setup.values_mut().filter_map(Value::as_array_mut).flatten().filter_map(Value::as_object_mut) {
        row.remove(ROW_NAME);
    }
    setup
}

/// A problem as the form says it, and in which entry of a list it is when there are several.
fn in_words(form: &[schema::Field], setup: &Map<String, Value>, problem: &schema::Problem) -> String {
    let said = problem.for_form();
    let mut path = problem.path.split('/');
    let (Some(key), Some(Ok(entry))) = (path.next(), path.next().map(str::parse::<usize>)) else { return said };
    let several = setup.get(key).and_then(Value::as_array).is_some_and(|list| list.len() > 1);
    match form.iter().find(|field| field.key == key).filter(|_| several) {
        Some(field) => format!("{}, number {}. {said}", field.label, entry + 1),
        None => said,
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

    /// A study kept when a setup named one face is the one that names it in a list of rows, and one that is
    /// of the form now stays as it is.
    #[test]
    fn a_study_of_one_face_each_is_read_as_lists_of_one() {
        let old = |simulation: &str, setup: Value| -> Study {
            let study = json!({"format": 1, "id": "study-1", "simulation": simulation, "setup": setup, "units": "mm-t-s-N-MPa"});
            serde_json::from_value(study).unwrap()
        };
        for (simulation, before, now) in [
            (
                "static_stress",
                json!({"body": "Bar", "fixed": "F1", "loaded": "F2", "force": [1, 2, 3], "size": 4}),
                json!({"body": "Bar", "supports": [{"kind": "fixed", "faces": ["F1"]}], "loads": [{"kind": "force", "faces": ["F2"], "force": [1, 2, 3]}], "size": 4}),
            ),
            ("heat", json!({"heated": "F1", "power": 5, "air": 20}), json!({"heated": [{"faces": ["F1"], "power": 5}], "air": 20})),
            ("vibration", json!({"fixed": "F1", "modes": 3}), json!({"supports": [{"kind": "fixed", "faces": ["F1"]}], "modes": 3})),
            ("duct", json!({"inlet": "F1", "outlet": "F2"}), json!({"inlet": "F1", "outlet": "F2"})),
        ] {
            let renewed = old(simulation, before).renewed();
            assert_eq!((renewed.format, Value::Object(renewed.setup.clone())), (FORMAT, now), "{simulation}");
            assert_eq!(renewed.clone().renewed(), renewed);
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
        // Nor does another name for one of its loads.
        let row = |name: &str| json!([{"kind": "force", "faces": ["F1"], "force": [0, 0, 1], "name": name}]);
        let mut named = study.clone();
        named.setup.insert("loads".into(), row("Push"));
        sent.setup.insert("loads".into(), row("Press"));
        assert!(named.asks_the_same(&sent));
        sent = study.clone();
        sent.units = "m-kg-s-N-Pa".into();
        assert!(!study.asks_the_same(&sent));
    }
}
