//! The study's panel: what is simulated, FieldCraft's own form for it, Solve, and what came out.
//! It knows no simulation by name: the form, the checks and the results come from
//! [`solidcraft_fieldcraft::Simulation`].
use std::collections::BTreeSet;
use std::sync::Arc;

use solidcraft_fieldcraft::forms::form;
use solidcraft_fieldcraft::schema::Collection;
#[cfg(not(test))]
use solidcraft_fieldcraft::this_program;
use solidcraft_fieldcraft::{Design, Job, Outcome, Picks, SIMULATIONS, Stage, Study, Task, body_names, find, units};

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
    problem: Option<String>,
    solved: Option<Solved>,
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
        let study = self.study.as_mut().expect("the panel was drawn");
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
    fn stop(&mut self) {
        self.job = None;
    }

    /// Ends a solve that runs and lets go of the result: only the setup stays.
    pub(crate) fn rest(&mut self) {
        (self.job, self.solved, self.problem) = (None, None, None);
    }

    /// Takes what the solver sent since the last frame.
    fn listen(&mut self) {
        let ended = match self.job.as_mut().map(|r| r.job.poll().clone()) {
            None | Some(Stage::Running { .. }) => return,
            Some(ended) => ended,
        };
        let Some(Running { study, design, .. }) = self.job.take() else { return };
        match ended {
            Stage::Done(outcome) => self.solved = Some(Solved { outcome: Arc::new(*outcome), study, design, field: 0 }),
            Stage::Failed(why) => self.problem = Some(why),
            Stage::Stopped | Stage::Running { .. } => {}
        }
    }

    fn solve(&mut self, design: &Arc<Design>, ctx: &egui::Context) {
        let Some(study) = self.study.clone() else { return };
        self.problem = None;
        let ctx = ctx.clone();
        let task = {
            let (study, design) = (study.clone(), design.clone());
            move || Task::new(study, &design)
        };
        let started = this_program().map_err(|e| e.to_string()).and_then(|program| Job::start(task, program, move || ctx.request_repaint()));
        match started {
            Ok(job) => self.job = Some(Running { job, study, design: design.clone() }),
            Err(why) => self.problem = Some(why),
        }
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
        }
        self.results(ui, design);
    }

    /// Which simulation, and its form. It rests while a solve runs.
    fn setup(&mut self, ui: &mut egui::Ui, design: &Arc<Design>, picks: &Picks) {
        let running = self.job.is_some();
        let names: Vec<&str> = SIMULATIONS.iter().map(|s| s.name()).collect();
        let current = self.study.as_ref().and_then(|s| SIMULATIONS.iter().position(|x| x.id() == s.simulation));
        let mut chosen = current.unwrap_or(0);
        ui.add_enabled_ui(!running, |ui| {
            // One simulation is no choice.
            if names.len() > 1 {
                ui_kit::dropdown(ui, "fieldcraft:simulation", &mut chosen, &names);
            }
        });
        if current != Some(chosen)
            && let Some(simulation) = SIMULATIONS.get(chosen)
        {
            self.study = Some(Study::new(format!("study-{}", self.opened + 1), *simulation));
            self.opened += 1;
            (self.attempted, self.unfinished, self.problem) = (false, false, None);
            self.touched.clear();
        }
        let Some(study) = self.study.as_mut() else { return };
        let Some(simulation) = find(&study.simulation) else { return };
        ui.label(simulation.about());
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
        if !solve.clicked() {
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
            self.solve(design, ui.ctx());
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
    }
}
