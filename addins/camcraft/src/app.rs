//! The add-in itself: its commands, its panels' input and its workspace.
//!
//! The host stops only ribbon commands, so Generate is a command and never a panel button. What
//! needs a person's click (the machine, the post, another program as CamCraft) is the other way round:
//! it opens a confirm and only the panel's button carries it out. SolidCraft sends that button on only
//! when the person pressed it; where it cannot ([`State::person_clicks`]) all of it stays off.

use std::hash::BuildHasher;
use std::path::{Path, PathBuf};
use std::time::Duration;

use craft_addin::craft_channel::design::{self, Bodies, Selection};
use craft_addin::craft_channel::files;
use craft_addin::craft_channel::overlay::{self, Set};
use craft_addin::craft_channel::workspace::{Panel, RibbonCommand, RibbonGroup, RibbonTab, Workspace, Zone};
use craft_addin::{App, Command, Context, Failure, Value, json, node};
use serde::Deserialize;

use crate::cl_text;
use crate::demo::{self, Stage};
use crate::host_requests::{HostFiles, TypedPaths};
use crate::job::{Design, Job, Steps, StockAsk, Zero};
use crate::mcp_client::find::{Allowed, Places};
use crate::mcp_client::{Connector, Installed, SILENT, Wait};
use crate::post::{Confirm, NO_PERSON};
use crate::trouble::Trouble;
use crate::ui;

pub const ID: &str = "camcraft";
pub const NAME: &str = "CamCraft";
/// A field longer than this is not something a person typed.
const MAX_TEXT: usize = 2000;

/// Long: a fine finish over a large part takes many minutes.
const GENERATE_LIMIT: Duration = Duration::from_secs(60 * 60);

/// What a step can do to the outside while it runs. The host's [`Context`], or a test's own.
pub trait Screen {
    fn cancelled(&self) -> bool;
    fn progress(&self, message: &str);
    fn show(&self, set: &Set) -> Result<(), String>;
    fn clear(&self);
    /// What is not saved, or that everything is.
    fn unsaved(&self, what: Option<&str>);
    /// Opens a web page in the person's browser.
    fn open_page(&self, address: &str) -> Result<(), String>;
}

impl Screen for Context {
    fn cancelled(&self) -> bool {
        Context::cancelled(self)
    }
    fn progress(&self, message: &str) {
        Context::progress(self, None, message);
    }
    fn show(&self, set: &Set) -> Result<(), String> {
        self.show_overlay(set)
    }
    fn clear(&self) {
        self.clear_overlay(Some(cl_text::OVERLAY_ID));
    }
    fn unsaved(&self, what: Option<&str>) {
        Context::unsaved(self, what);
    }
    fn open_page(&self, address: &str) -> Result<(), String> {
        open_in_browser(address).map_err(|e| e.to_string())
    }
}

/// CamCraft's own releases.
pub const RELEASES: &str = "https://github.com/NeoTech/Camcraft/releases";

/// Through the desktop itself. On Windows its Explorer starts the browser: one started from here
/// would be ended together with the add-in.
fn open_in_browser(address: &str) -> std::io::Result<()> {
    let program = match std::env::consts::OS {
        "windows" => std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from).join("explorer.exe"),
        "macos" => "/usr/bin/open".into(),
        _ => "/usr/bin/xdg-open".into(),
    };
    let none = std::process::Stdio::null;
    let mut child = std::process::Command::new(program).arg(address).stdin(none()).stdout(none()).stderr(none()).spawn()?;
    // Its exit code says nothing on Windows; the wait only lets go of it.
    std::thread::Builder::new().name("camcraft-page".into()).spawn(move || child.wait())?;
    Ok(())
}

/// What the user has typed or chosen and not yet applied.
#[derive(Debug, Clone)]
pub struct Form {
    /// Raised when the add-in changes a value itself; the host keeps the user's typing otherwise.
    pub revision: u64,
    pub program: String,
    pub side: f64,
    pub top: f64,
    pub zero: Zero,
    pub offset: u32,
    pub diameter: f64,
    /// End mills found: name in the catalog and what to show.
    pub tools: Vec<(String, String)>,
    pub tool: String,
    pub posts: Vec<String>,
    /// Empty: the post the machine names.
    pub post: String,
    /// The part of the job whose fields are shown; `None` is the one the next step needs.
    pub page: Option<Page>,
    /// The setup's rows are folded away.
    pub folded: bool,
}

/// The parts of the job with fields of their own: the rows of the job tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Job,
    Model,
    Machine,
    Stock,
    Zero,
    Tools,
    Program,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            revision: 1,
            program: String::new(),
            side: 2.0,
            top: 1.0,
            zero: Zero::Corner,
            offset: 1,
            diameter: 6.0,
            tools: vec![],
            tool: String::new(),
            posts: vec![],
            post: String::new(),
            page: None,
            folded: false,
        }
    }
}

/// The open confirm.
struct Open {
    what: Confirm,
    /// The job's stamp when it was opened.
    stamp: u64,
    /// The button that carries it out: this confirm's own, and not to be guessed. One made for all
    /// confirms could be named before its confirm is open, so by a script in the same request that opens it.
    go: String,
}

/// 128 bits nobody outside this process knows: the keys of the standard library's hash maps are random.
fn unguessable() -> String {
    let part = || std::collections::hash_map::RandomState::new().hash_one(std::time::Instant::now());
    format!("{:016x}{:016x}", part(), part())
}

