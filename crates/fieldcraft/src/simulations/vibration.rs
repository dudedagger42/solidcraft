//! At which frequencies a part held at some of its faces rings, and how it moves then.
use fieldcraft_library::engine::Session;
use fieldcraft_library::engine::results::{Field as ResultField, Kind};
use fieldcraft_library::engine::schema::{self, Collection, Field};
use serde_json::{Map, Value, json};

use super::static_stress::MATERIALS;
use super::{AirSide, FIXED, Show, Shown, Simulation, Step, detail, gone, held, held_by, held_faces, mesh, own_size, part, supports, text};
use crate::{Design, Number};

pub(super) struct Vibration;

const STEP: &str = "Modes";

static FORM: &[Field] = &[
    schema::reference("body", "Body", Collection::Body).req(),
    schema::choice("material", "Material", MATERIALS).def("\"EN10025-S235\"").req(),
    supports(),
    schema::int("modes", "Frequencies", 1, 20).help("How many to find, the lowest first.").def("6").req(),
    detail(),
    own_size(),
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
        let faces: Vec<_> = held_faces(setup).into_iter().map(|face| ("fixed", face)).collect();
        let mut out = gone(design, setup, &faces);
        out.extend(held(setup));
        out
    }

    fn renew(&self, given: &mut Map<String, Value>, setup: &Map<String, Value>) -> Result<(), String> {
        FIXED.renew(given, setup)
    }

    fn bodies(&self, setup: &Map<String, Value>) -> Vec<String> {
        vec![text(setup, "body").to_owned()]
    }

    fn steps(&self, design: &Design, setup: &Map<String, Value>) -> Result<Vec<Step>, String> {
        let mut out = vec![mesh(design, setup)];
        let (sets, holding, supports) = held_by(setup);
        out.extend(part(setup, &sets));
        out.extend(holding);
        out.extend([
            (
                "model.step.create",
                json!({"name": STEP, "procedure": {"type": "frequency", "modes": setup.get("modes")}, "boundary_conditions": supports}),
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
                    more: false,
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
