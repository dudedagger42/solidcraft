//! What can be simulated. To add one: a file in this folder with a type that implements
//! [`Simulation`], and its line in [`SIMULATIONS`]. Nothing else names a simulation.
use std::sync::Arc;

use fieldcraft_library::engine::Session;
use fieldcraft_library::engine::results::Field as ResultField;
use fieldcraft_library::geometry::tagged_mesh::TaggedSurface;
use serde_json::{Map, Value, json};

use crate::schema::{self, Dim, Field, Side3, Variant};
use crate::{Design, Number, Outcome, Study, task};

pub(crate) use air::settled;

mod air;
mod airflow;
mod duct;
mod heat;
mod static_stress;
mod vibration;

/// Every simulation offered, the default first.
pub static SIMULATIONS: &[&dyn Simulation] = &[&static_stress::StaticStress, &heat::Heat, &vibration::Vibration, &airflow::Airflow, &duct::Duct];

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
    /// Turns what `given` holds in the words of an earlier form, which took one face where there is a
    /// list of rows today, into those of [`Self::form`]. `setup` is the setup it is given to, empty when
    /// `given` is a whole one.
    fn renew(&self, _given: &mut Map<String, Value>, _setup: &Map<String, Value>) -> Result<(), String> {
        Ok(())
    }
    /// What the form cannot see: a face the design no longer has, say. Asked once the form has
    /// no problems.
    fn missing(&self, design: &Design, setup: &Map<String, Value>) -> Vec<String>;
    /// The names of the bodies it needs: the design it is given to solve has these alone.
    fn bodies(&self, setup: &Map<String, Value>) -> Vec<String>;
    /// The setup as FieldCraft's commands, the solve last. They are all a solve runs, and all
    /// FieldCraft's own app needs to have the same study.
    fn steps(&self, design: &Design, setup: &Map<String, Value>) -> Result<Vec<Step>, String>;
    /// Surfaces its commands name beside the bodies: a wall around the air in a duct.
    fn surfaces(&self, _design: &Design, _setup: &Map<String, Value>) -> Result<Vec<Arc<TaggedSurface>>, String> {
        Ok(Vec::new())
    }
    /// What to show once they ran.
    fn results(&self, session: &Session, setup: &Map<String, Value>) -> Result<Shown, String>;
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
    pub fields: Vec<Show>,
    /// What it answers beside the fields.
    pub numbers: Vec<Number>,
    /// What to know before trusting it, in a sentence.
    pub note: Option<String>,
    /// Where the air is, for a simulation of air.
    pub air: AirSide,
}

/// On which side of the body's faces the air is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AirSide {
    #[default]
    Outside,
    /// The body is the air.
    Inside,
}

/// A field to show.
pub struct Show {
    /// Its name for a program: `stress`.
    pub id: String,
    pub field: ResultField,
    /// The mode it is of, from 1; 0 for a result without modes.
    pub mode: usize,
    /// In place of the field's own title.
    pub title: Option<String>,
    /// For a closer look: listed after the results most people want.
    pub more: bool,
}

impl Show {
    fn new(id: &str, field: ResultField) -> Self {
        Self { id: id.to_owned(), field, mode: 0, title: None, more: false }
    }

    fn more(id: &str, field: ResultField) -> Self {
        Self { more: true, ..Self::new(id, field) }
    }
}

/// All the commands of `study`, its units first: a bare number is in the units of the model.
pub(crate) fn steps(study: &Study, design: &Design) -> Result<Vec<Step>, String> {
    let simulation = find(&study.simulation).ok_or_else(|| task::unknown(&study.simulation))?;
    let mut steps = vec![("model.units", json!({"system": study.units}))];
    steps.extend(simulation.steps(design, &study.setup)?);
    Ok(steps)
}

/// Solve `study` on `design`. Runs in the worker; the commands report progress by themselves.
pub(crate) fn solve(study: &Study, design: Arc<Design>) -> Result<Outcome, String> {
    let simulation = find(&study.simulation).ok_or_else(|| task::unknown(&study.simulation))?;
    let steps = steps(study, &design)?;
    let mut session = Session::default();
    session.surfaces = simulation.surfaces(&design, &study.setup)?;
    session.design = Some(design);
    let mut warnings: Vec<String> = Vec::new();
    for (command, params) in steps {
        let reply = session.execute(command, &params).map_err(|e| e.to_string())?;
        if reply.get("execution").is_some_and(|how| how != "completed") {
            return Err("The air did not settle: its numbers ran away. Choose a finer detail or slower air.".into());
        }
        // The same doubt about each of several solves is said once.
        for warning in reply.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            let Some(warning) = air::plainly(warning) else { continue };
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
    }
    let outcome = Outcome::read(&session, simulation.results(&session, &study.setup)?)?;
    Ok(Outcome { warnings, ..outcome })
}

// ---- What several of them need ----

fn text<'a>(setup: &'a Map<String, Value>, key: &str) -> &'a str {
    setup.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The rows of the list under `key`: each is some faces with what is done to them.
