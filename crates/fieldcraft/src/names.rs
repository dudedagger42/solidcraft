//! Names a person gave and the codes the solver gets in their place. A body may be called `Kühlkörper
//! (2)` and two of its faces alike; the solver sees `Body_1` and `Body_1_Face_3`, and what it says is
//! turned back.
use fieldcraft_library::engine::schema::{Collection, Kind};
use fieldcraft_library::geometry::BodyData;
use serde_json::{Map, Value};

use crate::schema::Field;
use crate::{Study, find};

/// The codes with the names they stand for, the longest code first.
pub(crate) struct Names(Vec<(String, String)>);

fn body_code(body: usize) -> String {
    format!("Body_{}", body + 1)
}

fn face_code(body: usize, face: usize) -> String {
    format!("Body_{}_Face_{}", body + 1, face + 1)
}

/// Puts the codes in the place of the names in `value`, which is `field`'s in `setup`: a name by
/// itself, in a list or in the entries of one.
fn code_in(field: &Field, value: &mut Value, setup: &Map<String, Value>, bodies: &[BodyData]) {
    let place = |name: &str| bodies.iter().position(|b| b.name == name);
    let code = match (field.kind, &mut *value) {
        (Kind::Ref(Collection::Body), Value::String(name)) => place(name).map(body_code),
        (Kind::Topology { body_key, .. }, Value::String(name)) => setup.get(body_key).and_then(Value::as_str).and_then(place).and_then(|b| {
            let face = bodies.get(b)?.faces.iter().position(|(face, _)| *face == *name)?;
            Some(face_code(b, face))
        }),
        (Kind::List { item, .. }, Value::Array(list)) => {
            list.iter_mut().for_each(|value| code_in(item, value, setup, bodies));
            None
        }
        (Kind::Rows { fields, .. }, Value::Array(rows)) => {
            for row in rows.iter_mut().filter_map(Value::as_object_mut) {
                for field in fields {
                    if let Some(value) = row.get_mut(field.key) {
                        code_in(field, value, setup, bodies);
                    }
                }
            }
            None
        }
        _ => None,
    };
    if let Some(code) = code {
        *value = Value::String(code);
    }
}

impl Names {
    /// Gives the bodies and their faces codes, in the setup as well.
    pub fn code(study: &mut Study, bodies: &mut [BodyData]) -> Self {
        let form = find(&study.simulation).map(|simulation| simulation.form()).unwrap_or_default();
        let given = study.setup.clone();
        for field in form {
            if let Some(value) = study.setup.get_mut(field.key) {
                code_in(field, value, &given, bodies);
            }
        }
        let names = Self::of(bodies);
        for (b, body) in bodies.iter_mut().enumerate() {
            body.name = body_code(b);
            body.faces.iter_mut().enumerate().for_each(|(f, (face, _))| *face = face_code(b, f));
        }
        names
    }

    /// The codes `bodies` get, with the names they have.
    pub fn of(bodies: &[BodyData]) -> Self {
        let mut names = Vec::new();
        for (b, body) in bodies.iter().enumerate() {
            names.push((body_code(b), body.name.clone()));
            names.extend(body.faces.iter().enumerate().map(|(f, (face, _))| (face_code(b, f), face.clone())));
        }
        names.sort_by_key(|(code, _)| std::cmp::Reverse(code.len()));
        Self(names)
    }

