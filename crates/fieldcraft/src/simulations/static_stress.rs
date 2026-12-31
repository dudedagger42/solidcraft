//! Static stress: one body, held at one face and pushed at another.
use fieldcraft_library::engine::results::Field as ResultField;
use fieldcraft_library::engine::schema::{self, Collection, Dim, Field, Side3};
use serde_json::{Map, Value, json};

use super::{Shown, Simulation, Step};
use crate::Design;

pub(super) struct StaticStress;

const STEP: &str = "Load";

/// Entries of FieldCraft's cited material library.
const MATERIALS: &[(&str, &str)] = &[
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
    schema::positive("size", "Element size", Dim::Length)
        .help("Smaller elements give more accurate stresses and take longer.")
        .hint("1/20 of the body"),
];

fn text<'a>(setup: &'a Map<String, Value>, key: &str) -> &'a str {
    setup.get(key).and_then(Value::as_str).unwrap_or_default()
}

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
        let body = text(setup, "body");
        let Some(shape) = design.body(body) else { return vec![format!("The design has no body called {body}.")] };
        let mut out = Vec::new();
        for (key, what) in [("fixed", "fixed"), ("loaded", "loaded")] {
            let face = text(setup, key);
            if shape.face_index(face).is_none() {
                out.push(format!("The {what} face {face} is no longer on {body}. Pick it again."));
            }
        }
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

    fn steps(&self, setup: &Map<String, Value>) -> Vec<Step> {
        let body = text(setup, "body");
        let face = |key: &str| json!([{"body": body, "face": text(setup, key)}]);
        let mut mesh = json!({"body": body, "order": "quadratic"});
        if let Some(size) = setup.get("size").filter(|v| !v.is_null()) {
            mesh["size"] = size.clone();
        }
        vec![
            ("mesh.tet.generate", mesh),
            ("model.material.library.add", json!({"entry": text(setup, "material"), "name": "Material"})),
            ("model.set.create", json!({"name": "part", "geometry": [{"body": body}]})),
            ("model.set.create", json!({"name": "fixed", "geometry": face("fixed")})),
            ("model.set.create", json!({"name": "loaded", "geometry": face("loaded")})),
            ("model.section.create", json!({"name": "part", "set": "part", "material": "Material", "kind": {"type": "solid"}})),
            ("model.boundary_condition.create", json!({"name": "fixed", "type": "fixed", "target": {"set": "fixed"}})),
            ("model.load.create", json!({"name": "force", "type": "force", "target": {"set": "loaded"}, "vector": setup.get("force")})),
            ("model.step.create", json!({"name": STEP, "procedure": {"type": "static"}, "boundary_conditions": ["fixed"], "loads": ["force"]})),
            ("solve.static", json!({})),
        ]
    }

    fn results(&self, setup: &Map<String, Value>) -> Shown {
        Shown { step: STEP, body: text(setup, "body").to_owned(), fields: &[ResultField::VonMises, ResultField::Displacement] }
    }
}
