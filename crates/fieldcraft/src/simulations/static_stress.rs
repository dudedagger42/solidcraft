//! Static stress: one body, held at some of its faces and loaded at others. Solved on a grid, so there
//! is no mesh to make.
use fieldcraft_library::engine::Session;
use fieldcraft_library::engine::results::Field as ResultField;
use fieldcraft_library::engine::schema::{self, Collection, Dim, Field, Variant};
use fieldcraft_library::model::library::{Property, entry};
use serde_json::{Map, Value, json};

use super::{
    AirSide, Earlier, FIXED, MOST, Show, Shown, Simulation, Step, asked_size, detail, faces, faces_of, gone, held, held_by, held_faces, open_rows,
    own_size, part, repeated, row_name, rows, supports, text,
};
use crate::{Design, Number};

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

const LOADS: &str = "loads";

/// The loads the grid's solver takes on whole faces that are offered here. Another one needs its line
/// here and its command in `steps`.
const KINDS: &[Variant] = &[
    schema::variant(
        "force",
        "Force",
        &[schema::xyz("force", "Force", Dim::Force).help("The whole force along X, Y and Z. Several faces share it by their area.").req()],
    ),
    schema::variant(
        "pressure",
        "Pressure",
        &[schema::num("pressure", "Pressure", Dim::Stress).help("On every one of the faces, straight into the part. Below zero it pulls.").req()],
    ),
];
const LOAD: &[Field] =
    &[faces("The load is spread evenly over these faces."), schema::tagged("", "Kind", "kind", KINDS).def("\"force\"").req(), row_name()];

/// The one face that was loaded, with its force.
const LOADED: Earlier = Earlier { face: "loaded", amount: Some("force"), list: LOADS, kind: Some("force") };