fn rows<'a>(setup: &'a Map<String, Value>, key: &str) -> Vec<&'a Map<String, Value>> {
    setup.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object).collect()
}

/// The faces of a row.
fn faces_of(row: &Map<String, Value>) -> Vec<&str> {
    row.get("faces").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect()
}

/// How an earlier form named one face and what was done to it, and the list that is now.
struct Earlier {
    face: &'static str,
    amount: Option<&'static str>,
    list: &'static str,
    /// The kind of the list's rows it is.
    kind: Option<&'static str>,
}

/// The one face a part was held at.
const FIXED: Earlier = Earlier { face: "fixed", amount: None, list: SUPPORTS, kind: Some("fixed") };

impl Earlier {
    /// For [`Simulation::renew`]: the one face and its amount become a list of one row. One of the two
    /// alone changes the row there is.
    fn renew(&self, given: &mut Map<String, Value>, setup: &Map<String, Value>) -> Result<(), String> {
        // Where the list kept the face's key, only a name there is of the earlier form.
        let named = self.face != self.list || given.get(self.face).is_some_and(Value::is_string);
        let face = if named { given.remove(self.face) } else { None };
        let amount = self.amount.and_then(|key| given.remove(key));
        if face.is_none() && amount.is_none() {
            return Ok(());
        }
        let list = self.list;
        if given.contains_key(list) {
            let old = [Some(self.face).filter(|face| *face != list), self.amount].into_iter().flatten().collect::<Vec<_>>().join(" and ");
            return Err(format!("`{list}` is a list of rows, each with its faces: give everything in it, without {old} beside it"));
        }
        let before = rows(setup, list);
        let whole = face.is_some() && (amount.is_some() || self.amount.is_none());
        if !whole && before.len() > 1 {
            return Err(format!("`{list}` has {} rows: give the whole list", before.len()));
        }
        let mut row = before.first().filter(|_| !whole).map(|row| (*row).clone()).unwrap_or_default();
        if row.get("kind").and_then(Value::as_str) != self.kind {
            row.retain(|key, _| key == "faces");
        }
        let faces = face.map(|face| if face.is_null() { face } else { json!([face]) });
        for (key, value) in [("faces", faces), (self.amount.unwrap_or_default(), amount)] {
            match value {
                None => {}
                Some(Value::Null) => {
                    row.remove(key);
                }
                Some(value) => {
                    row.insert(key.to_owned(), value);
                }
            }
        }
        row.remove("kind");
        let empty = row.is_empty();
        if let Some(kind) = self.kind {
            row.insert("kind".to_owned(), kind.into());
        }
        given.insert(list.to_owned(), if empty { Value::Null } else { json!([row]) });
        Ok(())
    }
}

/// The names that are in `faces` more than once, each once.
fn repeated<'a>(faces: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    for (i, face) in faces.iter().enumerate() {
        if faces.iter().skip(i + 1).any(|other| other == face) && !out.contains(face) {
            out.push(*face);
        }
    }
    out
}

/// Why the setup's body or one of `faces`, each with what it is for, cannot be used.
fn gone(design: &Design, setup: &Map<String, Value>, faces: &[(&str, &str)]) -> Vec<String> {
    let body = text(setup, "body");
    let Some(shape) = design.body(body) else { return vec![format!("The design has no body called {body}.")] };
    let mut out = Vec::new();
    for (i, (what, face)) in faces.iter().enumerate() {
        // Said once of a face that is named twice.
        if faces.iter().take(i).any(|before| before == &(*what, *face)) {
            continue;
        }
        match shape.faces().iter().filter(|f| f.name == *face).count() {
            0 => out.push(format!("The {what} face {face} is no longer on {body}. Pick it again.")),
            1 => {}
            n => out.push(format!("{n} faces of {body} are called {face}, so the {what} face is not clear. Pick another.")),
        }
    }
    out
}

/// How finely a body is divided: the choice for a program, for a person, and the size of its cells
/// as a share of the normal size.
pub const DETAIL: [(&str, &str, f64); 3] = [("rough", "Rough", 1.5), ("normal", "Normal", 1.0), ("fine", "Fine", 2.0 / 3.0)];
const DETAIL_CHOICES: &[(&str, &str)] = &[(DETAIL[0].0, DETAIL[0].1), (DETAIL[1].0, DETAIL[1].1), (DETAIL[2].0, DETAIL[2].1)];
/// Cells along the diagonal of a body's box when no size is given: FieldCraft's own default, of the
/// grid and of the mesh of tetrahedra.
const NORMAL_CELLS: f64 = 20.0;

const fn detail() -> Field {
    schema::choice("detail", "Detail", DETAIL_CHOICES)
        .help("How small the pieces are that the part is divided in. Finer is more accurate and takes several times as long.")
        .def("\"normal\"")
}

/// The most rows a list takes, and the most faces a row does: more are a mistake.
const MOST: usize = 100;

/// The key of a row's name.
pub const ROW_NAME: &str = "name";

