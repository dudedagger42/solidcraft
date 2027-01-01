//! How hot a part gets: heat put into some of its faces, all the others cooled by air. The heat spreads
//! through the solid as FieldCraft solves it; the air is not solved. It is one number, how much heat
//! a square metre gives off for each degree, and that number is an assumption.
use fieldcraft_library::engine::Session;
use fieldcraft_library::engine::results::{Field as ResultField, Kind, Pick};
use fieldcraft_library::engine::schema::{self, Collection, Dim, Field};
use serde_json::{Map, Value, json};

use super::{
    AirSide, Earlier, MOST, Show, Shown, Simulation, Step, detail, faces, faces_of, gone, mesh, open_rows, own_size, part, repeated, row_name, rows,
    text,
};
use crate::{Design, Number};

pub(super) struct Heat;

const STEP: &str = "Heat";
/// The heat that enters by a row's faces, as a load: this and the row's number.
const HEAT: &str = "heat_";
/// The same with half and with twice the cooling: how far the assumption moves the answer.
const LESS: &str = "Half_the_cooling";
const MORE: &str = "Twice_the_cooling";

/// Entries of FieldCraft's cited material library that give a conductivity.
const MATERIALS: &[(&str, &str)] = &[
    ("AA6063-T6", "Aluminium 6063-T6"),
    ("AA6082-T6", "Aluminium 6082-T6"),
    ("AA5083-H111", "Aluminium 5083-H111"),
    ("Cu-ETP-R240", "Copper Cu-ETP"),
    ("CuZn37-R350", "Brass CuZn37"),
    ("EN10025-S235", "Steel S235"),
    ("EN10088-14301", "Stainless steel 1.4301"),
    ("Ti6Al4V-annealed", "Titanium Ti-6Al-4V"),
];

/// How it is cooled, with W/(m²·K). The values are picks of ours inside the ranges of the form's help.
const COOLING: &[(&str, &str, f64)] =
    &[("still_air", "Still air: 10 W/(m²·K)", 10.0), ("light_fan", "Light fan: 25 W/(m²·K)", 25.0), ("strong_fan", "Strong fan: 50 W/(m²·K)", 50.0)];
const COOLING_CHOICES: &[(&str, &str)] = &[(COOLING[0].0, COOLING[0].1), (COOLING[1].0, COOLING[1].1), (COOLING[2].0, COOLING[2].1)];

const HEATED: &str = "heated";

/// Faces with the heat that enters by them.
const SOURCE: &[Field] = &[
    faces("The heat enters evenly over these faces."),
    schema::above_zero("power", "Heat (W)", Dim::None).help("How many watts enter through these faces together.").req(),
    row_name(),
];

/// The one face that was heated, with its watts.
const ONE: Earlier = Earlier { face: HEATED, amount: Some("power"), list: HEATED, kind: None };

static FORM: &[Field] = &[
    schema::reference("body", "Body", Collection::Body).req(),
    schema::choice("material", "Material", MATERIALS).def("\"AA6063-T6\"").req(),
    schema::rows_up_to(HEATED, "Heated faces", SOURCE, MOST).help("Where heat enters. All other faces are cooled.").req().non_empty(),
    schema::num("air", "Air temperature", Dim::Temperature).def("20").req(),
    schema::choice("cooling", "Cooling", COOLING_CHOICES)
        .help(
            "An assumption, not a calculation of the airflow. Textbook ranges: 2 to 25 W/(m²·K) for still gases, 25 to 250 for moving ones \
             (Incropera et al., Fundamentals of Heat and Mass Transfer, 6th ed., Table 1.1).",
        )
        .def("\"still_air\"")
        .req(),
    schema::above_zero("coefficient", "Own value (W/(m²·K))", Dim::None).help("In place of the cooling's value.").hint("that of the cooling"),
    detail(),
    own_size(),
];

/// The coefficient used, in W/(m²·K).
fn coefficient(setup: &Map<String, Value>) -> f64 {
    let chosen = || COOLING.iter().find(|(id, ..)| *id == text(setup, "cooling")).map_or(COOLING[0].2, |c| c.2);
    setup.get("coefficient").and_then(Value::as_f64).unwrap_or_else(chosen)
}

/// The area of a face in m².
fn area(design: &Design, body: &str, face: &str) -> Result<f64, String> {
    let shape = design.body(body).ok_or_else(|| format!("The design has no body called {body}."))?;
    let index = shape.face_index(face).ok_or_else(|| format!("{body} has no face called {face}."))?;
    // Fine enough for a round face to be right to a hundredth of a percent.
    let tolerance = (shape.size().map_err(|e| e.to_string())? * 1e-4).max(1e-4);
    let mesh = shape.tessellate(tolerance).map_err(|e| e.to_string())?;
    let mut sum = 0.0;
    for (triangle, _) in mesh.triangles.iter().zip(&mesh.tri_face).filter(|(_, on)| **on == index) {
        let [Some(a), Some(b), Some(c)] = triangle.map(|i| mesh.positions.get(i as usize)) else { continue };
        let (u, v) = ([0, 1, 2].map(|k| b[k] - a[k]), [0, 1, 2].map(|k| c[k] - a[k]));
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        sum += 0.5 * n.iter().map(|x| x * x).sum::<f64>().sqrt();
    }
    let sum = sum * 1e-6;
    if sum > 0.0 { Ok(sum) } else { Err(format!("The face {face} of {body} has no area.")) }
}

