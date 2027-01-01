//! The study's panel: what is simulated, FieldCraft's own form for it, Solve, and what came out.
//! It knows no simulation by name: the form, the checks and the results come from
//! [`solidcraft_fieldcraft::Simulation`].
use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

use cad_geom::det::DetMath as _;
use serde_json::{Map, Value};
use solidcraft_fieldcraft::forms::{fields, form};
use solidcraft_fieldcraft::schema::{Collection, Field};
#[cfg(not(test))]
use solidcraft_fieldcraft::this_program;
use solidcraft_fieldcraft::{
    DETAIL, Design, DisplaySystem, Entity, GeometryRef, Job, Outcome, SIMULATIONS, SUPPORTS, Simulation, Stage, Study, Task, body_names, cell_size,
    find, schema, units,
};

use super::colours;
use super::faces::{self, Act, Slot, Takes, View, Wish};
use crate::ui_kit::{self, BackingTooltipExt as _};

/// A study being set up, solved and looked at.
#[derive(Default)]
pub(crate) struct Panel {
    study: Option<Study>,
    /// Counts the forms opened, so no widget state goes from one to the next.
    opened: u64,
    touched: BTreeSet<String>,
    /// Solve was pressed on an unfinished setup: every problem shows.
    attempted: bool,
    /// Text in a field that is not a value yet. The setup still has the value before it, so Solve waits.
    unfinished: bool,
    /// The row that takes the next face clicked in the view.
    waiting: Option<Slot>,
    /// The row whose fields are open. The others are one line each.
    unfolded: Option<Slot>,
    /// The size of the cells is typed in, not chosen by the detail.
    own_size: bool,
    known: faces::Known,
    job: Option<Running>,
    /// Counts the solves started, and how the last one that ended did.
    solves: u64,
    ended: Option<(u64, Result<(), String>)>,
    problem: Option<String>,
    /// The design when the panel was last drawn.
    seen: Weak<Design>,
    solved: Option<Solved>,
    given: u64,
    /// The design before it was rebuilt, or why it could not be handed over: whether the setup's faces are still
    /// the same ones is looked at when the rebuilt one is handed over.
    before: Option<Result<Arc<Design>, String>>,
}

/// The window's tests are no program that can be the solver: one of them is.
#[cfg(test)]
fn this_program() -> std::io::Result<std::process::Command> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command.args(["--exact", "fieldcraft::tests::the_worker", "--ignored", "--nocapture"]);
    Ok(command)
}

#[cfg(test)]
impl Panel {
    /// The setup's fields, as if they were filled in; also those of the form with one face each.
    pub(super) fn fill(&mut self, fields: serde_json::Value) {
        let study = self.study.as_mut().expect("the workspace was opened");
        let mut given = fields.as_object().cloned().unwrap_or_default();
        find(&study.simulation).unwrap().renew(&mut given, &study.setup).unwrap();
        study.setup.extend(given);
    }

    /// As if the setup had been solved on `design` with this outcome.
    pub(super) fn solved_as(&mut self, outcome: Outcome, design: &Arc<Design>) {
        let study = self.study.clone().expect("the workspace was opened");
        self.solved = Some(Solved { outcome: Arc::new(outcome), study, design: design.clone(), field: 0 });
    }

    /// What it says when nothing came out.
    pub(super) fn state(&self) -> String {
        format!("solving: {}, problem: {:?}, solved: {}", self.job.is_some(), self.problem, self.solved.is_some())
    }
}

/// A solve under way, with what it is of.
struct Running {
    job: Job,
    study: Study,
    design: Arc<Design>,
}

/// A result, with what it is of.
struct Solved {
    outcome: Arc<Outcome>,
    study: Study,
    design: Arc<Design>,
    field: usize,
}

impl Panel {
    /// The result to colour the view with and the field chosen. `None` once the design or the setup
    /// is another one than was solved: old colours on a new shape would be wrong.
    pub(crate) fn shown(&self, design: &Arc<Design>) -> Option<(&Arc<Outcome>, usize)> {
        let solved = self.solved.as_ref().filter(|s| self.fits(s, design))?;
        Some((&solved.outcome, solved.field))
    }

    fn fits(&self, solved: &Solved, design: &Arc<Design>) -> bool {
        Arc::ptr_eq(&solved.design, design) && self.study.as_ref().is_some_and(|s| s.asks_the_same(&solved.study))
    }

    /// Ends a solve that runs. The setup and the last result stay.
    pub(super) fn stop(&mut self) {
        if self.job.take().is_some() {
            self.ended = Some((self.solves, Err("it was stopped".to_owned())));
        }
    }

    /// Whether there is a solve or a result, which are of the design as it was handed over.
    pub(super) fn busy(&self) -> bool {
        self.job.is_some() || self.solved.is_some()
    }

    /// Ends a solve that runs and lets go of the result: only the setup stays.
    pub(crate) fn rest(&mut self) {
        self.stop();
        (self.solved, self.problem) = (None, None);
    }

