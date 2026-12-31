//! The study's panel: what is simulated, FieldCraft's own form for it, Solve, and what came out.
//! It knows no simulation by name: the form, the checks and the results come from
//! [`solidcraft_fieldcraft::Simulation`].
use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{Map, Value};
use solidcraft_fieldcraft::forms::form;
use solidcraft_fieldcraft::schema::Collection;
#[cfg(not(test))]
use solidcraft_fieldcraft::this_program;
use solidcraft_fieldcraft::{
    Design, Entity, GeometryRef, Job, Outcome, Picks, SIMULATIONS, Simulation, Stage, Study, Task, body_names, find, schema, units,
};

use crate::ui_kit;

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
    job: Option<Running>,
    /// Counts the solves started, and how the last one that ended did.
    solves: u64,
    ended: Option<(u64, Result<(), String>)>,
    problem: Option<String>,
    solved: Option<Solved>,
    given: u64,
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
    /// The setup's fields, as if they were filled in.
    pub(super) fn fill(&mut self, fields: serde_json::Value) {
        let study = self.study.as_mut().expect("the workspace was opened");
        study.setup.extend(fields.as_object().cloned().unwrap_or_default());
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
        if let Some((key, known)) = schema::unknown_key(chosen.form(), &Value::Object(fields.clone())) {
            return Err(format!("{id} has no field {key}; it has {}", known.join(", ")));
        }
        if current != Some(id) {
            self.choose(chosen);
        }
        let Some(study) = self.study.as_mut() else { return Ok(()) };
        for (key, value) in fields {
            if value.is_null() {
                study.setup.remove(key);
            } else {
                study.setup.insert(key.clone(), value.clone());
            }
        }
        if let Value::Object(setup) = schema::prefill(chosen.form(), &Value::Object(study.setup.clone())) {
            study.setup = setup;
        }
        // The form's text fields start again from the values.
        self.opened += 1;
        (self.attempted, self.unfinished, self.problem) = (false, false, None);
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

    /// Puts a face picked in the view in the setup's field `key`. A face of another body than the one
    /// set up takes that body, and the faces of the one before go.
    pub(super) fn take_face(&mut self, key: &str, face: &GeometryRef) {
        let Some(study) = self.study.as_mut().filter(|_| self.job.is_none()) else { return };
        let Entity::Face(name) = &face.entity else { return };
        if study.setup.get("body").and_then(Value::as_str) != Some(face.body.as_str()) {
            let form = find(&study.simulation).map(Simulation::form).unwrap_or_default();
            for field in form.iter().filter(|field| matches!(field.kind, schema::Kind::Topology { .. })) {
                study.setup.remove(field.key);
            }
            study.setup.insert("body".to_owned(), face.body.clone().into());
        }
        study.setup.insert(key.to_owned(), name.clone().into());
        // The form's text fields start again from the values.
        self.opened += 1;
        (self.unfinished, self.problem) = (false, None);
    }

    /// Begins a study of `simulation`, with what the one before it has in common: the body and the
    /// face it is held at.
    fn choose(&mut self, simulation: &dyn Simulation) {
        self.opened += 1;
        let mut study = Study::new(format!("study-{}", self.opened), simulation);
        for key in ["body", "fixed"] {
            let before = self.study.as_ref().and_then(|s| s.setup.get(key));
            if let Some(value) = before.filter(|_| simulation.form().iter().any(|field| field.key == key)) {
                study.setup.insert(key.to_owned(), value.clone());
            }
        }
        self.study = Some(study);
        (self.attempted, self.unfinished, self.problem) = (false, false, None);
        self.touched.clear();
    }

    /// Draws the panel. `design` is the open design handed over, or why it could not be.
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, design: Result<&Arc<Design>, &str>, picks: &Picks) {
        self.listen();
        let design = match design {
            Ok(design) => design,
            Err(why) => {
                ui.label(why);
                return;
            }
        };
        self.setup(ui, design, picks);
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
        self.results(ui, design);
    }

    /// Which simulation, and its form. It rests while a solve runs.
    fn setup(&mut self, ui: &mut egui::Ui, design: &Arc<Design>, picks: &Picks) {
        let running = self.job.is_some();
        // Which one is the ribbon's choice; the first one to begin with.
        self.begin();
        let Some(study) = self.study.as_mut() else { return };
        let Some(simulation) = find(&study.simulation) else { return };
        ui_kit::text(ui, simulation.name(), ui_kit::Text::Heading("fieldcraft:simulation"));
        ui_kit::text(ui, simulation.about(), ui_kit::Text::Hint("fieldcraft:about"));
        let bodies = body_names(design);
        let problems = form::messages(simulation.form(), &study.setup);
        let units = units(study);
        let context = form::Context {
            units: &units,
            names: &|collection| if matches!(collection, Collection::Body) { bodies.clone() } else { Vec::new() },
            salt: egui::Id::unique("fieldcraft:form").with(self.opened),
            touched: &self.touched,
            attempted: self.attempted,
            refused: None,
            problems: &problems,
            picked: form::Picked::default(),
            selection: Some(picks),
            browse_path: None,
            allow_create: false,
            hidden: &[],
            chosen: &[],
        };
        let out = ui.add_enabled_ui(!running, |ui| form::show(ui, &context, simulation.form(), &mut study.setup)).inner;
        self.touched.extend(out.touched);
        self.unfinished = out.invalid > 0;
        if out.changed {
            self.problem = None;
        }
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
    fn results(&mut self, ui: &mut egui::Ui, design: &Arc<Design>) {
        let current = self.solved.as_ref().is_some_and(|s| self.fits(s, design));
        let Some(solved) = &mut self.solved else { return };
        ui.separator();
        if !current {
            ui.label(tr!("fieldcraft.out_of_date"));
        }
        let titles: Vec<&str> = solved.outcome.fields.iter().map(|f| f.title.as_str()).collect();
        ui_kit::dropdown(ui, "fieldcraft:result", &mut solved.field, &titles);
        if let Some(field) = solved.outcome.fields.get(solved.field) {
            let number = |v: f64| solidcraft_fieldcraft::forms::words::number(v);
            ui.label(tr!("fieldcraft.highest", value = &number(field.highest.value)));
            ui.label(tr!("fieldcraft.lowest", value = &number(field.lowest.value)));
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
