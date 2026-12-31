//! One pocket job, step by step. CamCraft holds the real job; this holds what the add-in has asked
//! for, which design revision it was asked for, and what is out of date since.

use std::path::{Path, PathBuf};
use std::time::Duration;

use craft_addin::craft_channel::design::{Body, Selection};
use craft_addin::{Value, json};

use crate::cl_text;
use crate::host_requests::{HostFiles, Save};
use crate::mcp_client::{Connector, Session, Wait};
use crate::pick;
use crate::post::{self, Plan};
use crate::trouble::Trouble;

/// The part's name in CamCraft. Always the same, so a new import updates it.
pub const MODEL: &str = "SolidCraft part";
pub const POCKET: &str = "SolidCraft pocket";

const SHORT: Duration = Duration::from_secs(60);
const LONG: Duration = Duration::from_secs(600);
/// An operation's state that CamCraft has not said.
pub const UNKNOWN: &str = "unknown";
/// The most faces `list_features` gives in one answer.
const FACES: u32 = 20_000;

/// The design as SolidCraft last sent it.
#[derive(Debug)]
pub struct Design {
    pub bodies: Vec<Body>,
    pub selection: Selection,
}

impl Default for Design {
    fn default() -> Self {
        Self { bodies: vec![], selection: Selection { faces: vec![], points: vec![] } }
    }
}

impl Design {
    pub fn body(&self, name: &str) -> Option<&Body> {
        self.bodies.iter().find(|b| b.name == name)
    }

    /// The one picked face and its body.
    pub fn picked(&self) -> Result<(&Body, u32), Trouble> {
        match self.selection.faces.as_slice() {
            [f] => self
                .body(&f.body)
                .map(|b| (b, f.face))
                .ok_or_else(|| Trouble::ours("The picked face's body is not part of the design any more. Pick again.")),
            [] => Err(Trouble::ours("Pick the flat floor of the pocket in the view first.")),
            _ => Err(Trouble::ours("Pick one face only: the flat floor of the pocket.")),
        }
    }