    /// Whether the setup names a face.
    pub(super) fn names_faces(&self) -> bool {
        self.study.as_ref().is_some_and(|study| self.form().iter().any(|field| faces::named(field, &study.setup).iter().any(|row| !row.is_empty())))
    }

    /// The design was rebuilt: the setup alone goes on. `before` is the design its faces were picked on.
    pub(super) fn go_on_with_rebuilt(&mut self, before: Option<Result<Arc<Design>, String>>) {
        self.rest();
        // Rebuilt again before it was looked at: its faces were picked on the first one.
        self.before = self.before.take().or(before);
    }

    /// The first time a rebuilt design is handed over: a face of the setup whose name another face has now counts as
    /// gone, so it is asked for again.
    pub(super) fn check_faces(&mut self, design: &Arc<Design>) {
        let Some(before) = self.before.take() else { return };
        let form = self.form();
        let Some(study) = self.study.as_mut() else { return };
        let body = study.setup.get("body").and_then(Value::as_str).unwrap_or_default().to_owned();
        let is_other = |name: &str| {
            let Some(now) = faces::index_of(design, &body, name) else { return false };
            let Ok(before) = &before else { return true };
            !faces::index_of(before, &body, name).is_some_and(|then| faces::is_same((before, then), (design, now), &body))
        };
        for field in form {
            faces::rename(field, &mut study.setup, |name| is_other(name).then(|| format!("{name} (before the rebuild)")));
        }
        // The form's text fields start again from the values.
        self.opened += 1;
    }

    /// Whether a solve runs.
    pub(super) fn solving(&self) -> bool {
        self.job.is_some()
    }

    /// How many solves gave a result.
    pub(super) fn results_given(&self) -> u64 {
        self.given
    }

    /// Takes what the solver sent since the last frame.
    pub(super) fn listen(&mut self) {
        let ended = match self.job.as_mut().map(|r| r.job.poll().clone()) {
            None | Some(Stage::Running { .. }) => return,
            Some(ended) => ended,
        };
        let Some(Running { study, design, .. }) = self.job.take() else { return };
        let how = match ended {
            Stage::Done(outcome) => {
                self.solved = Some(Solved { outcome: Arc::new(*outcome), study, design, field: 0 });
                self.given += 1;
                Ok(())
            }
            Stage::Failed(why) => {
                self.problem = Some(why.clone());
                Err(why)
            }
            Stage::Stopped | Stage::Running { .. } => Err("it was stopped".to_owned()),
        };
        self.ended = Some((self.solves, how));
    }

    /// Starts to solve the setup, which has nothing missing. `wake` is called at each piece of news.
    fn solve(&mut self, design: &Arc<Design>, wake: impl Fn() + Send + 'static) -> Result<(), String> {
        let Some(study) = self.study.clone() else { return Ok(()) };
        self.problem = None;
        let task = {
            let (study, design) = (study.clone(), design.clone());
            move || Task::new(study, &design)
        };
        let started = this_program().map_err(|e| e.to_string()).and_then(|program| Job::start(task, program, wake));
        match started {
            Ok(job) => {
                self.solves += 1;
                self.job = Some(Running { job, study, design: design.clone() });
                Ok(())
            }
            Err(why) => {
                self.problem = Some(why.clone());
                Err(why)
            }
        }
    }

    // ---- The same for a program (`super::commands`) ----

    /// Sets the setup's fields to those of `fields` (`null` takes one out), of `simulation` or of the
    /// one that is set up. Nothing is changed when it is refused.
    pub(super) fn set(&mut self, simulation: Option<&str>, fields: &Map<String, Value>) -> Result<(), String> {
        if self.job.is_some() {
            return Err("a solve runs; wait for it or call fieldcraft.stop".to_owned());
        }
        let current = self.study.as_ref().map(|s| s.simulation.as_str());
        let id = simulation.or(current).ok_or("say which simulation; fieldcraft.simulations lists them")?;
        let chosen = find(id).ok_or_else(|| format!("there is no simulation {id}; fieldcraft.simulations lists them"))?;
        // A program may still name one face where there is a list today.
        let mut fields = fields.clone();
        let none = Map::new();
        let before = self.study.as_ref().filter(|_| current == Some(id)).map_or(&none, |study| &study.setup);
        chosen.renew(&mut fields, before)?;
        if let Some((key, known)) = schema::unknown_key(chosen.form(), &Value::Object(fields.clone())) {
            return Err(format!("{id} has no field {key}; it has {}", known.join(", ")));
        }
        if current != Some(id) {
            self.choose(chosen);
        }
        let Some(study) = self.study.as_mut() else { return Ok(()) };
        for (key, value) in fields {
            if value.is_null() {
                study.setup.remove(&key);
            } else {
                study.setup.insert(key, value);
            }
        }
        if let Value::Object(setup) = schema::prefill(chosen.form(), &Value::Object(study.setup.clone())) {
            study.setup = setup;
        }
        // The form's text fields start again from the values.
        self.opened += 1;
        (self.attempted, self.unfinished, self.problem) = (false, false, None);
        (self.waiting, self.unfolded, self.own_size) = (None, None, false);
        Ok(())
    }