impl Simulation for Heat {
    fn id(&self) -> &'static str {
        "heat"
    }

    fn name(&self) -> &'static str {
        "Heat"
    }

    fn about(&self) -> &'static str {
        "How hot a part gets, a heatsink for instance. The air around it is an assumed number, not calculated"
    }

    fn form(&self) -> &'static [Field] {
        FORM
    }

    fn missing(&self, design: &Design, setup: &Map<String, Value>) -> Vec<String> {
        let heated: Vec<&str> = rows(setup, HEATED).into_iter().flat_map(faces_of).collect();
        let all: Vec<_> = heated.iter().map(|face| ("heated", *face)).collect();
        let mut out = gone(design, setup, &all);
        out.extend(open_rows(setup, HEATED, "Heated faces"));
        out.extend(repeated(&heated).iter().map(|face| format!("{face} is there twice among the heated faces. Put its heat together in one.")));
        if out.is_empty() && design.body(text(setup, "body")).is_some_and(|shape| shape.faces().iter().all(|f| heated.contains(&f.name.as_str()))) {
            out.push("Every face of the body is heated, so none is left to cool it.".into());
        }
        out
    }

    fn renew(&self, given: &mut Map<String, Value>, setup: &Map<String, Value>) -> Result<(), String> {
        ONE.renew(given, setup)
    }

    fn bodies(&self, setup: &Map<String, Value>) -> Vec<String> {
        vec![text(setup, "body").to_owned()]
    }

    fn steps(&self, design: &Design, setup: &Map<String, Value>) -> Result<Vec<Step>, String> {
        let body = text(setup, "body");
        let (mut sets, mut entering, mut loads) = (Vec::new(), Vec::new(), Vec::new());
        for (row, number) in rows(setup, HEATED).into_iter().zip(1..) {
            let (on, name, set) = (faces_of(row), format!("{HEAT}{number}"), format!("heated_{number}"));
            let power = row.get("power").and_then(Value::as_f64).ok_or("How many watts enter is missing.")?;
            let areas: Vec<f64> = on.iter().map(|face| area(design, body, face)).collect::<Result<_, _>>()?;
            let flux = json!({"value": power / areas.iter().sum::<f64>(), "unit": "W/m²"});
            entering.push(("model.load.create", json!({"name": name, "type": "surface_flux", "set": set, "flux": flux})));
            sets.push((set, on));
            loads.push(name);
        }
        let all = design.body(body).map(|shape| shape.faces()).unwrap_or_default();
        let heated = |name: &str| sets.iter().any(|(_, faces)| faces.contains(&name));
        let cooled = all.iter().map(|f| f.name.as_str()).filter(|name| !heated(name)).collect();
        sets.push(("cooled".to_owned(), cooled));
        let film = coefficient(setup);
        let mut out = vec![mesh(design, setup)];
        out.extend(part(setup, &sets));
        out.extend(entering);
        for (step, times) in [(LESS, 0.5), (MORE, 2.0), (STEP, 1.0)] {
            let film = json!({"value": film * times, "unit": "W/(m²·K)"});
            let acting: Vec<&str> = loads.iter().map(String::as_str).chain([step]).collect();
            out.extend([
                ("model.load.create", json!({"name": step, "type": "convection", "set": "cooled", "film": film, "sink": setup.get("air")})),
                ("model.step.create", json!({"name": step, "procedure": {"type": "heat_transfer"}, "loads": acting})),
                ("solve.heat", json!({"step": step})),
            ]);
        }
        Ok(out)
    }

    fn results(&self, session: &Session, setup: &Map<String, Value>) -> Result<Shown, String> {
        let hottest = |step: &str| -> Result<f64, String> {
            let result = session.result(step).ok_or("The solve gave no result.")?;
            let values = session.field_values(result, ResultField::Temperature, Pick::default()).map_err(|e| e.to_string())?;
            let highest = values.into_iter().filter(|v| v.is_finite()).max_by(f64::total_cmp).ok_or("The solve gave no temperature.")?;
            Ok(ResultField::Temperature.shown(result, highest, session.units()))
        };
        let unit = session.result(STEP).and_then(|result| ResultField::Temperature.unit(result, session.units()));
        let supplied = match session.result(STEP).map(|result| result.kind()) {
            // What enters by the heated faces. The result's own total has what the air takes away in it, so
            // it is nothing once the part gets no warmer.
            Some(Kind::Heat(result)) => {
                let entered: Vec<f64> = result.loads.iter().filter(|load| load.name.starts_with(HEAT)).map(|load| load.heat).collect();
                if entered.is_empty() {
                    return Err("The solve does not say how much heat entered.".into());
                }
                entered.iter().sum()
            }
            _ => return Err("The solve gave no temperatures.".into()),
        };
        let number = |id: &str, label: &str, value: f64, unit: Option<String>| Number { id: id.into(), label: label.into(), value, unit };
        Ok(Shown {
            step: STEP,
            body: text(setup, "body").to_owned(),
            fields: vec![Show::new("temperature", ResultField::Temperature)],
            numbers: vec![
                number("hottest_with_half_the_cooling", "Hottest with half the cooling", hottest(LESS)?, unit.clone()),
                number("hottest_with_twice_the_cooling", "Hottest with twice the cooling", hottest(MORE)?, unit),
                number("cooling_coefficient", "Cooling used", coefficient(setup), Some("W/(m²·K)".into())),
                number("heat_supplied", "Heat supplied", supplied, Some("W".into())),
            ],
            note: Some("The cooling by air is an assumed number, not calculated. Radiation is not counted.".into()),
            air: AirSide::default(),
        })
    }
}