/// A name of one's own for a row; without one it is called by its kind and number.
const fn row_name() -> Field {
    schema::text(ROW_NAME, "Name").hint("its kind and number")
}

/// The faces a row of a list is about.
const fn faces(help: &'static str) -> Field {
    const FACE: &Field = &schema::topology("", "Face", Side3::Face, "body").req();
    schema::non_empty_list("faces", "Faces", FACE, MOST).help(help).req()
}

/// The key of the list of supports. Every simulation of a part that is held has it, so what holds the
/// part stays when another one is chosen.
pub const SUPPORTS: &str = "supports";

/// Where a part is held. A kind of support added here works wherever a part is held, once
/// [`held_by`] makes its command.
const fn supports() -> Field {
    const KINDS: &[Variant] = &[schema::variant("fixed", "Fixed", &[])];
    const ROW: &[Field] = &[faces("These faces cannot move or turn."), schema::tagged("", "Kind", "kind", KINDS).def("\"fixed\"").req(), row_name()];
    schema::rows_up_to(SUPPORTS, "Supports", ROW, MOST).help("Where the part is held.").req().non_empty()
}

/// All faces of the supports.
fn held_faces(setup: &Map<String, Value>) -> Vec<&str> {
    rows(setup, SUPPORTS).into_iter().flat_map(faces_of).collect()
}

/// What is wrong with the supports beside [`gone`].
fn held(setup: &Map<String, Value>) -> Vec<String> {
    let mut out = open_rows(setup, SUPPORTS, "Supports");
    out.extend(repeated(&held_faces(setup)).iter().map(|face| format!("{face} is fixed twice. Take it out once.")));
    out
}

/// The rows under `key` that have no face. The form sees those without the list of them.
fn open_rows(setup: &Map<String, Value>, key: &str, label: &str) -> Vec<String> {
    let open = rows(setup, key).into_iter().zip(1..).filter(|(row, _)| faces_of(row).is_empty());
    open.map(|(_, number)| format!("{label}, number {number}: pick at least one face.")).collect()
}

/// The sets of faces of the supports, for [`part`], and the commands that hold them, with their names.
fn held_by(setup: &Map<String, Value>) -> (Vec<(String, Vec<&str>)>, Vec<Step>, Vec<String>) {
    let (mut sets, mut steps, mut all) = (Vec::new(), Vec::new(), Vec::new());
    for (row, number) in rows(setup, SUPPORTS).into_iter().zip(1..) {
        let name = format!("support_{number}");
        sets.push((name.clone(), faces_of(row)));
        steps.push(("model.boundary_condition.create", json!({"name": name, "type": text(row, "kind"), "target": {"set": name}})));
        all.push(name);
    }
    (sets, steps, all)
}

const fn own_size() -> Field {
    schema::above_zero("size", "Own size", Dim::Length).help("The size of the pieces, in place of the detail's.").hint("that of the detail")
}

/// The size of the cells the setup's body is divided in, in mm: about, as they are smaller at thin
/// and round places. `None` without a body or for a setup that has no such choice.
pub fn cell_size(design: &Design, setup: &Map<String, Value>) -> Option<f64> {
    if let Some(own) = setup.get("size").filter(|v| !v.is_null()) {
        return own.as_f64();
    }
    let share = DETAIL.iter().find(|(id, ..)| *id == text(setup, "detail")).map_or(1.0, |d| d.2);
    Some(design.body(text(setup, "body"))?.size().ok()? / NORMAL_CELLS * share)
}

/// The size to solve with; `None` leaves the normal one to FieldCraft.
fn asked_size(design: &Design, setup: &Map<String, Value>) -> Option<Value> {
    match setup.get("size").filter(|v| !v.is_null()) {
        Some(own) => Some(own.clone()),
        None if matches!(text(setup, "detail"), "" | "normal") => None,
        None => cell_size(design, setup).map(Value::from),
    }
}

/// A mesh of tetrahedra for the body, as fine as the setup asks.
fn mesh(design: &Design, setup: &Map<String, Value>) -> Step {
    let mut mesh = json!({"body": text(setup, "body"), "order": "quadratic"});
    if let Some(size) = asked_size(design, setup) {
        mesh["size"] = size;
    }
    ("mesh.tet.generate", mesh)
}

/// The body all of the setup's material, and a set of its faces for each of `sets`.
fn part(setup: &Map<String, Value>, sets: &[(String, Vec<&str>)]) -> Vec<Step> {
    let body = text(setup, "body");
    let mut out = vec![
        ("model.material.library.add", json!({"entry": text(setup, "material"), "name": "Material"})),
        ("model.set.create", json!({"name": "part", "geometry": [{"body": body}]})),
        ("model.section.create", json!({"name": "part", "set": "part", "material": "Material", "kind": {"type": "solid"}})),
    ];
    for (name, faces) in sets {
        let faces: Vec<Value> = faces.iter().map(|face| json!({"body": body, "face": face})).collect();
        out.push(("model.set.create", json!({"name": name, "geometry": faces})));
    }
    out
}