    /// Starts to solve; the solve's number, for [`Self::how_ended`].
    pub(super) fn start(&mut self, design: &Arc<Design>) -> Result<u64, String> {
        if self.job.is_some() {
            return Err("a solve runs already; wait for it or call fieldcraft.stop".to_owned());
        }
        let study = self.study.as_ref().ok_or("nothing is set up; use fieldcraft.set, or give the simulation and its setup here")?;
        let missing = study.missing(design);
        if !missing.is_empty() {
            return Err(format!("not ready: {}", missing.join(" ")));
        }
        self.solve(design, || ())?;
        Ok(self.solves)
    }

    /// How solve number `solve` ended; `None` while it runs.
    pub(super) fn how_ended(&self, solve: u64) -> Option<Result<(), String>> {
        match &self.ended {
            Some((ended, how)) if *ended == solve => Some(how.clone()),
            _ if self.job.is_some() && self.solves == solve => None,
            _ => Some(Err("another solve took its place".to_owned())),
        }
    }

    pub(super) fn study(&self) -> Option<&Study> {
        self.study.as_ref()
    }

    pub(super) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// What a solve that runs does now, and the share done.
    pub(super) fn progress(&mut self) -> Option<(String, Option<f32>)> {
        match self.job.as_mut()?.job.poll() {
            Stage::Running { doing, share } => Some((doing.clone(), *share)),
            _ => Some((String::new(), None)),
        }
    }

    /// The last result, and whether it is of `design` and the setup as they are now.
    pub(super) fn result(&self, design: &Arc<Design>) -> Option<(&Arc<Outcome>, &Study, bool)> {
        self.solved.as_ref().map(|s| (&s.outcome, &s.study, self.fits(s, design)))
    }

    /// Chooses the field that is shown.
    pub(super) fn show_field(&mut self, field: usize) {
        if let Some(solved) = &mut self.solved {
            solved.field = field;
        }
    }

    /// Shows the field with this id.
    pub(super) fn show_field_called(&mut self, id: &str) {
        if let Some(solved) = &mut self.solved
            && let Some(index) = solved.outcome.fields.iter().position(|field| field.id == id)
        {
            solved.field = index;
        }
    }

    /// Something is set up from the start, so the ribbon's buttons have a study to work on.
    pub(super) fn begin(&mut self) {
        if self.study.is_none()
            && let Some(simulation) = SIMULATIONS.first()
        {
            self.choose(*simulation);
        }
    }

    /// Sets up `simulation`, unless it is the one set up.
    pub(super) fn pick(&mut self, simulation: &dyn Simulation) {
        if self.job.is_none() && self.study.as_ref().is_none_or(|study| study.simulation != simulation.id()) {
            self.choose(simulation);
        }
    }

