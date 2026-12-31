//! At which frequencies a part held at one face rings, and how it moves then.
use fieldcraft_library::engine::Session;
use fieldcraft_library::engine::results::{Field as ResultField, Kind};
use fieldcraft_library::engine::schema::{self, Collection, Dim, Field, Side3};
use serde_json::{Map, Value, json};

use super::static_stress::MATERIALS;
use super::{AirSide, Show, Shown, Simulation, Step, gone, mesh, part, text};
use crate::{Design, Number};

pub(super) struct Vibration;

const STEP: &str = "Modes";

static FORM: &[Field] = &[
    schema::reference("body", "Body", Collection::Body).req(),
    schema::choice("material", "Material", MATERIALS).def("\"EN10025-S235\"").req(),
    schema::topology("fixed", "Fixed face", Side3::Face, "body").help("This face cannot move or turn.").req(),
    schema::int("modes", "Frequencies", 1, 20).help("How many to find, the lowest first.").def("6").req(),
    schema::above_zero("size", "Element size", Dim::Length)
        .help("Smaller elements give more accurate frequencies and take longer.")
        .hint("1/25 of the body"),
];

impl Simulation for Vibration {
    fn id(&self) -> &'static str {
        "vibration"
    }

    fn name(&self) -> &'static str {
        "Vibration"
    }

    fn about(&self) -> &'static str {
        "At which frequencies a part rings, and how it moves then. Keep motors and other shaking away from them"
    }

    fn form(&self) -> &'static [Field] {
        FORM
    }

    fn missing(&self, design: &Design, setup: &Map<String, Value>) -> Vec<String> {
        gone(design, setup, &[("fixed", "fixed")])
    }

    fn bodies(&self, setup: &Map<String, Value>) -> Vec<String> {
        vec![text(setup, "body").to_owned()]
    }

    fn steps(&self, _design: &Design, setup: &Map<String, Value>) -> Result<Vec<Step>, String> {
        let mut out = vec![mesh(setup)];
        out.extend(part(setup, &[("fixed", vec![text(setup, "fixed")])]));
        out.extend([
            ("model.boundary_condition.create", json!({"name": "fixed", "type": "fixed", "target": {"set": "fixed"}})),
            (
                "model.step.create",
                json!({"name": STEP, "procedure": {"type": "frequency", "modes": setup.get("modes")}, "boundary_conditions": ["fixed"]}),
            ),
            ("solve.frequency", json!({"step": STEP})),
        ]);
        Ok(out)
    }

    fn results(&self, session: &Session, setup: &Map<String, Value>) -> Result<Shown, String> {
        let Some(Kind::Frequency(found)) = session.result(STEP).map(|result| result.kind()) else {
            return Err("The solve gave no frequencies.".into());
        };
        let modes = || (1..).zip(&found.modes);
        Ok(Shown {
            step: STEP,
            body: text(setup, "body").to_owned(),
            fields: modes()
                .map(|(mode, m)| Show {
                    id: format!("mode_{mode}"),
                    field: ResultField::Displacement,
                    mode,
                    title: Some(format!("Mode {mode}: {:.1} Hz (where it moves most)", m.frequency)),
                })
                .collect(),
            numbers: modes()
                .map(|(mode, m)| Number {
                    id: format!("frequency_{mode}"),
                    label: format!("Frequency {mode}"),
                    value: m.frequency,
                    unit: Some("Hz".into()),
                })
                .collect(),
            note: Some("The colours show where it moves more and less, not how far: that depends on what shakes it.".into()),
            air: AirSide::default(),
        })
    }
}