/// What the person did with the last confirm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answered {
    /// Nothing yet. The confirm may have closed by itself: the job, file or program changed after it.
    NotYet,
    Cancelled,
    /// Pressed, and carried out.
    Done,
    /// Pressed, and it did not work.
    Failed,
}

/// The toolpath in the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub moves: usize,
    /// The host leaves pieces out of a set this large.
    pub simplified: bool,
    stamp: u64,
}

pub struct State {
    pub job: Job,
    /// Generate is stopped after this long.
    pub generate_limit: Duration,
    pub design: Design,
    pub files: Box<dyn HostFiles>,
    pub form: Form,
    confirm: Option<Open>,
    /// The last confirm, by [`Confirm::name`], and what came of it.
    answered: Option<(&'static str, Answered)>,
    pub trouble: Option<Trouble>,
    pub shown: Option<Shown>,
    /// Made-up data instead of a job, and the made-up design it is for.
    demo: Option<(Stage, Design)>,
    /// The host keeps `person_only` buttons to the person. Not so until it has said it does.
    pub person_clicks: bool,
    settings: Option<PathBuf>,
    /// What SolidCraft was last told is not saved.
    told_unsaved: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct Nothing {}

#[derive(Debug, Default, Deserialize)]
pub struct FileParam {
    pub file: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct StockParams {
    pub side: Option<f64>,
    pub top: Option<f64>,
    /// `corner` or `centre`.
    pub zero: Option<String>,
    /// 54 to 59.
    pub offset: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ToolParams {
    pub diameter: Option<f64>,
    /// A name of CamCraft's catalog.
    pub name: Option<String>,
}

type Done = Result<Value, Trouble>;

fn done(message: &str) -> Done {
    Ok(json!({ "message": message }))
}

/// The answer of a command that opened a confirm: it did nothing yet, and no caller can do the rest.
fn waits(message: &str) -> Done {
    let note = "Nothing is done until the person at the computer clicks in the CamCraft job panel; no command can. \
                camcraft.status says when it was given.";
    Ok(json!({ "message": message, "waiting_for_person": true, "note": note }))
}

impl State {
    pub fn new(connector: Box<dyn Connector>, files: Box<dyn HostFiles>, data: &Path) -> Self {
        Self {
            job: Job::new(connector, data.join("toolpaths")),
            generate_limit: GENERATE_LIMIT,
            design: Design::default(),
            files,
            form: Form::default(),
            confirm: None,
            answered: None,
            trouble: None,
            shown: None,
            demo: None,
            person_clicks: false,
            settings: None,
            told_unsaved: None,
        }
    }

    /// The real one: the installed CamCraft, typed paths, the add-in's own data folder.
    pub fn installed() -> Self {
        let data = std::env::var_os("CRAFT_DATA_DIR").map_or_else(|| std::env::temp_dir().join("camcraft-addin"), PathBuf::from);
        let mut s = Self::new(Box::new(Installed), Box::new(TypedPaths::default()), &data);
        let file = data.join("settings.json");
        if let Some(p) = read_setting(&file) {
            s.form.program = p.path.display().to_string();
            s.job.session.setting = Some(p);
        }
        s.settings = Some(file);
        s
    }

    /// The open confirm, if the job is still what it was opened for.
    pub fn confirm(&self) -> Option<&Confirm> {
        self.open().map(|open| &open.what)
    }

    fn open(&self) -> Option<&Open> {
        self.confirm.as_ref().filter(|open| open.stamp == self.job.stamp)
    }

    /// The id of the button that carries the open confirm out.
    pub fn confirm_button(&self) -> Option<&str> {
        self.open().map(|open| open.go.as_str())
    }

    /// Why nothing that needs the person's own click can be done here; `None` when it can.
    pub fn before_person(&self) -> Option<&'static str> {
        (!self.person_clicks).then_some(NO_PERSON)
    }

    pub fn demo(&self) -> Option<Stage> {
        self.demo.as_ref().map(|(stage, _)| *stage)
    }

    /// The design the panels are about: SolidCraft's, or the demo's own.
    pub fn seen(&self) -> &Design {
        self.demo.as_ref().map_or(&self.design, |(_, design)| design)
    }

    /// Turns the demo on or off. It never takes the place of a real job.
    pub fn switch_demo(&mut self, screen: &dyn Screen) -> Done {
        if self.demo.is_some() {
            self.demo = None;
            self.job.steps = Steps::default();
            self.leave_stage(screen);
            return done("The demo is off.");
        }
        if self.job.is_started() {
            return self.finish(screen, Err(Trouble::ours("There is a job. Save it and choose New job first; the demo would take its place.")));
        }
        self.job.news = None;
        self.show_stage(screen, Stage::Empty)
    }

    fn leave_stage(&mut self, screen: &dyn Screen) {
        self.job.stamp += 1;
        (self.confirm, self.answered, self.trouble, self.form.page) = (None, None, None, None);
        if self.shown.take().is_some() {
            screen.clear();
        }
    }

    fn show_stage(&mut self, screen: &dyn Screen, stage: Stage) -> Done {
        self.leave_stage(screen);
        self.job.steps = stage.steps();
        self.trouble = stage.trouble();
        self.demo = Some((stage, stage.design()));
        self.form.revision += 1;
        if let Some(c) = stage.confirm() {
            self.ask(c);
        }
        // Over a body of the real design, if there is one to draw on.
        if stage.draws()
            && let Some(body) = self.design.bodies.first()
            && let Some(path) = demo::path_over(body)
            && let Ok(set) = cl_text::overlay(&path, "Demo toolpath", &body.name, body.revision)
            && screen.show(&set).is_ok()
        {
            self.shown = Some(Shown { moves: path.moves, simplified: false, stamp: self.job.stamp });
        }
        done("Demo: made-up data.")
    }

    /// In the demo a step only leads to the state after it; `None` when this is no demo.
    fn demo_step(&mut self, screen: &dyn Screen, to: Stage) -> Option<Done> {
        self.demo.is_some().then(|| self.show_stage(screen, to))
    }

    /// What takes the place of a real step: the demo's next state, or, before there is a job, that no
    /// CamCraft is here to take it. Every step says that, also one that would need no CamCraft yet.
    fn instead(&mut self, screen: &dyn Screen, to: Stage) -> Option<Done> {
        if let Some(r) = self.demo_step(screen, to) {
            return Some(r);
        }
        if self.job.is_started() {
            return None;
        }
        let absent = self.job.session.absent()?;
        Some(self.finish(screen, Err(absent)))
    }

    /// Only the person's own click gets here ([`node::person_only`]).
    fn open_releases(&mut self, screen: &dyn Screen) -> Done {
        if let Some(why) = self.before_person() {
            return self.finish(screen, Err(Trouble::ours(why)));
        }
        let r = match screen.open_page(RELEASES) {
            Ok(()) => done("CamCraft's releases page opens in the browser."),
            Err(e) => Err(Trouble::ours(format!("The browser could not be opened ({e}). The address is {RELEASES}"))),
        };
        self.finish(screen, r)
    }

    fn ask(&mut self, what: Confirm) {
        self.answered = Some((what.name(), Answered::NotYet));
        self.confirm = Some(Open { what, stamp: self.job.stamp, go: format!("{}{}", ui::CONFIRM_GO, unguessable()) });
    }

    /// Ends a step: what is out of date leaves the view, and a trouble goes to the panel.
    fn finish(&mut self, screen: &dyn Screen, r: Done) -> Done {
        self.sync(screen);
        if r.is_ok() {
            // On to what the next step needs.
            self.form.page = None;
        }
        self.trouble = r.as_ref().err().filter(|t| **t != Trouble::Stopped).cloned();
        // Another program is where the allowed one was: the trouble says so, and this asks about it.
        if let Some(now) = self.job.session.exchanged.take()
            && self.person_clicks
        {
            self.ask(Confirm::Program(Some(now)));
        }
        r
    }

    fn sync(&mut self, screen: &dyn Screen) {
        let stale = self.job.is_stale(self.seen());
        if self.shown.is_some_and(|s| stale || s.stamp != self.job.stamp) {
            self.shown = None;
            screen.clear();
        }
        if stale {
            self.close_post();
        }
        if self.confirm().is_none() {
            self.confirm = None;
        }
        // SolidCraft keeps the program running and asks before it closes over an unsaved job.
        let unsaved = (self.demo.is_none() && self.job.is_started() && !self.job.is_saved())
            .then(|| self.job.saved_at().and_then(Path::file_name).map_or_else(|| "the job".to_owned(), |n| n.to_string_lossy().into_owned()));
        if unsaved != self.told_unsaved {
            screen.unsaved(unsaved.as_deref());
            self.told_unsaved = unsaved;
        }
    }

    // ---- from the host --------------------------------------------------------------

    pub fn on_bodies(&mut self, screen: &dyn Screen, params: Value) {
        match serde_json::from_value::<Bodies>(params) {
            Ok(b) => {
                let bad = b.bodies.iter().find_map(|x| x.check().err());
                self.design.bodies = b.bodies.into_iter().filter(|x| x.check().is_ok()).collect();
                if let Some(why) = bad {
                    self.trouble = Some(Trouble::ours(format!("SolidCraft sent a body the add-in cannot use: {why}")));
                }
            }
            Err(e) => {
                // An unknown design is not the imported one: everything counts as changed.
                self.design.bodies.clear();
                self.trouble = Some(Trouble::ours(format!("SolidCraft's design could not be read: {e}")));
            }
        }
        self.sync(screen);
    }

    pub fn on_selection(&mut self, params: Value) {
        self.design.selection = match serde_json::from_value::<Selection>(params) {
            Ok(s) if s.check().is_ok() => s,
            _ => Selection { faces: vec![], points: vec![] },
        };
    }

    // ---- commands -------------------------------------------------------------------

    pub fn import(&mut self, screen: &dyn Screen, p: FileParam) -> Done {
        if let Some(r) = self.instead(screen, Stage::Part) {
            return r;
        }
        if let (Some(f), Some(t)) = (p.file, self.files.typed()) {
            t.step = f;
            self.form.revision += 1;
        }
        screen.progress("CamCraft is reading the part");
        let r = self.job.import(&self.design, self.files.as_mut()).and_then(|()| done("The part is in CamCraft."));
        self.finish(screen, r)
    }

    pub fn open_new_job(&mut self, screen: &dyn Screen) -> Done {
        if let Some(r) = self.instead(screen, Stage::Empty) {
            return r;
        }
        let r = if self.job.is_started() && !self.job.is_saved() {
            self.ask_to_lose_the_job(Confirm::NewJob)
        } else {
            self.job.new_job().and_then(|()| done("A new job."))
        };
        self.finish(screen, r)
    }

    pub fn open_restart(&mut self, screen: &dyn Screen) -> Done {
        if let Some(r) = self.instead(screen, Stage::Empty) {
            return r;
        }
        let r = if self.job.is_started() && !self.job.is_saved() {
            self.ask_to_lose_the_job(Confirm::Restart)
        } else {
            self.job.restart().and_then(|()| done("CamCraft was started again."))
        };
        self.finish(screen, r)
    }

    fn ask_to_lose_the_job(&mut self, what: Confirm) -> Done {
        if let Some(why) = self.before_person() {
            return Err(Trouble::ours(why));
        }
        self.ask(what);
        waits("Confirm in the CamCraft job panel: the job is not saved.")
    }

    /// Opens the confirm; it does not touch the machine.
    pub fn open_machine(&mut self, screen: &dyn Screen) -> Done {
        if let Some(r) = self.instead(screen, Stage::Setup) {
            return r;
        }
        if let Some(why) = self.before_person() {
            return self.finish(screen, Err(Trouble::ours(why)));
        }
        self.ask(Confirm::Machine);
        self.finish(screen, waits("Confirm the machine in the CamCraft job panel."))
    }

    pub fn stock(&mut self, screen: &dyn Screen, p: StockParams) -> Done {
        if let Some(r) = self.instead(screen, Stage::Setup) {
            return r;
        }
        let r = self.stock_ask(&p).and_then(|ask| self.job.set_stock(&self.design, ask)).and_then(|()| done("Stock and zero are set."));
        self.finish(screen, r)
    }

    fn stock_ask(&self, p: &StockParams) -> Result<StockAsk, Trouble> {
        let zero = match p.zero.as_deref() {
            None => self.form.zero,
            Some("corner") => Zero::Corner,
            Some("centre") => Zero::Centre,
            Some(_) => return Err(Trouble::ours("The zero is \"corner\" or \"centre\".")),
        };
        let offset = p.offset.map_or(self.form.offset, |g| g.saturating_sub(53));
        Ok(StockAsk { side: p.side.unwrap_or(self.form.side), top: p.top.unwrap_or(self.form.top), zero, offset })
    }

    pub fn tool(&mut self, screen: &dyn Screen, p: ToolParams) -> Done {
        if let Some(r) = self.instead(screen, Stage::Setup) {
            return r;
        }
        let r = self.find_tool(p);
        self.finish(screen, r)
    }

    fn find_tool(&mut self, p: ToolParams) -> Done {
        if let Some(name) = p.name {
            self.job.add_tool(&self.design, &name)?;
            return done("The tool is in the job.");
        }
        let diameter = p.diameter.unwrap_or(self.form.diameter);
        let tools = self.job.end_mills(&self.design, diameter)?;
        if let [(name, _)] = tools.as_slice() {
            self.job.add_tool(&self.design, name)?;
            self.form.tools.clear();
            return done("The tool is in the job.");
        }
        self.form.revision += 1;
        self.form.tool = tools.first().map(|(n, _)| n.clone()).unwrap_or_default();
        self.form.tools = tools;
        let choices: Vec<&str> = self.form.tools.iter().map(|(name, _)| name.as_str()).collect();
        Ok(json!({"message": "Choose one of the end mills in the CamCraft job panel, or by its name.", "added": false, "choices": choices}))
    }

    pub fn pocket(&mut self, screen: &dyn Screen) -> Done {
        if let Some(r) = self.instead(screen, Stage::Pocket) {
            return r;
        }
        let r = self.job.set_pocket(&self.design).and_then(|()| done("The pocket has the picked floor."));
        self.form.revision += 1;
        self.finish(screen, r)
    }

    pub fn generate(&mut self, screen: &dyn Screen) -> Done {
        if let Some(r) = self.instead(screen, Stage::Path) {
            return r;
        }
        screen.progress("CamCraft is calculating the toolpath");
        let wait = Wait {
            limit: Some(self.generate_limit),
            cancelled: &|| screen.cancelled(),
            tick: &|t: Duration| screen.progress(&format!("CamCraft is calculating the toolpath, {} s", t.as_secs())),
        };
        let r = match self.job.generate(&self.design, &wait) {
            Err(Trouble::Stopped) if screen.cancelled() => {
                if self.job.session.is_silent() {
                    self.job.news = Some(format!("Generate was stopped. {SILENT}"));
                }
                Err(Trouble::Stopped)
            }
            // Nobody pressed Stop, so it was the time.
            Err(Trouble::Stopped) => {
                let minutes = self.generate_limit.as_secs() / 60;
                let job = if self.job.session.is_silent() { SILENT } else { "The job is as it was." };
                Err(Trouble::ours(format!("Generate was stopped after {minutes} minutes without a toolpath. {job}")))
            }
            r => r.and_then(|()| self.draw(screen)),
        };
        self.finish(screen, r)
    }

    pub fn show_path(&mut self, screen: &dyn Screen) -> Done {
        if let Some(r) = self.instead(screen, Stage::Path) {
            return r;
        }
        let r = self.draw(screen);
        self.finish(screen, r)
    }

    fn draw(&mut self, screen: &dyn Screen) -> Done {
        let Some((body, revision)) = self.job.steps.part.as_ref().map(|p| (p.body.clone(), p.revision)) else {
            return Err(Trouble::ours("Import the part first."));
        };
        let path = self.job.toolpath(&self.design)?;
        let no = |e: String| Trouble::ours(format!("The toolpath cannot be shown: {e}."));
        let set = cl_text::overlay(&path, "CamCraft toolpath", &body, revision).map_err(no)?;
        screen.show(&set).map_err(no)?;
        self.shown = Some(Shown { moves: path.moves, simplified: path.pieces() > cl_text::HOST_PIECES, stamp: self.job.stamp });
        done("The toolpath is in the view.")
    }

    pub fn verify(&mut self, screen: &dyn Screen) -> Done {
        if let Some(r) = self.instead(screen, Stage::Checked) {
            return r;
        }
        screen.progress("CamCraft is checking the job");
        let r = self.job.verify(&self.design).and_then(|()| {
            if self.form.posts.is_empty() {
                self.form.posts = self.job.post_names()?;
                self.form.revision += 1;
            }
            let mut answer = self.checks_now();
            if let Some(answer) = answer.as_object_mut() {
                answer.insert("message".into(), "CamCraft has checked the job; see Checks.".into());
            }
            Ok(answer)
        });
        self.finish(screen, r)
    }

    /// Verify's result as the Checks panel shows it; `ok` is null while there is none.
    fn checks_now(&self) -> Value {
        let Some(checks) = &self.job.steps.checks else { return json!({"ok": null, "findings": [], "not_checked": []}) };
        let findings: Vec<Value> = checks.findings.iter().map(|f| json!({"text": f.text, "holds_post": f.holds_post})).collect();
        json!({"ok": checks.ok, "findings": findings, "not_checked": checks.not_checked})
    }

    /// The job as the panels show it. It starts nothing and changes nothing.
    pub fn status(&self) -> Value {
        let steps = &self.job.steps;
        let design = self.seen();
        let part = steps.part.as_ref().map(|p| json!({"body": p.body, "as_in_the_design": !self.job.is_stale(design), "notes": p.notes}));
        let pocket = steps.pocket.as_ref().map(|p| {
            let values: Value = p.values.iter().map(|(name, value)| (name.clone(), Value::from(*value))).collect();
            json!({"toolpath": p.status, "needs_generate": p.needs_generate(), "values": values, "notes": p.notes})
        });
        let waiting = self.confirm().map(Confirm::name);
        let last = self.answered.map(|(what, answered)| {
            let answer = match answered {
                Answered::NotYet if waiting.is_some() => "waiting for the person's click",
                Answered::NotYet => "closed without an answer, because something changed after it was opened; start it again",
                Answered::Cancelled => "the person cancelled it",
                Answered::Done => "the person gave it, and it is done",
                Answered::Failed => "the person gave it, but it did not work; see trouble",
            };
            json!({"what": what, "given": matches!(answered, Answered::Done | Answered::Failed), "answer": answer})
        });
        json!({
            "demo": self.demo.is_some(),
            "part": part,
            "machine": steps.machine,
            "stock": steps.stock,
            "work_offset": steps.offset,
            "tool": steps.tool,
            "pocket": pocket,
            "checks": self.checks_now(),
            "posted": steps.posted,
            "saved": self.job.is_saved(),
            "saved_at": self.job.saved_at().map(|p| p.display().to_string()),
            "waiting_for_person": waiting,
            "last_confirm": last,
            "before_generate": self.job.before_generate(design),
            "before_post": self.job.before_post(design),
            "trouble": self.trouble.as_ref().map(|t| format!("{}: {}", t.label(), t.text())),
        })
    }

    pub fn save(&mut self, screen: &dyn Screen, p: FileParam) -> Done {
        if self.demo.is_some() {
            return done("Demo: nothing is saved.");
        }
        if let Some(r) = self.instead(screen, Stage::Empty) {
            return r;
        }
        if let (Some(f), Some(t)) = (p.file, self.files.typed()) {
            t.job = f;
            self.form.revision += 1;
        }
        let r = self.job.save(self.files.as_mut()).and_then(|()| done("The CamCraft job is saved."));
        self.finish(screen, r)
    }

    /// Opens the confirm; it posts nothing, whoever runs the command.
    pub fn open_post(&mut self, screen: &dyn Screen, p: FileParam) -> Done {
        if let Some(r) = self.instead(screen, Stage::Confirm) {
            return r;
        }
        if let Some(why) = self.before_person() {
            return self.finish(screen, Err(Trouble::ours(why)));
        }
        if let (Some(f), Some(t)) = (p.file, self.files.typed()) {
            t.gcode = f;
            self.form.revision += 1;
        }
        let chosen = Some(self.form.post.clone()).filter(|p| !p.is_empty());
        let r = self.job.plan_post(&self.design, chosen.as_deref(), self.files.as_mut()).and_then(|plan| {
            self.ask(Confirm::Post(plan));
            waits("Nothing is posted yet. Confirm in the CamCraft job panel.")
        });
        self.finish(screen, r)
    }

    /// Opens the confirm for the program typed in the panel. Typing alone starts and keeps nothing: a
    /// script can type.
    pub fn open_program(&mut self, screen: &dyn Screen) -> Done {
        if self.demo.is_some() {
            return done("Demo: no program is started.");
        }
        if let Some(why) = self.before_person() {
            return self.finish(screen, Err(Trouble::ours(why)));
        }
        let typed = self.form.program.trim().trim_matches('"');
        let r = if typed.is_empty() { Ok(None) } else { Allowed::now(Path::new(typed), &Places::here()).map(|(program, _)| Some(program)) };
        let r = r.and_then(|program| {
            self.ask(Confirm::Program(program));
            waits("Confirm the program in the CamCraft job panel.")
        });
        self.finish(screen, r)
    }

    /// A confirm's own button: the only way to a machine change, a G-code file, another program or the
    /// end of an unsaved job. Only that of the confirm open now counts; any other leaves it as it is.
    fn carry_out(&mut self, screen: &dyn Screen, button: &str) -> Done {
        if self.confirm_button() != Some(button) {
            let gone = "What was opened for confirmation is not open any more, or the job changed after it. Nothing was done; start it again.";
            return self.finish(screen, Err(Trouble::ours(gone)));
        }
        if let Some(r) = self.demo_step(screen, Stage::Posted) {
            return r;
        }
        let Some(Open { what, .. }) = self.confirm.take() else { return done("") };
        let name = what.name();
        self.answered = Some((name, Answered::Failed));
        if let Some(why) = self.before_person() {
            return self.finish(screen, Err(Trouble::ours(why)));
        }
        let r = match what {
            Confirm::Machine => self.job.set_machine().and_then(|()| done("The machine is set.")),
            Confirm::NewJob => self.job.new_job().and_then(|()| done("A new job.")),
            Confirm::Restart => self.job.restart().and_then(|()| done("CamCraft was started again.")),
            Confirm::Program(program) => self.set_program(program).and_then(|()| done("CamCraft's next start uses this program.")),
            Confirm::Post(plan) => self.job.post(&self.design, &plan).and_then(|()| done("CamCraft wrote the program.")),
        };
        if r.is_ok() {
            self.answered = Some((name, Answered::Done));
        }
        self.finish(screen, r)
    }

    // ---- panel input ----------------------------------------------------------------

    /// One input. Troubles go to the panel, so nothing is returned.
    pub fn input(&mut self, screen: &dyn Screen, node_id: &str, act: &Value, phase: &str) {
        if matches!(phase, "live" | "cancel") {
            return;
        }
        if node::is_activate(act) {
            self.press(screen, node_id);
        } else if let Some((rows, _)) = node::selection(act) {
            if let Some(row) = rows.first() {
                self.form.page = ui::page_of(row);
            }
        } else if let Some(open) = node::expansion(act) {
            self.form.folded = !open;
        } else if let Some(v) = node::set_value(act) {
            self.set(screen, node_id, v);
        }
    }

    fn press(&mut self, screen: &dyn Screen, node_id: &str) {
        // Each step leaves its trouble in the panel.
        let _ = match node_id {
            _ if node_id.starts_with(ui::CONFIRM_GO) => self.carry_out(screen, node_id),
            ui::CONFIRM_CANCEL => self.demo_step(screen, Stage::Checked).unwrap_or_else(|| {
                if let Some(open) = self.confirm.take() {
                    self.answered = Some((open.what.name(), Answered::Cancelled));
                }
                done("")
            }),
            ui::DEMO_LEAVE | ui::DEMO_SHOW => self.switch_demo(screen),
            ui::GET_CAMCRAFT => self.open_releases(screen),
            ui::IMPORT => self.import(screen, FileParam::default()),
            ui::CHOOSE_MACHINE => self.open_machine(screen),
            ui::STOCK => self.stock(screen, StockParams::default()),
            ui::FIND_TOOL => self.tool(screen, ToolParams::default()),
            ui::ADD_TOOL => {
                let name = Some(self.form.tool.clone());
                self.tool(screen, ToolParams { diameter: None, name })
            }
            ui::SAVE => self.save(screen, FileParam::default()),
            ui::POCKET => self.pocket(screen),
            ui::VERIFY => self.verify(screen),
            ui::POST => self.open_post(screen, FileParam::default()),
            ui::PROGRAM_USE => self.open_program(screen),
            _ => done(""),
        };
    }

    fn set(&mut self, screen: &dyn Screen, node_id: &str, v: &Value) {
        let text = || -> String { v.as_str().unwrap_or_default().chars().take(MAX_TEXT).collect() };
        let picked = || v.as_array().and_then(|a| a.first()).and_then(Value::as_str).unwrap_or_default();
        let number = v.as_f64().filter(|n| n.is_finite());
        match node_id {
            ui::DEMO_STAGE => {
                if let (true, Some(stage)) = (self.demo.is_some(), Stage::named(picked())) {
                    let _ = self.show_stage(screen, stage);
                }
            }
            ui::PROGRAM => {
                self.form.program = text();
                // An open confirm would show another path than the field.
                if matches!(self.confirm, Some(Open { what: Confirm::Program(_), .. })) {
                    self.confirm = None;
                }
            }
            ui::STEP_FILE => {
                if let Some(t) = self.files.typed() {
                    t.step = text();
                }
            }
            ui::JOB_FILE => {
                if let Some(t) = self.files.typed() {
                    t.job = text();
                }
            }
            ui::GCODE_FILE => {
                if let Some(t) = self.files.typed() {
                    t.gcode = text();
                }
                self.close_post();
            }
            ui::SIDE => self.form.side = number.unwrap_or(self.form.side),
            ui::TOP => self.form.top = number.unwrap_or(self.form.top),
            ui::DIAMETER => self.form.diameter = number.unwrap_or(self.form.diameter),
            ui::ZERO => self.form.zero = if picked() == "centre" { Zero::Centre } else { Zero::Corner },
            ui::OFFSET => self.form.offset = picked().parse().ok().filter(|n| (1..=6).contains(n)).unwrap_or(self.form.offset),
            ui::TOOL_LIST => {
                if self.form.tools.iter().any(|(n, _)| n == picked()) {
                    self.form.tool = picked().to_owned();
                }
            }
            ui::POST_LIST => {
                let name = picked();
                self.form.post = if self.form.posts.iter().any(|n| n == name) { name.to_owned() } else { String::new() };
                self.close_post();
            }
            _ => {
                if let (Some(setting), Some(n)) = (node_id.strip_prefix(ui::SETTING), number) {
                    if self.demo.is_some() {
                        self.demo_edit(setting, n);
                        return;
                    }
                    let r = self.job.edit_pocket(setting, n).and_then(|()| done(""));
                    // CamCraft's value goes back into the field, also when it refused ours.
                    self.form.revision += 1;
                    let _ = self.finish(screen, r);
                }
            }
        }
    }

    /// An edited setting makes the demo's toolpath old, as it does a real one.
    fn demo_edit(&mut self, setting: &str, value: f64) {
        self.job.steps.checks = None;
        self.job.steps.posted.clear();
        self.trouble = None;
        if let Some(p) = &mut self.job.steps.pocket {
            for (name, now) in &mut p.values {
                if name == setting {
                    *now = value;
                }
            }
            if p.status == "ok" {
                p.status = "stale".into();
            }
        }
    }

    /// The file or post changed under an open confirm.
    fn close_post(&mut self) {
        if matches!(self.confirm, Some(Open { what: Confirm::Post(_), .. })) {
            self.confirm = None;
        }
    }

    /// Only from the confirm.
    fn set_program(&mut self, program: Option<Allowed>) -> Result<(), Trouble> {
        self.form.program = program.as_ref().map(|p| p.path.display().to_string()).unwrap_or_default();
        self.form.revision += 1;
        self.job.session.setting = program;
        // What ran before is not what starts next.
        if !self.job.session.is_running() {
            self.job.session.program = None;
        }
        match &self.settings {
            Some(file) => write_setting(file, self.job.session.setting.as_ref())
                .map_err(|e| Trouble::ours(format!("The CamCraft path is used now but could not be kept: {e}"))),
            None => Ok(()),
        }
    }
}

/// Holds the program the person agreed to, and nothing that was only typed.
const PROGRAM_KEY: &str = "allowed_program";
/// The SHA-256 of that program. Without it, whatever is at the path now asks again.
const PROGRAM_HASH_KEY: &str = "allowed_program_sha256";

fn read_setting(file: &Path) -> Option<Allowed> {
    let text = std::fs::read_to_string(file).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    Some(Allowed { path: text(PROGRAM_KEY).into(), sha256: text(PROGRAM_HASH_KEY) }).filter(|p| !p.path.as_os_str().is_empty())
}

fn write_setting(file: &Path, program: Option<&Allowed>) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let kept = program.map_or_else(|| json!({}), |p| json!({ PROGRAM_KEY: p.path.display().to_string(), PROGRAM_HASH_KEY: p.sha256 }));
    std::fs::write(file, kept.to_string())
}

/// The workspace; `addin.json` repeats it and a test compares the two.
pub fn workspace() -> Workspace {
    let cmd = |command: &str, title: &str, icon: &str| RibbonCommand { command: command.into(), title: title.into(), icon: icon.into() };
    let group = |name: &str, commands: Vec<RibbonCommand>| RibbonGroup { name: name.into(), commands };
    let tab = |name: &str, groups: Vec<RibbonGroup>| RibbonTab { name: name.into(), groups };
    let panel = |module: &str, zone: Zone| Panel { module: module.into(), zone };
    Workspace {
        id: ID.into(),
        name: NAME.into(),
        icon: "extrude_cut".into(),
        ribbon: vec![
            tab(
                "Setup",
                vec![
                    group("Job", vec![cmd("new-job", "New job", "new"), cmd("save-job", "Save job", "save")]),
                    group("Model", vec![cmd("import-part", "Import part", "import")]),
                    group(
                        "Setup",
                        vec![
                            cmd("machine", "Machine", "gear"),
                            cmd("stock", "Stock and work zero", "bounding_solid"),
                            cmd("tool", "Tool", "cylinder"),
                        ],
                    ),
                ],
            ),
            tab("2D", vec![group("2D milling", vec![cmd("pocket", "2D Pocket", "extrude_cut")])]),
            tab(
                "Actions",
                vec![
                    group("Run", vec![cmd("generate", "Generate", "compute"), cmd("show-path", "Show path", "trace")]),
                    group("Check", vec![cmd("verify", "Verify", "inspect")]),
                    group("Output", vec![cmd("post", "Post", "export")]),
                    group("CamCraft", vec![cmd("restart", "Restart CamCraft", "reload"), cmd("demo", "Demo", "display")]),
                ],
            ),
        ],
        panels: vec![panel(ui::JOB, Zone::Left), panel(ui::OPERATION, Zone::Right), panel(ui::CHECKS, Zone::Bottom)],
    }
}

fn file_schema(what: &str) -> Value {
    json!({"type": "object", "properties": {"file": {"type": "string", "description": what}}})
}

/// The add-in, ready to serve.
pub fn build() -> App<State> {
    fn run(r: Done) -> Result<Value, Failure> {
        r.map_err(|t| t.failure())
    }
    let stock = json!({"type": "object", "properties": {
        "side": {"type": "number", "description": "Extra stock on each side, mm"},
        "top": {"type": "number", "description": "Extra stock on top, mm"},
        "zero": {"enum": ["corner", "centre"], "description": "Work zero on the stock's top"},
        "offset": {"type": "integer", "description": "Work offset, 54 to 59"}}});
    let tool = json!({"type": "object", "properties": {
        "diameter": {"type": "number", "description": "End mill diameter, mm"},
        "name": {"type": "string", "description": "A tool name of CamCraft's catalog"}}});
    let mut app = App::new(ID, NAME, env!("CARGO_PKG_VERSION"), State::installed)
        .requires(design::DESIGN, design::MAJOR, design::MINOR)
        .requires(overlay::OVERLAY, overlay::MAJOR, overlay::MINOR)
        .requires(files::NAME, files::MAJOR, files::MINOR)
        .command(
            Command::new("import-part", "Import part", "Gives CamCraft the part as a STEP file.").params_schema(file_schema("The part's STEP file")),
            |s: &mut State, cx, p: FileParam| run(s.import(cx, p)),
        )
        .command(Command::new("new-job", "New job", "Starts an empty job; asks first if this one is not saved."), |s, cx, _: Nothing| {
            run(s.open_new_job(cx))
        })
        .command(
            Command::new("machine", "Machine", "Opens the confirm for CamCraft's 3-axis machine. Changes nothing by itself."),
            |s, cx, _: Nothing| run(s.open_machine(cx)),
        )
        .command(
            Command::new("stock", "Stock and work zero", "Fits the stock to the part and sets the work zero.").params_schema(stock),
            |s, cx, p: StockParams| run(s.stock(cx, p)),
        )
        .command(Command::new("tool", "Tool", "Adds an end mill of CamCraft's catalog.").params_schema(tool), |s, cx, p: ToolParams| {
            run(s.tool(cx, p))
        })
        .command(Command::new("pocket", "2D Pocket", "Makes a pocket down to the picked flat face."), |s, cx, _: Nothing| run(s.pocket(cx)))
        .command(Command::new("generate", "Generate", "CamCraft calculates the toolpath.").cancellable(), |s, cx, _: Nothing| run(s.generate(cx)))
        .command(Command::new("show-path", "Show path", "Shows the toolpath in the view."), |s, cx, _: Nothing| run(s.show_path(cx)))
        .command(Command::new("verify", "Verify", "CamCraft checks the job; answers its findings and what it did not check."), |s, cx, _: Nothing| {
            run(s.verify(cx))
        })
        .command(
            Command::new("post", "Post", "Opens the confirm for the G-code file. Posts nothing by itself.")
                .params_schema(file_schema("The G-code file")),
            |s, cx, p: FileParam| run(s.open_post(cx, p)),
        )
        .command(Command::new("save-job", "Save job", "Saves the CamCraft job.").params_schema(file_schema("The .cc file")), |s, cx, p: FileParam| {
            run(s.save(cx, p))
        })
        .command(Command::new("restart", "Restart CamCraft", "Ends the add-in's own CamCraft and opens the saved job again."), |s, cx, _: Nothing| {
            run(s.open_restart(cx))
        })
        .command(
            Command::new(
                "status",
                "Status",
                "The job as it is: part, machine, stock, tool, pocket, checks, files written, what waits for the person's click and what came of \
                 the last one. Starts and changes nothing.",
            ),
            |s, _, _: Nothing| Ok(s.status()),
        )
        .command(
            Command::new("demo", "Demo", "Fills the panels with made-up data, or takes it away again. Starts nothing and writes nothing."),
            |s, cx, _: Nothing| run(s.switch_demo(cx)),
        )
        .on_ready(|s, ready| s.person_clicks = craft_addin::person_only(ready))
        .on_notify(design::BODIES, |s, cx, v| {
            s.on_bodies(cx, v);
            redraw(s, cx);
        })
        .on_notify(design::SELECTION, |s, cx, v| {
            s.on_selection(v);
            redraw(s, cx);
        })
        .on_intent(|s, cx, _module, node_id, act, phase| {
            s.input(cx, node_id, act, phase);
            Ok(())
        })
        .workspace(workspace());
    for (id, title, tree) in ui::PANELS {
        app = app.panel(id, title, "tool_panel", *tree);
    }
    app
}

/// The SDK redraws after commands and panel input, not after a notification.
fn redraw(s: &State, cx: &Context) {
    for (id, _, tree) in ui::PANELS {
        cx.snapshot(id, tree(s));
    }
}