static FORM: &[Field] = &[
    schema::reference("body", "Body", Collection::Body).req(),
    schema::choice("material", "Material", MATERIALS).def("\"EN10025-S235\"").req(),
    supports(),
    schema::rows_up_to(LOADS, "Loads", LOAD, MOST).help("What pushes or pulls on the part, each with faces and a size of its own.").req().non_empty(),
    detail(),
    own_size(),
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
        let (fixed, loads) = (held_faces(setup), rows(setup, LOADS));
        let loaded: Vec<&str> = loads.iter().flat_map(|load| faces_of(load)).collect();
        let all: Vec<_> = fixed.iter().map(|face| ("fixed", *face)).chain(loaded.iter().map(|face| ("loaded", *face))).collect();
        let mut out = gone(design, setup, &all);
        out.extend(held(setup));
        out.extend(open_rows(setup, LOADS, "Loads"));
        for (kind, label) in [("force", "forces"), ("pressure", "pressures")] {
            let of_kind: Vec<&str> = loads.iter().filter(|load| text(load, "kind") == kind).flat_map(|load| faces_of(load)).collect();
            out.extend(repeated(&of_kind).iter().map(|face| format!("{face} is there twice among the {label}. Put them together in one.")));
        }
        for (i, face) in loaded.iter().enumerate() {
            if fixed.contains(face) && !loaded.iter().take(i).any(|before| before == face) {
                out.push(format!("{face} is fixed and loaded at once. A fixed face cannot move, so take it out of one of the two."));
            }
        }
        for (load, number) in loads.iter().zip(1..) {
            let (kind, zero) = (text(load, "kind"), |x: &Value| x.as_f64() == Some(0.0));
            let none = load.get(kind).is_some_and(|size| size.as_array().map_or_else(|| zero(size), |size| size.iter().all(zero)));
            if none {
                out.push(if loads.len() > 1 { format!("Loads, number {number}: the {kind} is zero.") } else { format!("The {kind} is zero.") });
            }
        }
        out
    }

    fn renew(&self, given: &mut Map<String, Value>, setup: &Map<String, Value>) -> Result<(), String> {
        FIXED.renew(given, setup)?;
        LOADED.renew(given, setup)
    }

    fn bodies(&self, setup: &Map<String, Value>) -> Vec<String> {
        vec![text(setup, "body").to_owned()]
    }

    fn steps(&self, design: &Design, setup: &Map<String, Value>) -> Result<Vec<Step>, String> {
        let mut solve = json!({"step": STEP, "body": text(setup, "body")});
        if let Some(size) = asked_size(design, setup) {
            solve["cell_size"] = size;
        }
        let (mut sets, holding, supports) = held_by(setup);
        let (mut pushing, mut loads) = (Vec::new(), Vec::new());
        for (load, number) in rows(setup, LOADS).into_iter().zip(1..) {
            let name = format!("load_{number}");
            // A set of its own: a force is the whole of what is on its set.
            sets.push((name.clone(), faces_of(load)));
            let params = match text(load, "kind") {
                "pressure" => json!({"name": name, "type": "pressure", "set": name, "magnitude": load.get("pressure")}),
                _ => json!({"name": name, "type": "force", "target": {"set": name}, "vector": load.get("force")}),
            };
            pushing.push(("model.load.create", params));
            loads.push(name);
        }
        let mut out = part(setup, &sets);
        out.extend(holding);
        out.extend(pushing);
        out.extend([
            ("model.step.create", json!({"name": STEP, "procedure": {"type": "static"}, "boundary_conditions": supports, "loads": loads})),
            ("solve.static.grid", solve),
        ]);
        Ok(out)
    }

    fn results(&self, session: &Session, setup: &Map<String, Value>) -> Result<Shown, String> {
        let result = &session.result(STEP).and_then(|result| result.grid()).ok_or("The solve gave no result.")?.result;
        // What rounding leaves of forces that cancel is nothing.
        let largest = result.reaction_total.iter().chain(&result.applied_total).fold(0.0, |most: f64, x| most.max(x.abs()));
        let held = |axis: usize, id: &str, label: &str| {
            let force = result.reaction_total.get(axis).copied().filter(|x| x.abs() > 1e-9 * largest).unwrap_or(0.0);
            Number { id: id.into(), label: label.into(), value: force, unit: Some("N".into()) }
        };
        let mut numbers = vec![
            held(0, "held_x", "The supports push back, X"),
            held(1, "held_y", "The supports push back, Y"),
            held(2, "held_z", "The supports push back, Z"),
        ];
        // What to hold the stress against. The library has none for some materials.
        if let Some(from) = entry(text(setup, "material")).ok().and_then(|entry| entry.properties.get(&Property::Yield)) {
            let label = "The material's yield strength".into();
            numbers.push(Number { id: "yield_strength".into(), label, value: from.value / 1e6, unit: Some("MPa".into()) });
        }
        Ok(Shown {
            step: STEP,
            body: text(setup, "body").to_owned(),
            fields: vec![
                Show::new("stress", ResultField::VonMises),
                Show::new("displacement", ResultField::Displacement),
                Show::more("displacement_x", ResultField::DisplacementX),
                Show::more("displacement_y", ResultField::DisplacementY),
                Show::more("displacement_z", ResultField::DisplacementZ),
                Show::more("max_principal", ResultField::MaxPrincipal),
                Show::more("mid_principal", ResultField::MidPrincipal),
                Show::more("min_principal", ResultField::MinPrincipal),
                Show::more("stress_xx", ResultField::StressXx),
                Show::more("stress_yy", ResultField::StressYy),
                Show::more("stress_zz", ResultField::StressZz),
                Show::more("stress_xy", ResultField::StressXy),
                Show::more("stress_xz", ResultField::StressXz),
                Show::more("stress_yz", ResultField::StressYz),
            ],
            numbers,
            note: Some(
                "At a sharp inner corner and at the edge of a fixed face the highest stress grows with smaller cells: read it a little beside them. \
                 Above its yield strength a material stays bent, which is not calculated."
                    .into(),
            ),
            air: AirSide::default(),
        })
    }
}