    /// The form of what is set up.
    fn form(&self) -> &'static [Field] {
        self.study.as_ref().and_then(|study| find(&study.simulation)).map(Simulation::form).unwrap_or_default()
    }

    /// Puts the faces picked in the view in row `row` of the setup's field `key`; the first one where
    /// it takes one only. Faces of another body than the one set up take that body, and the faces of the
    /// one before go.
    fn take_faces(&mut self, key: &str, row: usize, picks: &[GeometryRef]) {
        let form = self.form();
        let Some(field) = form.iter().find(|field| field.key == key) else { return };
        let Some(study) = self.study.as_mut().filter(|_| self.job.is_none()) else { return };
        let Some(body) = picks.first().map(|face| face.body.as_str()) else { return };
        let mut row = row;
        if study.setup.get("body").and_then(Value::as_str) != Some(body) {
            form.iter().for_each(|field| faces::clear(field, &mut study.setup));
            study.setup.insert("body".to_owned(), body.into());
            // Rows that were their faces alone are gone.
            row = row.min(faces::named(field, &study.setup).len());
        }
        let most = if matches!(faces::takes(field), Some(Takes::One)) { 1 } else { usize::MAX };
        for face in picks.iter().filter(|face| face.body == body).take(most) {
            if let Entity::Face(name) = &face.entity {
                faces::put(field, &mut study.setup, row, name);
            }
        }
        // Open for its size, and for more faces.
        self.unfolded = Some(Slot { key: field.key, row });
        // The form's text fields start again from the values.
        self.opened += 1;
        (self.unfinished, self.problem, self.waiting) = (false, None, None);
    }

    /// Puts the faces picked in the view where the next ones of the field `key` go: in a row that has
    /// none yet, or in one of their own. Faces that have a place already stay there, and the row waits
    /// for others. Returns what to select then: the faces of that row.
    pub(super) fn add_faces(&mut self, design: &Design, key: &str, picks: &[GeometryRef]) -> Option<Vec<faces::Face>> {
        let study = self.study.as_ref().filter(|_| self.job.is_none())?;
        let field = self.form().iter().find(|field| field.key == key)?;
        let rows = faces::named(field, &study.setup);
        let one = matches!(faces::takes(field), Some(Takes::One));
        let row = if one { 0 } else { rows.iter().position(Vec::is_empty).unwrap_or(rows.len()) };
        let new = self.unused(picks);
        if new.is_empty() {
            let place = Some(Slot { key: field.key, row });
            (self.waiting, self.unfolded, self.problem) = (place, place, None);
        } else {
            self.take_faces(key, row, &new);
        }
        Some(self.active_faces(design))
    }

    /// The names of the faces in this row.
    fn faces_named_at(&self, place: Slot) -> Vec<String> {
        let Some(study) = &self.study else { return Vec::new() };
        let field = self.form().iter().find(|field| field.key == place.key);
        field.and_then(|field| faces::named(field, &study.setup).into_iter().nth(place.row)).unwrap_or_default()
    }

    /// The faces in this row, as the view has them.
    fn faces_at(&self, design: &Design, place: Slot) -> Vec<faces::Face> {
        let body = self.study.as_ref().and_then(|study| study.setup.get("body")).and_then(Value::as_str).unwrap_or_default();
        faces::places(design, body, &self.faces_named_at(place))
    }

    /// The faces of the row that is open.
    fn active_faces(&self, design: &Design) -> Vec<faces::Face> {
        self.unfolded.map(|place| self.faces_at(design, place)).unwrap_or_default()
    }

    /// What the row is called that has one of `picks`, when it is another one than `place`.
    fn has_already(&self, place: Slot, picks: &[GeometryRef]) -> Option<String> {
        let study = self.study.as_ref()?;
        let own = self.faces_named_at(place);
        let named = |face: &GeometryRef| if let Entity::Face(name) = &face.entity { Some(name.clone()) } else { None };
        let name = picks.iter().filter_map(named).find(|name| !own.contains(name))?;
        self.form().iter().find_map(|field| {
            let row = faces::named(field, &study.setup).iter().position(|names| names.contains(&name))?;
            Some(match faces::takes(field) {
                Some(Takes::Rows(fields, _)) => faces::title(field, fields, &faces::rows(field, &study.setup), row),
                _ => field.label.to_owned(),
            })
        })
    }

    /// The faces picked in the view that the setup does not name yet, in whatever field.
    fn unused(&self, picks: &[GeometryRef]) -> Vec<GeometryRef> {
        let Some(study) = &self.study else { return Vec::new() };
        let named: Vec<String> = self.form().iter().flat_map(|field| faces::named(field, &study.setup)).flatten().collect();
        let body = study.setup.get("body").and_then(Value::as_str);
        let used = |face: &&GeometryRef| body == Some(face.body.as_str()) && matches!(&face.entity, Entity::Face(name) if named.contains(name));
        picks.iter().filter(|face| !used(face)).cloned().collect()
    }

    /// Begins a study of `simulation`, with what the one before it has in common: the body and what
    /// holds it.
    fn choose(&mut self, simulation: &dyn Simulation) {
        self.opened += 1;
        let mut study = Study::new(format!("study-{}", self.opened), simulation);
        for key in ["body", SUPPORTS] {
            let before = self.study.as_ref().and_then(|s| s.setup.get(key));
            if let Some(value) = before.filter(|_| simulation.form().iter().any(|field| field.key == key)) {
                study.setup.insert(key.to_owned(), value.clone());
            }
        }
        self.study = Some(study);
        // The result was of another simulation.
        self.solved = None;
        (self.attempted, self.unfinished, self.problem) = (false, false, None);
        (self.waiting, self.unfolded, self.own_size) = (None, None, false);
        self.touched.clear();
    }

    /// Draws the panel. `design` is the open design handed over, or why it could not be.
    /// Returns what it wants of the view.
    pub(super) fn show(&mut self, ui: &mut egui::Ui, design: Result<&Arc<Design>, &str>, view: &View) -> Wish {
        self.listen();
        let design = match design {
            Ok(design) => design,
            Err(why) => {
                ui.label(why);
                return Wish::default();
            }
        };
        if !std::ptr::eq(self.seen.as_ptr(), Arc::as_ptr(design)) {
            // What was wrong was wrong with the design as it was.
            (self.seen, self.problem) = (Arc::downgrade(design), None);
        }
        let wish = self.setup(ui, design, view);
        ui.add_space(solidcraft_theme::Tokens::get().space_8);
        self.solve_row(ui, design);
        if let Some(problem) = &self.problem {
            ui.colored_label(solidcraft_theme::Tokens::get().error, problem);
        } else if self.job.is_none() {
            // What is still to do, before Solve is pressed.
            for missing in self.study.as_ref().map(|s| s.missing(design)).unwrap_or_default() {
                ui_kit::text(ui, &missing, ui_kit::Text::Note("fieldcraft:missing"));
            }
        }
        self.results(ui, design, view);
        wish
    }

    /// Which simulation, and its form. It rests while a solve runs. Faces and the detail have fields
    /// of their own here; the others are drawn as FieldCraft draws them.
    fn setup(&mut self, ui: &mut egui::Ui, design: &Arc<Design>, view: &View) -> Wish {
        let running = self.job.is_some();
        // Which one is the ribbon's choice; the first one to begin with.
        self.begin();
        let mut wish = Wish::default();
        if let Some(place) = self.waiting.filter(|_| !running) {
            let new = self.unused(&view.picks);
            if new.len() == 1 {
                self.take_faces(place.key, place.row, &new);
                wish.select = Some(self.active_faces(design));
            } else if let Some(row) = self.has_already(place, &view.picks).filter(|_| new.is_empty()) {
                // It has its place: said, and the view shows what this row has.
                self.problem = Some(tr!("fieldcraft.face_used", row = &row));
                wish.select = Some(self.active_faces(design));
            }
        }
        let Some(study) = self.study.as_mut() else { return wish };
        let Some(simulation) = find(&study.simulation) else { return wish };
        ui.horizontal(|ui| {
            if let Some(logo) = view.logo {
                let side = solidcraft_theme::Tokens::get().control_height;
                let (at, _) = ui.allocate_exact_size(egui::Vec2::splat(side), egui::Sense::hover());
                ui_kit::Icon::Texture(logo).paint_plain(ui.painter(), at, 1.0);
                crate::scenario::publish_rect("fieldcraft:logo", at);
            }
            let title = tr!("fieldcraft.quick_title", simulation = simulation.name());
            ui_kit::text(ui, &title, ui_kit::Text::Heading("fieldcraft:simulation"));
        });
        ui_kit::text(ui, simulation.about(), ui_kit::Text::Hint("fieldcraft:about"));
        ui_kit::text(ui, tr!("fieldcraft.quick_note"), ui_kit::Text::Note("fieldcraft:quick"));
        if super::ribbon::experimental(simulation.id()) {
            ui_kit::text(ui, tr!("fieldcraft.duct_note"), ui_kit::Text::Note("fieldcraft:experimental"));
        }
        let bodies = body_names(design);
        if let ([only], None) = (bodies.as_slice(), study.setup.get("body")) {
            study.setup.insert("body".to_owned(), only.as_str().into());
        }
        let problems = form::messages(simulation.form(), &study.setup);
        let units = units(study);
        let form = simulation.form();
        let sized = form.iter().any(|field| field.key == "size");
        let own_row = |field: &Field| faces::takes(field).is_some() || (sized && field.key == "detail");
        self.own_size |= study.setup.get("size").is_some_and(|size| !size.is_null());
        let salt = egui::Id::unique("fieldcraft:form").with(self.opened);
        let (mut touched, mut invalid, mut changed, mut act, mut unfold) = (Vec::new(), 0, false, None, None);
        ui.add_enabled_ui(!running, |ui| {
            let style = form::style(form::label_column(ui, form, &units, ui.available_width()));
            let names = |collection: Collection| if matches!(collection, Collection::Body) { bodies.clone() } else { Vec::new() };
            let around = Around { style: &style, units: &units, names: &names, touched: &self.touched, attempted: self.attempted };
            let mut at = 0;
            while let Some(field) = form.get(at) {
                if let Some(takes) = faces::takes(field) {
                    let list = List { field, takes, waiting: self.waiting, unfolded: self.unfolded, salt: salt.with(field.key) };
                    let out = list.show(ui, &around, &mut study.setup, (&mut self.known, design, view));
                    wish.lit.extend(out.lit);
                    unfold = out.unfold.or(unfold);
                    act = out.act.or(act.take());
                    touched.extend(out.form.touched);
                    invalid += out.form.invalid;
                    changed |= out.form.changed;
                    at += 1;
                } else if own_row(field) {
                    changed |= detail_row(ui, &style, (field, &field.help_text(&units)), &mut study.setup, design, &mut self.own_size);
                    at += 1;
                } else {
                    // The fields up to the next one with a row of its own.
                    let end = form.iter().skip(at).position(own_row).map_or(form.len(), |more| at + more);
                    let elsewhere = |(i, field): (usize, &Field)| {
                        let here = (at..end).contains(&i) && (self.own_size || field.key != "size");
                        (!here).then_some(field.key)
                    };
                    let hidden: Vec<&str> = form.iter().enumerate().filter_map(elsewhere).collect();
                    let out = form::show(ui, &around.context(salt, &self.touched, &problems, &hidden), form, &mut study.setup);
                    touched.extend(out.touched);
                    invalid += out.invalid;
                    changed |= out.changed;
                    at = end;
                }
            }
        });
        self.touched.extend(touched);
        self.unfinished = invalid > 0;
        self.unfolded = unfold.or(self.unfolded);
        if changed {
            self.problem = None;
        }
        match act {
            None => {}
            Some((_, Act::Show(index))) => {
                let body = study.setup.get("body").and_then(Value::as_str).unwrap_or_default();
                wish.select = Some(vec![(body.to_owned(), index)]);
                // Shown, not chosen: it goes in no other field.
                self.waiting = None;
            }
            // The faces selected already that have no place yet, or the next one.
            Some((place, asked @ (Act::Pick | Act::Add | Act::AddRow))) => {
                let new = self.unused(&view.picks);
                if !new.is_empty() {
                    self.take_faces(place.key, place.row, &new);
                    wish.select = Some(self.active_faces(design));
                } else if matches!(asked, Act::Pick) && self.waiting == Some(place) {
                    self.waiting = None;
                } else {
                    (self.waiting, self.unfolded, self.problem) = (Some(place), Some(place), None);
                    wish.select = Some(self.active_faces(design));
                }
            }
            Some((place, Act::TakeOut(at))) => {
                let open =
                    form.iter().find(|field| field.key == place.key).is_some_and(|field| faces::take_out(field, &mut study.setup, place.row, at));
                (self.waiting, self.problem) = (open.then_some(place), None);
                wish = Wish { lit: Vec::new(), select: Some(self.faces_at(design, place)) };
            }
            Some((place, Act::Remove)) => {
                if let Some(field) = form.iter().find(|field| field.key == place.key) {
                    faces::remove_row(field, &mut study.setup, place.row);
                }
                // The rows after it have moved up, and their text with them.
                self.opened += 1;
                self.touched.retain(|path| !path.starts_with(&format!("{}/", place.key)));
                (self.waiting, self.unfolded, self.unfinished, self.problem) = (None, None, false, None);
                wish = Wish { lit: Vec::new(), select: Some(Vec::new()) };
            }
            Some((place, Act::Fold)) => {
                let open = self.unfolded == Some(place);
                let has = self.faces_named_at(place);
                // One without a face waits for it at once.
                self.waiting = (!open && has.is_empty()).then_some(place);
                self.unfolded = (!open).then_some(place);
                // Its faces are shown, in the view too.
                wish.select = Some(self.active_faces(design));
            }
        }
        wish
    }

    /// Solve, or how far the solve is and Stop.
    fn solve_row(&mut self, ui: &mut egui::Ui, design: &Arc<Design>) {
        if let Some(running) = &mut self.job {
            let (doing, share) = match running.job.poll() {
                Stage::Running { doing, share } => (doing.clone(), *share),
                _ => (String::new(), None),
            };
            ui.label(if doing.is_empty() { tr!("fieldcraft.starting").to_owned() } else { doing });
            ui_kit::progress(ui, "fieldcraft", share.unwrap_or(0.0));
            let stop = ui_kit::button(ui, tr!("fieldcraft.stop"), ui_kit::Button::Normal);
            crate::scenario::publish_target("fieldcraft:stop", stop.rect);
            if stop.clicked() {
                self.stop();
            }
            return;
        }
        let solve = ui_kit::button(ui, tr!("fieldcraft.solve"), ui_kit::Button::Primary);
        crate::scenario::publish_target("fieldcraft:solve", solve.rect);
        if solve.clicked() {
            self.ask_to_solve(design, ui.ctx());
        }
    }

    /// Solves the setup, or says what it still needs.
    pub(super) fn ask_to_solve(&mut self, design: &Arc<Design>, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        if self.unfinished {
            self.problem = Some(tr!("fieldcraft.unfinished").to_owned());
            return;
        }
        // Always pressable: what is missing is said when it is asked for, in FieldCraft's words.
        let missing = self.study.as_ref().map(|s| s.missing(design)).unwrap_or_default();
        self.attempted = !missing.is_empty();
        if missing.is_empty() {
            let ctx = ctx.clone();
            // Why it did not start is the problem shown.
            let _ = self.solve(design, move || ctx.request_repaint());
        } else {
            self.problem = Some(missing.join("\n"));
        }
    }

    /// The field shown and its lowest and highest value, with a word when it is not of what is open.
    fn results(&mut self, ui: &mut egui::Ui, design: &Arc<Design>, view: &View) {
        let current = self.solved.as_ref().is_some_and(|s| self.fits(s, design));
        let Some(solved) = &mut self.solved else { return };
        ui.separator();
        if !current {
            ui.label(tr!("fieldcraft.out_of_date"));
        }
        let fields = &solved.outcome.fields;
        let titles: Vec<&str> = fields.iter().map(|f| f.title.as_str()).collect();
        let more = fields.iter().position(|f| f.more).map(|first| (first, tr!("fieldcraft.more_results")));
        ui_kit::dropdown_grouped(ui, "fieldcraft:result", &mut solved.field, &titles, more.as_slice());
        // A mode's shape has no size of its own: its numbers would mean nothing.
        if let Some(field) = solved.outcome.fields.get(solved.field).filter(|field| field.unit.is_some()) {
            ui.label(tr!("fieldcraft.highest", value = &colours::with_unit(field, field.highest.value)));
            ui.label(tr!("fieldcraft.lowest", value = &colours::with_unit(field, field.lowest.value)));
            if let Some(here) = &view.here {
                ui.label(tr!("fieldcraft.here", value = here));
            }
        }
        for n in &solved.outcome.numbers {
            let value = solidcraft_fieldcraft::forms::words::number(n.value);
            ui.label(format!("{}: {value} {}", n.label, n.unit.as_deref().unwrap_or_default()));
        }
        if let Some(note) = &solved.outcome.note {
            ui_kit::text(ui, note, ui_kit::Text::Hint("fieldcraft:note"));
        }
        if !solved.outcome.warnings.is_empty() {
            ui_kit::text(ui, tr!("fieldcraft.solver_warns"), ui_kit::Text::Heading("fieldcraft:warnings"));
        }
        for warning in &solved.outcome.warnings {
            ui_kit::text(ui, warning, ui_kit::Text::Note("fieldcraft:warning"));
        }
    }
}