    /// The body to make: the one with the picked face, or the only one.
    fn part(&self) -> Result<&Body, Trouble> {
        if let Some(b) = self.selection.faces.first().and_then(|f| self.body(&f.body)) {
            return Ok(b);
        }
        match self.bodies.as_slice() {
            [b] => Ok(b),
            [] => Err(Trouble::ours("The design has no body to make.")),
            _ => Err(Trouble::ours("The design has several bodies. Pick a face of the one to make.")),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub body: String,
    /// The revision of the body that CamCraft has.
    pub revision: u64,
    /// What CamCraft noted about the import, in its words.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pocket {
    /// CamCraft's own word for the operation's state.
    pub status: String,
    /// The settings as CamCraft has them.
    pub values: Vec<(String, f64)>,
    /// The floor was picked on the part CamCraft has now.
    pub floor_is_current: bool,
    /// What CamCraft noted about it, in its words.
    pub notes: Vec<String>,
}

impl Pocket {
    /// It has no toolpath of its settings, or nobody knows.
    pub fn needs_generate(&self) -> bool {
        matches!(self.status.as_str(), "never" | "stale" | UNKNOWN)
    }
}

/// One line of CamCraft's checks, in its words.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub text: String,
    pub holds_post: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Checks {
    /// CamCraft's overall answer; `None` when it gave none.
    pub ok: Option<bool>,
    pub findings: Vec<Finding>,
    /// What CamCraft says it did not judge. Never shown as passed.
    pub not_checked: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Steps {
    pub part: Option<Part>,
    pub machine: Option<String>,
    pub stock: bool,
    pub offset: Option<String>,
    pub tool: Option<String>,
    pub pocket: Option<Pocket>,
    pub checks: Option<Checks>,
    /// The files of the last post.
    pub posted: Vec<String>,
}

impl Steps {
    /// The part a `.cc` file keeps: checks and posts belong to one session.
    fn to_save(&self) -> Self {
        Self { checks: None, posted: vec![], ..self.clone() }
    }
}

/// The state that goes with the last saved `.cc` file.
#[derive(Debug, Clone)]
struct Saved {
    path: PathBuf,
    steps: Steps,
}

/// Where the program zero is on the stock's top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zero {
    Corner,
    Centre,
}

#[derive(Debug, Clone, Copy)]
pub struct StockAsk {
    pub side: f64,
    pub top: f64,
    pub zero: Zero,
    /// 1 is G54.
    pub offset: u32,
}

pub struct Job {
    pub session: Session,
    pub steps: Steps,
    /// What the user should know about the last step: our own words.
    pub news: Option<String>,
    saved: Option<Saved>,
    /// Our own folder for toolpath files; the user's files are never here.
    scratch: PathBuf,
    exports: u32,
    shown_from: Option<PathBuf>,
    /// The G-code files CamCraft wrote for this add-in since it started.
    written: Vec<PathBuf>,
    /// Counts changes, so a confirm opened before one is not carried out after it.
    pub stamp: u64,
}

/// One setting of the pocket: CamCraft's name for it, then the label and the group it has on
/// CamCraft's own operation page.
pub struct Setting {
    pub name: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    pub group: Group,
}

/// The groups of CamCraft's milling pages that hold a setting here, in their order there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Tool,
    Heights,
    Passes,
}

const fn setting(name: &'static str, label: &'static str, unit: &'static str, group: Group) -> Setting {
    Setting { name, label, unit, group }
}

pub const SETTINGS: &[Setting] = &[
    setting("spindle_rpm", "Operation spindle speed", "rpm", Group::Tool),
    setting("feed", "Feed", "mm/min", Group::Tool),
    setting("plunge_feed", "Plunge feed", "mm/min", Group::Tool),
    setting("stepdown", "Stepdown", "mm", Group::Heights),
    setting("floor_stock", "Floor stock", "mm", Group::Heights),
    setting("stepover", "Stepover", "mm", Group::Passes),
    setting("stock_to_leave", "Stock to leave", "mm", Group::Passes),
];

/// Text of an answer's field that may be missing, one string, a list of strings or of objects.
fn texts(v: Option<&Value>) -> Vec<String> {
    match v {
        None | Some(Value::Null | Value::Bool(false)) => vec![],
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().flat_map(|x| texts(Some(x))).collect(),
        Some(o) => vec![o.get("message").and_then(Value::as_str).map_or_else(|| o.to_string(), str::to_owned)],
    }
}

/// What CamCraft remarked on a step that worked, for the news line.
fn remarks(parts: Vec<String>) -> Option<String> {
    (!parts.is_empty()).then(|| format!("CamCraft says: {}", parts.join("; ")))
}

fn text_at(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn finding(v: &Value) -> Finding {
    let said = v.get("message").and_then(Value::as_str).map_or_else(|| v.to_string(), str::to_owned);
    let op = text_at(v, "op").map(|o| format!("{o}: ")).unwrap_or_default();
    Finding { text: format!("{op}{said}"), holds_post: v.get("blocks_post").and_then(Value::as_bool).unwrap_or(false) }
}

/// Reads a `verify` answer, or the findings of a refusal, in CamCraft's order.
pub fn read_checks(v: &Value) -> Checks {
    let gate = v.get("gate");
    let from_gate = |key: &str| texts(gate.and_then(|g| g.get(key)));
    let mut not_checked = from_gate("not_judged");
    not_checked.extend(from_gate("skipped"));
    not_checked.extend(texts(v.get("not_in_program")).into_iter().map(|o| format!("{o}: not in the program")));
    let mut findings: Vec<Finding> = v.get("findings").and_then(Value::as_array).into_iter().flatten().map(finding).collect();
    for op in v.get("operations").and_then(Value::as_array).into_iter().flatten() {
        let name = text_at(op, "name").unwrap_or_default();
        findings.extend(texts(op.get("needs_review")).into_iter().map(|t| Finding { text: format!("{name}: {t}"), holds_post: true }));
    }
    let held = texts(v.get("held_by")).into_iter().map(|t| Finding { text: format!("Held by: {t}"), holds_post: true });
    findings.extend(held);
    Checks { ok: v.get("ok").and_then(Value::as_bool), findings, not_checked }
}

pub fn read_findings(list: &[Value]) -> Vec<Finding> {
    list.iter().map(finding).collect()
}

impl Job {
    pub fn new(connector: Box<dyn Connector>, scratch: PathBuf) -> Self {
        Self {
            session: Session::new(connector),
            steps: Steps::default(),
            news: None,
            saved: None,
            scratch,
            exports: 0,
            shown_from: None,
            written: vec![],
            stamp: 0,
        }
    }

    pub fn is_started(&self) -> bool {
        self.steps != Steps::default()
    }

    pub fn is_saved(&self) -> bool {
        self.saved.as_ref().is_some_and(|s| s.steps == self.steps.to_save())
    }

    /// Whether that G-code file is one written from here.
    pub fn wrote(&self, file: &Path) -> bool {
        self.written.iter().any(|w| w == file)
    }

    pub fn saved_at(&self) -> Option<&Path> {
        self.saved.as_ref().map(|s| s.path.as_path())
    }

    /// The design is newer than the part CamCraft has, or the body is gone.
    pub fn is_stale(&self, design: &Design) -> bool {
        self.steps.part.as_ref().is_some_and(|p| design.body(&p.body).map(|b| b.revision) != Some(p.revision))
    }

    fn changed(&mut self) {
        self.stamp += 1;
        self.steps.checks = None;
        self.steps.posted.clear();
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, Trouble> {
        self.session.call(tool, args, &Wait::plain(SHORT))
    }

    // ---- what each step needs first -------------------------------------------------

    /// Why a job step cannot run now, in the order the user would fix it.
    pub fn before_setup(&self, design: &Design) -> Option<&'static str> {
        if self.steps.part.is_none() {
            Some("Import the part first.")
        } else if self.is_stale(design) {
            Some("The design changed. Import the part again first.")
        } else {
            None
        }
    }

    pub fn before_pocket(&self, design: &Design) -> Option<&'static str> {
        self.before_setup(design).or_else(|| {
            if self.steps.machine.is_none() {
                Some("Choose the machine first.")
            } else if !self.steps.stock || self.steps.offset.is_none() {
                Some("Set the stock and the zero first.")
            } else if self.steps.tool.is_none() {
                Some("Add the tool first.")
            } else {
                None
            }
        })
    }

    pub fn before_generate(&self, design: &Design) -> Option<&'static str> {
        self.before_pocket(design).or(match &self.steps.pocket {
            None => Some("Add the pocket first."),
            Some(p) if !p.floor_is_current => Some("The part was imported again. Pick the pocket floor and press 2D Pocket again first."),
            Some(_) => None,
        })
    }

