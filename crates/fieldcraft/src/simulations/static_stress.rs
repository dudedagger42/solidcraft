//! Static stress: one body, held at one face and pushed at another. Solved on a grid, so there is no
//! mesh to make.
use fieldcraft_library::engine::Session;
use fieldcraft_library::engine::results::Field as ResultField;
use fieldcraft_library::engine::schema::{self, Collection, Dim, Field, Side3};
use serde_json::{Map, Value, json};

use super::{AirSide, Show, Shown, Simulation, Step, gone, part, text};
use crate::Design;

pub(super) struct StaticStress;

const STEP: &str = "Load";

/// Entries of FieldCraft's cited material library.
pub(super) const MATERIALS: &[(&str, &str)] = &[
    ("EN10025-S235", "Steel S235"),
    ("EN10025-S355", "Steel S355"),
    ("EN10088-14301", "Stainless steel 1.4301"),
    ("AA6061-T6", "Aluminium 6061-T6"),
    ("AA7075-T6", "Aluminium 7075-T6"),
    ("Ti6Al4V-annealed", "Titanium Ti-6Al-4V"),
];

static FORM: &[Field] = &[
    schema::reference("body", "Body", Collection::Body).req(),
    schema::choice("material", "Material", MATERIALS).def("\"EN10025-S235\"").req(),
    schema::topology("fixed", "Fixed face", Side3::Face, "body").help("This face cannot move or turn.").req(),
    schema::topology("loaded", "Loaded face", Side3::Face, "body").help("The force is spread evenly over this face.").req(),
    schema::xyz("force", "Force", Dim::Force).help("The whole force on the face, along X, Y and Z.").req(),
    schema::above_zero("size", "Cell size", Dim::Length).help("Smaller cells give more accurate stresses and take longer.").hint("1/20 of the body"),
];

impl Simulation for StaticStress {
    fn id(&self) -> &'static str {
        "static_stress"
    }

    fn name(&self) -> &'static str {
        "Static Stress"
    }

    fn about(&self) -> &'static str {
        "How much a part bends and how highly it is stressed under a steady load"
    }

    fn form(&self) -> &'static [Field] {
        FORM
    }

    fn missing(&self, design: &Design, setup: &Map<String, Value>) -> Vec<String> {
        let mut out = gone(design, setup, &[("fixed", "fixed"), ("loaded", "loaded")]);
        if text(setup, "fixed") == text(setup, "loaded") {
            out.push("The fixed and the loaded face are the same.".into());
        }
        let force = setup.get("force").and_then(Value::as_array);
        if force.is_some_and(|f| f.iter().all(|x| x.as_f64() == Some(0.0))) {
            out.push("The force is zero.".into());
        }
        out
    }

    fn bodies(&self, setup: &Map<String, Value>) -> Vec<String> {
        vec![text(setup, "body").to_owned()]
    }

    fn steps(&self, _design: &Design, setup: &Map<String, Value>) -> Result<Vec<Step>, String> {
        let mut solve = json!({"step": STEP, "body": text(setup, "body")});
        if let Some(size) = setup.get("size").filter(|v| !v.is_null()) {
            solve["cell_size"] = size.clone();
        }
        let mut out = part(setup, &[("fixed", vec![text(setup, "fixed")]), ("loaded", vec![text(setup, "loaded")])]);
        out.extend([
            ("model.boundary_condition.create", json!({"name": "fixed", "type": "fixed", "target": {"set": "fixed"}})),
            ("model.load.create", json!({"name": "force", "type": "force", "target": {"set": "loaded"}, "vector": setup.get("force")})),
            ("model.step.create", json!({"name": STEP, "procedure": {"type": "static"}, "boundary_conditions": ["fixed"], "loads": ["force"]})),
            ("solve.static.grid", solve),
        ]);
        Ok(out)
    }

    fn results(&self, _session: &Session, setup: &Map<String, Value>) -> Result<Shown, String> {
        Ok(Shown {
            step: STEP,
            body: text(setup, "body").to_owned(),
            fields: vec![Show::new("stress", ResultField::VonMises), Show::new("displacement", ResultField::Displacement)],
            numbers: Vec::new(),
            note: Some(
                "At a sharp inner corner and at the edge of the fixed face the highest stress grows with smaller cells: read it a little beside them.".into(),
            ),
            air: AirSide::default(),
        })
    }
}