/// What every part of the form is drawn with.
struct Around<'a> {
    style: &'a fields::Style,
    units: &'a DisplaySystem,
    names: &'a dyn Fn(Collection) -> Vec<String>,
    touched: &'a BTreeSet<String>,
    attempted: bool,
}

impl<'a> Around<'a> {
    fn context(&self, salt: egui::Id, touched: &'a BTreeSet<String>, problems: &'a [(String, String)], hidden: &'a [&'a str]) -> form::Context<'a> {
        form::Context {
            units: self.units,
            names: self.names,
            salt,
            touched,
            attempted: self.attempted,
            refused: None,
            problems,
            picked: form::Picked::default(),
            selection: None,
            browse_path: None,
            allow_create: false,
            hidden,
            chosen: &[],
        }
    }
}

/// A field that takes faces: one, or rows of them (the supports, the loads).
struct List {
    field: &'static Field,
    takes: Takes,
    waiting: Option<Slot>,
    unfolded: Option<Slot>,
    salt: egui::Id,
}

/// What came of drawing it.
#[derive(Default)]
struct Drawn {
    /// The faces the pointer is on.
    lit: Vec<faces::Face>,
    act: Option<(Slot, Act)>,
    /// This row was filled in: it stays open.
    unfold: Option<Slot>,
    form: form::Outcome,
}