    pub fn before_verify(&self, design: &Design) -> Option<&'static str> {
        self.before_generate(design).or(match &self.steps.pocket {
            Some(p) if p.needs_generate() => Some("Generate the toolpath first."),
            _ => None,
        })
    }

    /// Our own stops before a post: a Verify that CamCraft answered with "ok". What it did not judge
    /// is shown in the confirm. Whether the job may be posted stays CamCraft's decision.
    pub fn before_post(&self, design: &Design) -> Option<&'static str> {
        self.before_verify(design).or(match &self.steps.checks {
            None => Some("Run Verify on this toolpath first."),
            Some(c) if c.ok != Some(true) => Some("CamCraft's Verify did not say ok. See Checks."),
            Some(_) => None,
        })
    }

    fn need(why: Option<&'static str>) -> Result<(), Trouble> {
        why.map_or(Ok(()), |w| Err(Trouble::ours(w)))
    }

    // ---- the process ----------------------------------------------------------------

    /// CamCraft running with this job in it. After it ended, the last saved job is opened again.
    fn ready(&mut self) -> Result<(), Trouble> {
        if self.session.is_running() {
            return Ok(());
        }
        self.session.start()?;
        self.stamp += 1;
        if let Some(saved) = self.saved.clone() {
            let shown = saved.path.display().to_string();
            if let Err(e) = self.session.call("open_project", json!({ "path": shown }), &Wait::plain(LONG)) {
                self.saved = None;
                self.steps = Steps::default();
                self.news = Some(format!("CamCraft was started again, but your saved job could not be opened again: {shown}"));
                return Err(e);
            }
            self.steps = saved.steps;
            self.news = Some(format!("CamCraft was started again and your saved job was opened: {shown}. Changes since the last save are gone."));
            return self.refresh();
        }
        if self.is_started() {
            self.steps = Steps::default();
            return Err(Trouble::ours("CamCraft had ended and this job was not saved, so it is gone. Start again with Import part."));
        }
        Ok(())
    }

    pub fn restart(&mut self) -> Result<(), Trouble> {
        self.session.end();
        if self.saved.is_none() {
            // The confirm has said that this job goes.
            self.steps = Steps::default();
            self.news = None;
        }
        self.ready()
    }

    pub fn new_job(&mut self) -> Result<(), Trouble> {
        if self.session.is_running() {
            self.call("new_document", json!({}))?;
        }
        self.saved = None;
        self.steps = Steps::default();
        self.news = None;
        self.stamp += 1;
        Ok(())
    }

    /// Reads the pocket's state and settings back from CamCraft.
    fn refresh(&mut self) -> Result<(), Trouble> {
        if self.steps.pocket.is_none() {
            return Ok(());
        }
        let job = self.call("get_job", json!({}))?;
        self.take_state(&job)
    }

    fn take_state(&mut self, job: &Value) -> Result<(), Trouble> {
        let Some(old) = self.steps.pocket.as_ref() else { return Ok(()) };
        let floor_is_current = old.floor_is_current;
        let rows = job.get("operations").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let Some(row) = rows.iter().find(|r| text_at(r, "name").as_deref() == Some(POCKET)) else {
            self.steps.pocket = None;
            return Err(Trouble::ours("The pocket is not in the CamCraft job any more. Add it again."));
        };
        self.steps.pocket = Some(read_pocket(row, floor_is_current));
        Ok(())
    }

    // ---- Setup ----------------------------------------------------------------------

    pub fn import(&mut self, design: &Design, files: &mut dyn HostFiles) -> Result<(), Trouble> {
        let body = match &self.steps.part {
            Some(p) => {
                let gone = || Trouble::ours(format!("The body {} is not in the design any more. Choose New job for another part.", p.body));
                design.body(&p.body).ok_or_else(gone)?
            }
            None => design.part()?,
        };
        let (name, revision) = (body.name.clone(), body.revision);
        let file = files.export_step(&name, revision)?;
        self.ready()?;
        let answer = self.session.call("import_model", json!({ "path": file.display().to_string(), "name": MODEL }), &Wait::plain(LONG))?;
        self.changed();
        self.news = None;
        let mut notes = texts(answer.get("notes"));
        if let Some(r) = answer.get("reduced_fidelity").filter(|r| !r.is_null() && **r != Value::Bool(false)) {
            notes.push(text_at(r, "note").unwrap_or_else(|| "CamCraft imported the part with reduced mesh fidelity.".into()));
        }
        self.steps.part = Some(Part { body: name, revision, notes });
        // The stock was fitted to the part before, and the floor picked on it.
        self.steps.stock = false;
        self.steps.offset = None;
        if let Some(p) = &mut self.steps.pocket {
            p.floor_is_current = false;
        }
        self.refresh()
    }

    /// Carried out by the confirm's button only.
    pub fn set_machine(&mut self) -> Result<(), Trouble> {
        self.ready()?;
        let answer = self.call("load_machine", json!({ "builtin": post::MACHINE }))?;
        self.changed();
        self.news = remarks(texts(answer.get("switch_findings").and_then(|f| f.get("lines"))));
        self.steps.machine = Some(text_at(&answer, "machine").unwrap_or_else(|| post::MACHINE.to_owned()));
        self.refresh()
    }

    pub fn set_stock(&mut self, design: &Design, ask: StockAsk) -> Result<(), Trouble> {
        Self::need(self.before_setup(design))?;
        let ok = |v: f64| v.is_finite() && (0.0..=1000.0).contains(&v);
        if !ok(ask.side) || !ok(ask.top) {
            return Err(Trouble::ours("The extra stock must be between 0 and 1000 mm."));
        }
        if !(1..=6).contains(&ask.offset) {
            return Err(Trouble::ours("The work offset must be G54 to G59."));
        }
        self.ready()?;
        self.changed();
        self.steps.stock = false;
        self.steps.offset = None;
        let s = ask.side;
        self.call("fit_stock", json!({ "sides": [s, s, s, s, 0.0, ask.top] }))?;
        self.steps.stock = true;
        let at = match ask.zero {
            Zero::Corner => "min",
            Zero::Centre => "center",
        };
        self.call("set_wcs", json!({ "stock_point": { "x": at, "y": at, "z": "max" } }))?;
        let answer = self.call("set_work_offset", json!({ "index": ask.offset }))?;
        let word = text_at(&answer, "word").or_else(|| text_at(&answer, "name")).unwrap_or_else(|| format!("offset {}", ask.offset));
        self.steps.offset = Some(word);
        self.refresh()
    }

    /// The end mills of CamCraft's catalog with this diameter: name and description.
    pub fn end_mills(&mut self, design: &Design, diameter: f64) -> Result<Vec<(String, String)>, Trouble> {
        Self::need(self.before_setup(design))?;
        if !diameter.is_finite() || diameter <= 0.0 || diameter > 200.0 {
            return Err(Trouble::ours("The tool diameter must be between 0 and 200 mm."));
        }
        self.ready()?;
        let ask = json!({ "kind": "end_mill", "min_diameter": diameter - 1e-6, "max_diameter": diameter + 1e-6, "compact": true });
        let answer = self.call("list_tool_catalog", ask)?;
        let rows = answer.get("tools").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let tools: Vec<(String, String)> = rows
            .iter()
            .filter_map(|r| {
                let name = text_at(r, "name")?;
                let flutes = r.get("flutes").and_then(Value::as_u64).map(|n| format!(", {n} flutes")).unwrap_or_default();
                let shown = format!("{name}{flutes}");
                Some((name, shown))
            })
            .collect();
        if tools.is_empty() {
            return Err(Trouble::ours(format!("CamCraft's catalog has no end mill of {diameter} mm.")));
        }
        Ok(tools)
    }

    pub fn add_tool(&mut self, design: &Design, catalog: &str) -> Result<(), Trouble> {
        Self::need(self.before_setup(design))?;
        if self.steps.pocket.is_some() {
            return Err(Trouble::ours("The pocket already uses its tool. Choose New job to use another one."));
        }
        self.ready()?;
        let answer = self.call("add_tool", json!({ "catalog": catalog }))?;
        self.changed();
        self.steps.tool = Some(text_at(&answer, "tool").unwrap_or_else(|| catalog.to_owned()));
        self.news = remarks(["warning", "note", "clamp"].iter().flat_map(|k| texts(answer.get(k))).collect());
        Ok(())
    }

    // ---- 2D Pocket --------------------------------------------------------------------

    /// Adds the pocket on the picked floor, or gives the existing one the picked floor.
    pub fn set_pocket(&mut self, design: &Design) -> Result<(), Trouble> {
        Self::need(self.before_pocket(design))?;
        let (body, face) = design.picked()?;
        if self.steps.part.as_ref().is_some_and(|p| p.body != body.name) {
            return Err(Trouble::ours("The picked face is on another body than the imported part."));
        }
        let floor = pick::measure(body, face).map_err(Trouble::Ours)?;
        // The part is never turned here, so the tool comes from +Z.
        let [_, _, up] = floor.normal;
        if up < pick::SAME_WAY {
            return Err(Trouble::ours("The picked face does not face straight up (+Z), so it cannot be the floor of a pocket here."));
        }
        self.ready()?;
        // A restart may have taken the job back to an earlier save.
        Self::need(self.before_pocket(design))?;
        let features = self.call("list_features", json!({ "model": MODEL, "kinds": ["faces"], "limit": FACES }))?;
        let id = pick::find(&floor, &features).map_err(Trouble::Ours)?;
        let mut said = Vec::new();
        if self.steps.pocket.is_none() {
            let tool = self.steps.tool.clone().unwrap_or_default();
            // From the stock's top, so nothing is left above the pocket, down to the picked floor.
            let params = json!({
                "top_z": { "reference": "top_of_stock", "offset": 0.0 },
                "bottom_z": { "reference": "bottom_of_selection", "offset": 0.0 },
            });
            let answer =
                self.call("add_operation", json!({ "kind": "2D Pocket", "tool": tool, "name": POCKET, "source": MODEL, "params": params }))?;
            self.changed();
            self.steps.pocket = Some(Pocket { status: "never".into(), values: vec![], floor_is_current: false, notes: vec![] });
            said.extend(texts(answer.get("warning")));
        }
        self.changed();
        let answer = self.call("set_operation_geometry", json!({ "operation": POCKET, "picks": [{ "model": MODEL, "id": id }] }))?;
        if let Some(p) = &mut self.steps.pocket {
            p.floor_is_current = true;
        }
        said.extend(texts(answer.get("notes")));
        self.news = remarks(said);
        self.refresh()
    }

    pub fn edit_pocket(&mut self, setting: &str, value: f64) -> Result<(), Trouble> {
        if self.steps.pocket.is_none() || !SETTINGS.iter().any(|s| s.name == setting) {
            return Err(Trouble::ours("There is no pocket with that setting."));
        }
        if !value.is_finite() {
            return Err(Trouble::ours("Type a number."));
        }
        self.ready()?;
        let patch: Value = [(setting.to_owned(), json!(value))].into_iter().collect::<serde_json::Map<_, _>>().into();
        let answer = self.call("edit_operation", json!({ "name": POCKET, "params": patch }))?;
        self.changed();
        self.news = remarks(texts(answer.get("warning")));
        self.refresh()
    }

    // ---- Actions --------------------------------------------------------------------

    /// Calculates the toolpath. `wait` carries the user's Stop.
    pub fn generate(&mut self, design: &Design, wait: &Wait<'_>) -> Result<(), Trouble> {
        Self::need(self.before_generate(design))?;
        self.ready()?;
        Self::need(self.before_generate(design))?;
        self.changed();
        let answer = self.session.call("generate", json!({ "name": POCKET }), wait);
        if let Err(e @ (Trouble::Lost(_) | Trouble::Ours(_))) = answer {
            return Err(e);
        }
        // After a stop or a refusal too: the state shown must be CamCraft's.
        if matches!(answer, Err(Trouble::Stopped)) {
            // One that is stuck does not say it. It still has the job, so it is not ended for that.
            match self.session.look("get_job", json!({}))? {
                Some(job) => self.take_state(&job)?,
                None => self.steps.pocket.iter_mut().for_each(|p| p.status = UNKNOWN.into()),
            }
            return Err(Trouble::Stopped);
        }
        self.refresh()?;
        let answer = answer?;
        let row = answer.get("generated").and_then(Value::as_array).and_then(|g| g.first());
        if let (Some(row), Some(p)) = (row, &mut self.steps.pocket) {
            p.notes = operation_notes(row);
        }
        Ok(())
    }

    /// The generated toolpath, read from a sim job that CamCraft writes into our own folder.
    pub fn toolpath(&mut self, design: &Design) -> Result<cl_text::Path, Trouble> {
        Self::need(self.before_verify(design))?;
        self.ready()?;
        if let Some(old) = self.shown_from.take() {
            // Our own folder, made by the last call.
            let _ = std::fs::remove_dir_all(old);
        }
        std::fs::create_dir_all(&self.scratch)
            .map_err(|e| Trouble::ours(format!("The add-in's own folder cannot be made: {} ({e})", self.scratch.display())))?;
        let dir = loop {
            self.exports += 1;
            let dir = self.scratch.join(format!("toolpath-{}-{}", std::process::id(), self.exports));
            if !dir.exists() {
                break dir;
            }
        };
        self.session.call("export_sim_job", json!({ "directory": dir.display().to_string() }), &Wait::plain(LONG))?;
        self.shown_from = Some(dir.clone());
        read_toolpath(&dir).map_err(|e| Trouble::ours(format!("The toolpath cannot be shown: {e}.")))
    }

    pub fn verify(&mut self, design: &Design) -> Result<(), Trouble> {
        Self::need(self.before_verify(design))?;
        self.ready()?;
        Self::need(self.before_verify(design))?;
        // Not a change of the job, so its toolpath stays in view.
        self.steps.checks = None;
        self.steps.posted.clear();
        let answer = self.session.call("verify", json!({}), &Wait::plain(LONG))?;
        self.steps.checks = Some(read_checks(&answer));
        Ok(())
    }

    pub fn save(&mut self, files: &mut dyn HostFiles) -> Result<(), Trouble> {
        if !self.is_started() {
            return Err(Trouble::ours("There is no job to save yet."));
        }
        let path = files.choose_save(Save::Job)?;
        // CamCraft guards only the file this job already has.
        if path.exists() && self.saved_at() != Some(path.as_path()) {
            return Err(Trouble::ours(format!("There is already a file at {}. Choose another name.", path.display())));
        }
        if !self.session.is_running() {
            return Err(Trouble::ours("CamCraft ended, so there is nothing to save. The next step starts it again."));
        }
        self.session.call("save_project", json!({ "path": path.display().to_string() }), &Wait::plain(LONG))?;
        self.news = Some(format!("The CamCraft job was saved: {}", path.display()));
        self.saved = Some(Saved { path, steps: self.steps.to_save() });
        Ok(())
    }

    pub fn post_names(&mut self) -> Result<Vec<String>, Trouble> {
        self.ready()?;
        Ok(post::names(&self.call("list_posts", json!({}))?))
    }

    /// What a post would use, for the confirm. Writes nothing.
    pub fn plan_post(&mut self, design: &Design, chosen: Option<&str>, files: &mut dyn HostFiles) -> Result<Plan, Trouble> {
        Self::need(self.before_post(design))?;
        let file = files.choose_save(Save::Gcode)?;
        self.ready()?;
        Self::need(self.before_post(design))?;
        let job = self.call("get_job", json!({}))?;
        Plan::read(&job, chosen, file)
    }

    /// Carried out by the confirm's button only. CamCraft writes the file itself, or refuses.
    pub fn post(&mut self, design: &Design, plan: &Plan) -> Result<(), Trouble> {
        Self::need(self.before_post(design))?;
        if !self.session.is_running() {
            return Err(Trouble::ours("CamCraft ended after this was opened for confirmation. Nothing was posted; run Verify and Post again."));
        }
        let job = self.call("get_job", json!({}))?;
        if Plan::read(&job, plan.chosen.as_deref(), plan.file.clone())? != *plan {
            return Err(Trouble::ours(
                "The machine, post, work offset or file changed after this was opened for confirmation. Nothing was posted; press Post again.",
            ));
        }
        let mut args = json!({ "output": plan.file.display().to_string() });
        if let (Some(p), Some(o)) = (&plan.chosen, args.as_object_mut()) {
            o.insert("post".into(), json!(p));
        }
        self.steps.posted.clear();
        let answer = self.session.call("post", args, &Wait::plain(LONG)).map_err(|e| match e {
            Trouble::Lost(why) => Trouble::Lost(format!(
                "{why} It may or may not have written {}: do not use that file until you have posted again.",
                plan.file.display()
            )),
            other => other,
        })?;
        self.written.push(plan.file.clone());
        let mut files = texts(answer.get("files"));
        if files.is_empty() {
            files = texts(answer.get("path"));
        }
        self.steps.posted = files;
        if let Some(c) = &mut self.steps.checks {
            for f in read_findings(answer.get("findings").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()) {
                if !c.findings.contains(&f) {
                    c.findings.push(f);
                }
            }
            for t in texts(answer.get("not_judged")) {
                if !c.not_checked.contains(&t) {
                    c.not_checked.push(t);
                }
            }
        }
        Ok(())
    }
}