    /// `text` with the names in place of their codes. Read once from the left, so a name that looks
    /// like a code stays as it is.
    pub fn back(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let code = self.0.iter().find_map(|(code, name)| Some((name, rest.strip_prefix(code.as_str())?)));
            if let Some((name, after)) = code {
                out.push_str(name);
                rest = after;
            } else {
                out.push(first);
                rest = rest.get(first.len_utf8()..).unwrap_or_default();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use fieldcraft_library::model::check_name;
    use serde_json::json;

    use super::*;
    use crate::{Design, SIMULATIONS, Task, hand_over, simulations};

    const BODY: &str = "Kühlkörper groß (2)";
    const HEATED: &str = "Unten, für Body_1";
    const TWICE: &str = "Seite außen";

    /// A cube of 20 mm whose body and faces have the names of a person, two faces the same one.
    fn cube() -> Design {
        solidcraft_engine_app::install();
        let mut session = solidcraft_engine::Session::default();
        session.execute("solid.box", &json!({"length": 20, "width": 20, "height": 20, "body_name": "Cube"})).unwrap();
        let design = hand_over(&session.doc, &session.model).unwrap();
        let shape = design.body("Cube").unwrap();
        let along = |name: &str, axis: usize| shape.face_centre(name).unwrap()[axis];
        let at = |axis: usize, end: f64| {
            let found = shape.faces().iter().position(|f| (along(&f.name, axis) - end).abs() < 1e-6);
            found.unwrap()
        };
        let ends = [0, 1].map(|end| {
            let xs = shape.faces().iter().map(|f| along(&f.name, 0));
            if end == 0 { xs.fold(f64::MAX, f64::min) } else { xs.fold(f64::MIN, f64::max) }
        });
        let (first, last) = (at(0, ends[0]), at(0, ends[1]));
        let mut data = design.body_data("Cube").unwrap().unwrap();
        data.name = BODY.into();
        let mut others = 0;
        for (f, (name, _)) in data.faces.iter_mut().enumerate() {
            *name = if f == first {
                HEATED.into()
            } else if f == last {
                "Oben".into()
            } else {
                others += 1;
                if others < 3 { TWICE.into() } else { format!("Rand {others}") }
            };
        }
        Design::from_bodies("Named", vec![data]).unwrap()
    }

    fn study(simulation: &dyn crate::Simulation) -> Study {
        let mut study = Study::new("study-1", simulation);
        let setup = json!({
            "body": BODY, "supports": [{"kind": "fixed", "faces": [HEATED]}],
            "loads": [{"kind": "force", "faces": ["Oben"], "force": [100, 0, 0]}, {"kind": "pressure", "faces": ["Rand 3"], "pressure": 1}],
            "heated": [{"faces": [HEATED], "power": 5}], "coefficient": 25,
            "material": if simulation.id() == "heat" { "Cu-ETP-R240" } else { "EN10025-S235" }, "inlet": HEATED, "outlet": "Oben",
            // Slow enough for the cells of a duct this small.
            "speed": 0.2,
        });
        for field in simulation.form() {
            if let Some(value) = setup.get(field.key) {
                study.setup.insert(field.key.into(), value.clone());
            }
        }
        study
    }

    /// Whatever a simulation creates, the solver takes its name; and no name of a person reaches it.
    #[test]
    fn the_solver_gets_codes_only() {
        let design = cube();
        for simulation in SIMULATIONS {
            let mut study = study(*simulation);
            assert_eq!(study.missing(&design), Vec::<String>::new(), "{}", simulation.id());
            let mut bodies = vec![design.body_data(BODY).unwrap().unwrap()];
            Names::code(&mut study, &mut bodies);
            let coded = Design::from_bodies("Study", bodies).unwrap();
            for (command, params) in simulations::steps(&study, &coded).unwrap() {
                if let Some(name) = params.get("name") {
                    check_name(command, name.as_str().unwrap()).unwrap();
                }
                let said = params.to_string();
                for name in [BODY, HEATED, TWICE, "Oben", "Rand"] {
                    assert!(!said.contains(name), "{command} {said}");
                }
            }
        }
    }

    /// All five other faces cool the cube, the two called alike as well: the rise is P / (h A).
    #[test]
    fn a_part_with_a_persons_names_is_solved_and_keeps_them() {
        let heat = find("heat").unwrap();
        let outcome = Task::new(study(heat), &cube()).unwrap().solve().unwrap();
        assert_eq!(outcome.body, BODY);
        let rise = outcome.fields[0].highest.value - 20.0;
        let expected = 5.0 / (25.0 * 5.0 * 0.02 * 0.02);
        assert!((rise - expected).abs() < 0.02 * expected, "{rise}, not {expected}");
    }

    #[test]
    fn what_the_solver_says_has_the_names_again() {
        let mut study = study(find("heat").unwrap());
        let faces = (1..=12).map(|f| (if f == 1 { HEATED.to_owned() } else { format!("Rand {f}") }, true)).collect();
        let names = Names::code(&mut study, &mut [BodyData { name: BODY.into(), faces, brep: Vec::new() }]);
        assert_eq!((&study.setup["body"], &study.setup["heated"][0]["faces"][0]), (&json!("Body_1"), &json!("Body_1_Face_1")));
        assert_eq!(names.back("größer: `Body_1_Face_12` of Body_1"), format!("größer: `Rand 12` of {BODY}"));
        assert_eq!(names.back("Body_1_Face_1"), HEATED);
    }
}