/// The design and the view, and what is known of its faces.
type Seen<'a> = (&'a mut faces::Known, &'a Arc<Design>, &'a View);

impl List {
    fn show(&self, ui: &mut egui::Ui, around: &Around<'_>, setup: &mut Map<String, Value>, seen: Seen<'_>) -> Drawn {
        let mut out = Drawn::default();
        let body = setup.get("body").and_then(Value::as_str).unwrap_or_default().to_owned();
        match self.takes {
            Takes::One => {
                let names = faces::named(self.field, setup).pop().unwrap_or_default();
                self.chips(ui, around, (0, self.field), (&body, &names), seen, &mut out);
            }
            Takes::Rows(fields, faces) => self.rows(ui, around, (fields, faces), (setup, &body), seen, &mut out),
        }
        out
    }

    /// Each row in one line that says what it is, the open one with its faces and fields under it, and the
    /// button for another. With no row yet the first one is there to be filled in.
    fn rows(
        &self,
        ui: &mut egui::Ui,
        around: &Around<'_>,
        (fields, one): (&'static [Field], &'static Field),
        (setup, body): (&mut Map<String, Value>, &str),
        (known, design, view): Seen<'_>,
        out: &mut Drawn,
    ) {
        let field = self.field;
        ui_kit::text(ui, field.label, ui_kit::Text::Heading(&format!("fieldcraft:list:{}", field.key))).backing_on_hover_text(field.help);
        let mut rows = faces::rows(field, setup);
        let (there, unfolded) = (rows.len(), self.unfolded.filter(|place| place.key == field.key).map(|place| place.row));
        // The one that is asked for is made by its first face or value.
        if there == 0 || unfolded == Some(there) {
            rows.push(faces::fresh(fields));
        }
        let named = faces::named(field, setup);
        for (row, given) in rows.iter().enumerate() {
            let place = Slot { key: field.key, row };
            let names = named.get(row).map(Vec::as_slice).unwrap_or_default();
            let open = there == 0 || unfolded == Some(row);
            let wanting = form::messages(fields, given).into_iter().find(|(path, _)| path != one.key).map(|(_, why)| why);
            let size = wanting.or_else(|| faces::size(fields, given, around.units));
            let says: Vec<String> = size.into_iter().chain([faces::whereabouts(known, design, view, body, names)]).collect();
            let handle = format!("fieldcraft:row:{}:{row}", field.key);
            let (pointed, act) = faces::headline(ui, (&faces::title(field, fields, &rows, row), &says.join(" · ")), open, &handle);
            if pointed {
                out.lit = faces::places(design, body, names);
            }
            out.act = act.map(|act| (place, act)).or(out.act.take());
            if open {
                self.chips(ui, around, (row, one), (body, names), (&mut *known, design, view), out);
                self.beside(ui, around, (fields, one), (setup, row), out);
            }
        }
        if there > 0 {
            let label = tr!("fieldcraft.add_row", list = field.label);
            let words = (label.as_str(), tr!("fieldcraft.add_row_tip"));
            if faces::add_button(ui, around.style, words, &format!("fieldcraft:add:{}", field.key)) {
                out.act = Some((Slot { key: field.key, row: there }, Act::AddRow));
            }
        }
    }