/// Everything CamCraft says about one operation besides its state.
fn operation_notes(row: &Value) -> Vec<String> {
    let mut out: Vec<String> = ["failure", "lost_coverage", "notes", "needs_review"].iter().flat_map(|k| texts(row.get(k))).collect();
    // A bare count in the answer.
    out.extend(row.get("skipped").filter(|v| !v.is_null()).map(|v| format!("skipped: {v}")));
    out
}

fn read_pocket(row: &Value, floor_is_current: bool) -> Pocket {
    // The settings sit in one object named after the kind; the spindle speed beside them.
    let params = row.get("params").and_then(Value::as_object);
    let inner = params.and_then(|p| p.values().find_map(Value::as_object)).filter(|o| o.contains_key("feed")).or(params);
    let value = |name: &str| inner.and_then(|p| p.get(name)).or_else(|| row.get(name)).and_then(Value::as_f64);
    Pocket {
        status: text_at(row, "status").unwrap_or_else(|| UNKNOWN.into()),
        values: SETTINGS.iter().filter_map(|s| value(s.name).map(|v| (s.name.to_owned(), v))).collect(),
        floor_is_current,
        notes: operation_notes(row),
    }
}

/// `setup.json` of a sim job names the toolpath file of each operation.
fn read_toolpath(dir: &Path) -> Result<cl_text::Path, String> {
    let read = |file: &Path| -> Result<String, String> {
        let shown = |e: std::io::Error| format!("{} cannot be read ({e})", file.display());
        if std::fs::metadata(file).map_err(shown)?.len() > cl_text::MAX_BYTES {
            return Err(format!("{} is too large", file.display()));
        }
        std::fs::read_to_string(file).map_err(shown)
    };
    let setup: Value = serde_json::from_str(&read(&dir.join("setup.json"))?).map_err(|e| format!("setup.json is not JSON ({e})"))?;
    let ops = setup.pointer("/sim_bundle/plan/operations").and_then(Value::as_array).ok_or("setup.json lists no operations")?;
    let op = ops.iter().find(|o| text_at(o, "name").as_deref() == Some(POCKET)).ok_or("the pocket is not in it")?;
    let file = text_at(op, "file").ok_or("the pocket has no toolpath file")?;
    // `plan/` and a plain name, so nothing outside our folder is read.
    let name =
        file.strip_prefix("plan/").filter(|n| n.ends_with(".cl") && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_'));
    let name = name.ok_or_else(|| format!("an unexpected toolpath file name: {file}"))?;
    cl_text::read(&read(&dir.join("plan").join(name))?, cl_text::ARC_TOLERANCE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_camcraft_did_not_judge_is_kept_apart_from_what_passed() {
        let v = json!({
            "ok": true,
            "findings": [{"op": "P", "move": 4, "message": "rapid move 4 travels through stock", "blocks_post": false}],
            "gate": {"ok": true, "problems": [], "not_judged": "fixtures: none modelled"},
            "operations": [{"name": "P", "needs_review": ["the floor moved"]}],
            "held_by": ["P"], "not_in_program": [],
        });
        let c = read_checks(&v);
        assert_eq!(c.ok, Some(true));
        assert_eq!(c.not_checked, ["fixtures: none modelled"]);
        let texts: Vec<&str> = c.findings.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(texts, ["P: rapid move 4 travels through stock", "P: the floor moved", "Held by: P"]);
        assert_eq!(read_checks(&json!({})).ok, None);
    }

    #[test]
    fn pocket_settings_are_read_from_the_kinds_own_object() {
        let row =
            json!({"name": POCKET, "status": "stale", "spindle_rpm": 9000.0, "params": {"pocket": {"feed": 800.0, "stepdown": 2.0, "links": {}}}});
        let p = read_pocket(&row, true);
        assert_eq!(p.status, "stale");
        assert_eq!(p.values, [("stepdown".to_owned(), 2.0), ("feed".to_owned(), 800.0), ("spindle_rpm".to_owned(), 9000.0)]);
    }
}