    /// The faces of row `row`, an open place for the next one, and the button for another.
    fn chips(
        &self,
        ui: &mut egui::Ui,
        around: &Around<'_>,
        (row, one): (usize, &'static Field),
        (body, names): (&str, &[String]),
        (known, design, view): Seen<'_>,
        out: &mut Drawn,
    ) {
        let place = Slot { key: self.field.key, row };
        let several = matches!(self.takes, Takes::Rows(..));
        let waiting = self.waiting == Some(place);
        let open = names.is_empty() || (waiting && several);
        for at in 0..names.len() + usize::from(open) {
            let look = faces::Chip {
                label: one.label,
                help: &one.help_text(around.units),
                required: one.required,
                handle: handle(place, at),
                at,
                // One face gives way to the next.
                waiting: waiting && (at == names.len() || !several),
                spare: at > 0,
            };
            let name = names.get(at).map(String::as_str).unwrap_or_default();
            let (pointed, done) = faces::row(ui, around.style, &look, (body, name), (&mut *known, design, view));
            out.lit.extend(pointed.map(|index| (body.to_owned(), index)));
            out.act = done.map(|done| (place, done)).or(out.act.take());
        }
        let words = (tr!("fieldcraft.add_face"), tr!("fieldcraft.add_face_tip"));
        if several && !open && faces::add_button(ui, around.style, words, &format!("fieldcraft:add-face:{}:{row}", place.key)) {
            out.act = Some((place, Act::Add));
        }
    }

    /// The fields beside row `row`'s faces: which kind of load it is, and how large. Filled in before there
    /// is a face, they make the row.
    fn beside(
        &self,
        ui: &mut egui::Ui,
        around: &Around<'_>,
        (fields, faces): (&'static [Field], &'static Field),
        (setup, row): (&mut Map<String, Value>, usize),
        out: &mut Drawn,
    ) {
        let key = self.field.key;
        let list = setup.get(key).and_then(Value::as_array);
        let mut given = list.and_then(|list| list.get(row)).and_then(Value::as_object).cloned().unwrap_or_else(|| faces::fresh(fields));
        let prefix = format!("{key}/{row}/");
        let touched = around.touched.iter().filter_map(|path| path.strip_prefix(&prefix)).map(str::to_owned).collect();
        let problems = form::messages(fields, &given);
        let shown = form::show(ui, &around.context(self.salt.with(row), &touched, &problems, &[faces.key]), fields, &mut given);
        out.form.touched.extend(shown.touched.into_iter().map(|path| format!("{prefix}{path}")));
        out.form.invalid += shown.invalid;
        if shown.changed {
            out.form.changed = true;
            out.unfold = Some(Slot { key, row });
            if let Some(place) = faces::row_mut(setup, key, row, fields) {
                *place = given;
            }
        }
    }
}

/// The name a face's field has for scripts: the first one of a field is the field's own.
fn handle(place: Slot, at: usize) -> String {
    let Slot { key, row } = place;
    if (row, at) == (0, 0) { format!("fieldcraft:setup:{key}") } else { format!("fieldcraft:setup:{key}:{row}:{at}") }
}

/// The detail in words with the size it gives beside it, or a size of one's own, typed in the field
/// below. Returns whether it was changed.
fn detail_row(
    ui: &mut egui::Ui,
    style: &fields::Style,
    (field, help): (&Field, &str),
    setup: &mut Map<String, Value>,
    design: &Design,
    own: &mut bool,
) -> bool {
    let size = cell_size(design, setup).map(rounded);
    let names: Vec<&str> = DETAIL.iter().map(|(_, name, _)| *name).chain([tr!("fieldcraft.own_size")]).collect();
    let detail = setup.get("detail").and_then(Value::as_str).unwrap_or("normal");
    let chosen = if *own { DETAIL.len() } else { DETAIL.iter().position(|(id, ..)| *id == detail).unwrap_or_default() };
    let beside = size.filter(|_| !*own).map(|size| tr!("fieldcraft.about_mm", size = &size.to_string())).unwrap_or_default();
    let picked = fields::row(ui, style, field.label, field.required, help, |ui| {
        let selected = names.get(chosen).copied().unwrap_or_default();
        let width = ui.available_width();
        fields::combo(ui, egui::Id::unique("fieldcraft:detail"), selected, &names, width)
    });
    // Under it: beside it, neither could be read.
    if !beside.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(style.label_width + ui.spacing().item_spacing.x);
            let text = ui_kit::text(ui, &beside, ui_kit::Text::Inline).backing_on_hover_text(tr!("fieldcraft.about_mm_tip"));
            crate::scenario::publish_target("fieldcraft:detail:size", text.rect);
        });
    }
    let Some(picked) = picked.filter(|picked| *picked != chosen) else { return false };
    *own = picked == DETAIL.len();
    match DETAIL.get(picked) {
        Some((id, ..)) => {
            setup.remove("size");
            setup.insert(field.key.to_owned(), (*id).into());
        }
        // From where the detail was.
        None => {
            if let Some(size) = size {
                setup.insert("size".to_owned(), size.into());
            }
        }
    }
    true
}

/// To two digits, or whole.
fn rounded(size: f64) -> f64 {
    let digits = (1.0 - size.abs().max(1e-6).det_log10().floor()).max(0.0) as usize;
    format!("{size:.digits$}").parse().unwrap_or(size)
}
