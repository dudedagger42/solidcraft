//! Add-ins (feature `addins`, desktop only).
//!
//! An add-in is a separate program in a folder with an `addin.json`, found under
//! `SOLIDCRAFT_ADDINS` (a path list) or `<exe dir>/addins`. SolidCraft checks its folder against
//! what was installed ([`TrustPolicy`]), starts the program in the background, watches that it
//! answers, and stops it when it has not been used for a while. What the user chose per add-in is
//! in [`settings`]. A build that comes with add-ins of its own names them ([`shipped`]).
//!
//! Each add-in is one or more workspaces in the workspace menu beside Design, Drawing and Render
//! ([`workspace`]), with a ribbon of its commands and docked panels the program describes
//! ([`panels`]). It is told of the design's bodies and picks ([`design`]) and draws over them
//! ([`overlay`]). Leaving one keeps the program for a while; a running command keeps it alive.

mod bridge;
mod calls;
mod design;
mod files;
mod leaving;
mod logos;
mod overlay;
mod panels;
mod person;
pub(crate) mod settings;
#[cfg(test)]
mod tests;
mod workspace;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use craft_addin_host::craft_channel::Remedy;
use craft_addin_host::craft_channel::commands::{self, CommandSpec};
use craft_addin_host::craft_channel::design as design_wire;
use craft_addin_host::craft_channel::files as files_wire;
use craft_addin_host::craft_channel::message::core::{self, CapabilityVersion, Product};
use craft_addin_host::craft_channel::message::{Class, Failure};
use craft_addin_host::craft_channel::overlay as overlay_wire;
use craft_addin_host::craft_channel::ui::{self as wire, ModuleDecl};
use craft_addin_host::craft_channel::workspace::{self as ws_wire, Workspace};
use craft_addin_host::trust::Shipped;
use craft_addin_host::{
    AddinProcess, Discovered, Health, HostInfo, Incoming, LaunchSpec, Pending, PinStore, Reason, Status, Supervisor, TrustPolicy, discover,
};
use serde_json::{Value, json};

use crate::SolveApp;
use crate::operations::{AddinWork, Outcome};
pub(crate) use bridge::Bridge;
pub(crate) use calls::{intercept, listed_commands, listed_workspaces};
pub(crate) use leaving::{forget_quit, may_quit, unsaved};
pub(crate) use overlay::{Overlays, overlay_key, overlay_legend, overlays};
pub(crate) use person::{refuse_intents, refuse_script};
use settings::{Policy, Settings};
pub(crate) use workspace::{
    active, active_addin, active_id, active_label, active_logo, enter, leave, previous_layout_id, ribbon, ribbon_tab, run_menu_item, switcher_items,
};

/// How long a frame works on what one add-in sent; the rest waits for the next frame.
const TAKE_FOR: Duration = Duration::from_millis(8);
/// How long the window works on an add-in's messages without ever reaching the last one before the
/// add-in is stopped. Counted in work, so a window that was busy with something else is no reason.
const FLOOD_AFTER: Duration = Duration::from_secs(2);
/// The longest text of an add-in on the status line and its card, in characters.
const MAX_SAID: usize = 500;

/// How long an add-in has to start and answer.
const START_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Default)]
pub(crate) struct State {
    scanned: bool,
    roots: Vec<PathBuf>,
    found: Vec<Discovered>,
    settings: Settings,
    settings_path: Option<PathBuf>,
    page: settings::Page,
    /// What the host installed and trusts, by add-in id (`addin-pins.json` beside the settings).
    pins: Arc<Mutex<PinStore>>,
    /// Why that file could not be read. Nothing starts then: without the record an installed
    /// add-in could not be told from another program with its id.
    pins_unreadable: Option<String>,
    /// The add-ins this build comes with.
    shipped: Vec<Shipped>,
    running: BTreeMap<String, Running>,
    starting: BTreeMap<String, Starting>,
    /// Commands called from outside the window that wait for an add-in to start.
    calls: Vec<calls::Call>,
    /// The commands of the add-ins that ran before, by add-in.
    known: BTreeMap<String, Vec<CommandSpec>>,
    /// The add-in workspace the window shows.
    active: Option<workspace::Active>,
    /// The layout to go back to when leaving could not switch at once (a tool was finishing).
    restore: Option<solidcraft_engine::panels::WorkspaceId>,
    logos: BTreeMap<String, logos::Logo>,
    bridge: Bridge,
    /// Why the last start of an add-in failed, until it is started again.
    failed: BTreeMap<String, Failed>,
    /// How often an add-in was started: tells one start's panels from the next one's.
    starts: u64,
    /// The module ids of add-ins in the window's module runtime.
    registered: BTreeSet<String>,
    /// What add-ins draw over the design.
    overlays: overlay::Shown,
    /// STEP files add-ins asked to have put into the design.
    inserting: Vec<files::Inserting>,
    /// Programs that were told to end, until they have.
    ending: Vec<(String, Receiver<()>)>,
    /// Add-ins whose folder goes once their program has ended.
    removals: Vec<settings::Removal>,
    /// The question before an add-in is ended that has something to lose.
    question: Option<leaving::Question>,
    /// The user agreed to lose it all and quit.
    quit_agreed: bool,
    /// Woken from the channel threads when an add-in sends something.
    ctx: Option<egui::Context>,
}

struct Running {
    sup: Supervisor,
    name: String,
    commands: Vec<CommandSpec>,
    /// The workspaces it declares now; empty for the manifest's.
    workspaces: Vec<Workspace>,
    panels: Vec<panels::Panel>,
    /// What it was told of the design.
    sent: design::Sent,
    /// Intents sent to it.
    seq: u64,
    /// What it was asked and has not answered.
    asked: Vec<Answer>,
    /// How far those are, by request.
    doing: BTreeMap<u64, Doing>,
    /// The watchdog's word on a program that does not answer, until it does again.
    unresponsive: Option<String>,
    /// What it says is not saved (`files.unsaved`).
    unsaved: Option<String>,
    /// How long the frames worked on its messages since one of them reached the last.
    behind: Duration,
    /// Why the program is gone, when it is.
    stopped: Option<String>,
    /// When the user left its workspace; `None` while it is open.
    left_at: Option<Instant>,
}

type Answer = (Asked, Pending);

enum Asked {
    /// To run a command, by its title. `stoppable`: it said that it can be stopped.
    /// `caller`: who waits for the answer, when it was not a button here.
    Command { title: String, stoppable: bool, caller: Option<Box<calls::Caller>> },
    /// What a panel holds, by its module.
    Describe(String),
    /// To take what the user did in a panel: a button there can start work as a command does.
    Panel(String),
}

/// What a request that is not answered yet said of itself.
#[derive(Default)]
struct Doing {
    fraction: Option<f64>,
    message: Option<String>,
    /// The user asked it to stop.
    stopping: bool,
}

/// The key of its row in the list of running operations.
fn work_key(id: &str, request: u64) -> String {
    format!("addin:{id}:{request}")
}

/// What the add-ins do for the user now, for the list of running operations: each command, and what
/// a panel's button started once it reports progress. Only a command can say that it can be stopped.
pub(crate) fn work(app: &SolveApp) -> Vec<AddinWork> {
    let mut out = Vec::new();
    for (id, running) in app.addins.running.iter().filter(|(_, r)| r.stopped.is_none()) {
        for (asked, pending) in &running.asked {
            let doing = running.doing.get(&pending.id);
            let (name, stoppable) = match asked {
                Asked::Command { title, stoppable, .. } => (title, *stoppable),
                Asked::Panel(_) if doing.is_some() => (&running.name, false),
                Asked::Panel(_) | Asked::Describe(_) => continue,
            };
            out.push(AddinWork {
                key: work_key(id, pending.id),
                label: doing.and_then(|d| d.message.clone()).unwrap_or_else(|| name.clone()),
                fraction: doing.and_then(|d| d.fraction),
                stoppable,
                stopping: doing.is_some_and(|d| d.stopping),
            });
        }
    }
    out
}

/// Asks the add-in to stop the work of this row; its answer says how it ended.
pub(crate) fn cancel_work(app: &mut SolveApp, key: &str) {
    for (id, running) in &mut app.addins.running {
        let Some(request) = running.asked.iter().map(|(_, pending)| pending.id).find(|request| work_key(id, *request) == key) else { continue };
        running.doing.entry(request).or_default().stopping = true;
        if let Some(process) = running.sup.current() {
            process.conn.cancel(request);
        }
    }
}

impl Running {
    /// Whether a command, or what the user did in a panel, is not answered yet.
    fn asked_work(&self) -> bool {
        self.asked.iter().any(|(asked, _)| !matches!(asked, Asked::Describe(_)))
    }

    /// Whether it does something for the user now, or waits for the user in one of SolidCraft's
    /// dialogs. What it sent and nobody has read yet may say that it has work that is not saved.
    fn works(&mut self) -> bool {
        self.asked_work() || self.sup.current().is_some_and(|p| p.conn.is_asked() || p.incoming.waiting() > 0)
    }
}

struct Failed {
    text: String,
    /// A developer add-in waits for the user's yes, on a button only the person may press.
    yes: Option<Yes>,
    /// Only the Developer add-ins switch keeps it from starting.
    switch: bool,
}

/// What the user is asked to allow.
#[derive(Clone, Copy, PartialEq)]
enum Yes {
    /// A developer add-in they have not allowed yet.
    New,
    /// One that changed since.
    Changed,
}

impl Yes {
    fn label(self) -> &'static str {
        match self {
            Self::New => tr!("addins.allow"),
            Self::Changed => tr!("addins.trust_build"),
        }
    }
}

struct Started {
    process: AddinProcess,
    modules: Vec<ModuleDecl>,
    commands: Vec<CommandSpec>,
    workspaces: Vec<Workspace>,
}

struct Starting {
    spec: LaunchSpec,
    name: String,
    rx: Receiver<Result<Started, Failure>>,
}

/// The launch check of this host for the add-in in `dir`: pins are the installer's record, the
/// Developer add-ins switch lets an unpinned, unsigned add-in run once the user has allowed it.
fn trust_of(state: &State, dir: Option<&Path>) -> TrustPolicy {
    let root = dir.and_then(|dir| state.roots.iter().find(|root| dir.starts_with(root)));
    let mut trust = TrustPolicy::enforcing(state.pins.clone(), root.cloned());
    trust.developer_addins = state.settings.developer_addins;
    trust.ask_first = true;
    trust.shipped.clone_from(&state.shipped);
    trust
}

/// The add-ins this build comes with: `SOLIDCRAFT_SHIPPED_ADDINS` when it was built, as
/// `<id>=<SHA-256 of its addin.json>`, several with commas between. Their manifests list the SHA-256 of
/// every file, so they are as fixed as the program itself and run without the Developer add-ins
/// switch. SolidCraft's own builds name none.
fn shipped() -> Vec<Shipped> {
    shipped_in(option_env!("SOLIDCRAFT_SHIPPED_ADDINS").unwrap_or_default())
}

fn shipped_in(list: &str) -> Vec<Shipped> {
    let one = |entry: &str| {
        let (id, hash) = entry.trim().split_once('=')?;
        let hex = hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        (hex && !id.is_empty()).then(|| Shipped { id: id.to_owned(), manifest_sha256: hash.to_owned() })
    };
    list.split(',').filter_map(one).collect()
}

/// Where add-ins may write: `addins-data` beside the settings; the host makes one folder per
/// add-in in it, for this user only.
fn data_dir_of(state: &State) -> Option<PathBuf> {
    state.settings_path.as_deref().and_then(Path::parent).map(|d| d.join("addins-data"))
}

fn pins_path(settings: Option<&Path>) -> Option<PathBuf> {
    settings.and_then(Path::parent).map(|d| d.join("addin-pins.json"))
}

/// Reads the pins; a file that is there but cannot be read is remembered as such.
fn load_pins(state: &mut State) {
    let Some(path) = pins_path(state.settings_path.as_deref()) else { return };
    match PinStore::load(&path) {
        Ok(pins) => {
            state.pins = Arc::new(Mutex::new(pins));
            state.pins_unreadable = None;
        }
        Err(e) => {
            log::warn!("add-ins: {} was not read, so no add-in starts: {e}", path.display());
            state.pins_unreadable = Some(e.to_string());
        }
    }
}

fn save_pins(state: &State) {
    if let Some(path) = pins_path(state.settings_path.as_deref())
        && state.pins_unreadable.is_none()
        && let Ok(pins) = state.pins.lock()
        && let Err(e) = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| pins.save(&path))
    {
        log::warn!("add-ins: pins not saved to {}: {e}", path.display());
    }
}

/// What SolidCraft is and offers an add-in.
fn host_info(trust: TrustPolicy, data_dir: Option<PathBuf>) -> HostInfo {
    let offer = |name: &str, major, minor| CapabilityVersion { name: name.into(), major, minor };
    let product = Product { id: "solidcraft".into(), name: "SolidCraft".into(), version: env!("CARGO_PKG_VERSION").into() };
    let offers = vec![
        offer(core::NAME, core::MAJOR, core::MINOR),
        offer(wire::NAME, wire::MAJOR, wire::MINOR),
        offer(commands::NAME, commands::MAJOR, commands::MINOR),
        offer(ws_wire::NAME, ws_wire::MAJOR, ws_wire::MINOR),
        offer(design_wire::DESIGN, design_wire::MAJOR, design_wire::MINOR),
        offer(overlay_wire::OVERLAY, overlay_wire::MAJOR, overlay_wire::MINOR),
        offer(files_wire::NAME, files_wire::MAJOR, files_wire::MINOR),
    ];
    let mut info = HostInfo::new(product, offers, trust);
    info.serves = files_wire::REQUESTS.map(str::to_owned).to_vec();
    info.data_dir = data_dir;
    info
}

fn roots() -> Vec<PathBuf> {
    if let Some(list) = solidcraft_engine::geom::env::var_os("ADDINS") {
        return std::env::split_paths(&list).collect();
    }
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join("addins"))).into_iter().collect()
}

/// Looks for add-ins again, and on the first scan reads the settings and the pins.
fn rescan(state: &mut State) {
    state.roots = roots();
    state.found = discover(&state.roots, &HostInfo::platform_here(), &host_info(TrustPolicy::off(), None).offers);
    state.logos = logos::read_all(installed(state));
    if !state.scanned {
        state.settings_path = settings::path();
        state.settings = settings::load(state.settings_path.as_deref());
        load_pins(state);
        state.shipped = shipped();
    }
    state.scanned = true;
}

/// The first scan, then the add-ins that start with SolidCraft.
fn ensure_scanned(app: &mut SolveApp) {
    if app.addins.scanned {
        return;
    }
    rescan(&mut app.addins);
    let at_startup: Vec<String> = installed(&app.addins)
        .iter()
        .filter_map(|d| id_of(d))
        .filter(|id| app.addins.settings.of(id).policy == Policy::AtStartup)
        .map(str::to_owned)
        .collect();
    for id in at_startup {
        launch(app, &id);
    }
}

fn name_of(d: &Discovered) -> String {
    d.manifest.as_ref().map_or_else(|| d.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), |m| m.name.clone())
}

fn id_of(d: &Discovered) -> Option<&str> {
    d.manifest.as_ref().map(|m| m.id.as_str())
}

/// One folder per add-in id: the one that can start, else the first found. Folders whose manifest
/// cannot be read are listed too, so the user can be told why.
fn installed(state: &State) -> Vec<&Discovered> {
    let mut out: Vec<&Discovered> = Vec::new();
    for d in &state.found {
        let same = id_of(d).and_then(|id| out.iter().position(|o| id_of(o) == Some(id)));
        match same {
            None => out.push(d),
            Some(index) => {
                if let Some(kept) = out.get_mut(index)
                    && matches!((&kept.status, &d.status), (Status::Blocked(_), Status::Available(_)))
                {
                    *kept = d;
                }
            }
        }
    }
    out
}

/// The version of an installed add-in and whether it is on, for a problem report.
pub(crate) fn version_and_switch(app: &SolveApp, id: &str) -> Option<(String, bool)> {
    let manifest = installed(&app.addins).into_iter().find(|d| id_of(d) == Some(id))?.manifest.as_ref()?;
    Some((manifest.version.clone(), app.addins.settings.of(id).enabled))
}

/// The folder an add-in starts from, when it is on and can start here.
fn usable<'a>(state: &'a State, id: &str) -> Option<(&'a Discovered, &'a LaunchSpec)> {
    let d = installed(state).into_iter().find(|d| id_of(d) == Some(id)).filter(|_| state.settings.of(id).enabled)?;
    match &d.status {
        Status::Available(spec) => Some((d, spec)),
        Status::Blocked(_) => None,
    }
}

/// Starts the add-in's program on a background thread; [`poll_starting`] takes it over.
fn launch(app: &mut SolveApp, id: &str) {
    if app.addins.starting.contains_key(id) || app.addins.running.get(id).is_some_and(|r| r.stopped.is_none()) {
        return;
    }
    if app.addins.removals.iter().any(|removal| removal.id == id) {
        return;
    }
    let Some((d, spec)) = usable(&app.addins, id) else { return };
    let (spec, name) = (spec.clone(), name_of(d));
    let info = host_info(trust_of(&app.addins, Some(&d.dir)), data_dir_of(&app.addins));
    if let Some(error) = &app.addins.pins_unreadable {
        let text = tr!("addins.pins_unreadable", name = &name, error = error);
        app.set_localized_status(text.clone(), true);
        app.addins.failed.insert(id.to_owned(), Failed { text, yes: None, switch: false });
        return;
    }
    app.addins.failed.remove(id);
    let (tx, rx) = mpsc::channel();
    let thread_spec = spec.clone();
    let wake = app.addins.ctx.clone();
    let started = std::thread::Builder::new().name(format!("addin-start-{id}")).spawn(move || {
        let _ = tx.send(start_process(&thread_spec, &info, wake.clone()));
        if let Some(ctx) = wake {
            ctx.request_repaint();
        }
    });
    match started {
        Ok(_) => {
            app.addins.starting.insert(id.to_owned(), Starting { spec, name, rx });
        }
        Err(e) => could_not_start(app, id, &name, &core::Code::Internal.failure(e.to_string())),
    }
}

/// Tells the user why the add-in did not start, on the status line and in its panels.
fn could_not_start(app: &mut SolveApp, id: &str, name: &str, failure: &Failure) {
    let text = tr!("addins.could_not_start", name = name, error = &said(failure.message()));
    app.set_localized_status(text.clone(), failure.class() == Class::Defect);
    let asks = matches!(failure, Failure::Block { remedy: Some(Remedy::TrustBuild), .. }) && app.addins.settings.developer_addins;
    let known = || app.addins.pins.lock().is_ok_and(|pins| pins.get(id).is_some_and(|pin| pin.allowed_in.is_some()));
    let yes = asks.then(|| if known() { Yes::Changed } else { Yes::New });
    let switch = matches!(failure, Failure::Block { remedy: Some(Remedy::DeveloperAddins), .. });
    app.addins.failed.insert(id.to_owned(), Failed { text, yes, switch });
}

/// Checks and starts the program, and reads what it declares. Every message it sends later wakes
/// the window.
fn start_process(spec: &LaunchSpec, info: &HostInfo, wake: Option<egui::Context>) -> Result<Started, Failure> {
    let process = AddinProcess::launch(spec, info, START_TIMEOUT)?;
    if let Some(ctx) = wake {
        process.conn.set_waker(Arc::new(move || ctx.request_repaint()));
    }
    let granted = |name: &str, major: u32| process.negotiated.minor(name, major).is_some();
    let modules = if granted(wire::NAME, wire::MAJOR) { ask::<wire::Modules>(&process, wire::MODULES)?.modules } else { Vec::new() };
    let commands = if granted(commands::NAME, commands::MAJOR) { ask::<commands::List>(&process, commands::LIST)?.commands } else { Vec::new() };
    let mut workspaces =
        if granted(ws_wire::NAME, ws_wire::MAJOR) { ask::<ws_wire::Workspaces>(&process, ws_wire::LIST)?.workspaces } else { Vec::new() };
    let ids: Vec<String> = modules.iter().map(|m| m.id.clone()).collect();
    if let Some(problem) = workspaces.iter().find_map(|w| w.check(&ids).err()) {
        log::warn!("add-in {}: its workspaces are taken from its manifest: {problem}", process.hello.addin.id);
        workspaces.clear();
    }
    Ok(Started { process, modules, commands, workspaces })
}

/// One declaration of an add-in that just started.
fn ask<T: serde::de::DeserializeOwned>(process: &AddinProcess, method: &str) -> Result<T, Failure> {
    serde_json::from_value(process.call(method, &json!({}), START_TIMEOUT)?)
        .map_err(|e| core::Code::Protocol.failure(tr!("addins.malformed")).with_detail(format!("{method}: {e}")))
}

fn poll_starting(app: &mut SolveApp) {
    let ids: Vec<String> = app.addins.starting.keys().cloned().collect();
    for id in ids {
        let result = match app.addins.starting.get(&id).map(|s| s.rx.try_recv()) {
            Some(Ok(r)) => r,
            Some(Err(TryRecvError::Empty)) | None => continue,
            Some(Err(TryRecvError::Disconnected)) => Err(core::Code::Internal.failure(tr!("addins.start_lost"))),
        };
        let Some(starting) = app.addins.starting.remove(&id) else { continue };
        match result {
            Ok(started) => adopt(app, &id, starting, started),
            Err(f) => could_not_start(app, &id, &starting.name, &f),
        }
    }
}

/// Takes over a program that started.
fn adopt(app: &mut SolveApp, id: &str, starting: Starting, started: Started) {
    let Started { process, modules, commands, workspaces } = started;
    let dir = starting.spec.trust.as_ref().map(|t| t.dir.clone());
    let mut sup = Supervisor::new(starting.spec, host_info(trust_of(&app.addins, dir.as_deref()), data_dir_of(&app.addins)));
    sup.timeout = START_TIMEOUT;
    sup.adopt(process);
    let panels = panels::adopt(app, id, &starting.name, modules);
    app.addins.known.insert(id.to_owned(), commands.clone());
    let mut running = Running {
        sup,
        name: starting.name,
        commands,
        workspaces,
        panels,
        sent: design::Sent::default(),
        seq: 0,
        asked: Vec::new(),
        doing: BTreeMap::new(),
        unresponsive: None,
        unsaved: None,
        behind: Duration::ZERO,
        stopped: None,
        left_at: Some(Instant::now()),
    };
    if let Some(p) = running.sup.current() {
        let describe = |panel: &panels::Panel| {
            let module = panel.decl.id.clone();
            (Asked::Describe(module.clone()), p.request(wire::DESCRIBE, &wire::Describe { module }))
        };
        running.asked = running.panels.iter().map(describe).collect();
    }
    app.addins.running.insert(id.to_owned(), running);
    // Its workspace was opened before it was ready.
    if let Some(ws) = app.addins.active.as_ref().filter(|a| a.addin == id).map(|a| a.decl.id.clone()) {
        entered(app, id, &ws);
    }
}

/// The user opened one of the add-in's workspaces: the program is told, or started.
fn entered(app: &mut SolveApp, id: &str, ws: &str) {
    // A sketch tool would go on drawing under the add-in's panels. What it drew stays.
    crate::toolbar::finish_tool(app);
    match app.addins.running.get_mut(id).filter(|r| r.stopped.is_none()) {
        Some(r) => {
            r.left_at = None;
            if let Some(p) = r.sup.current() {
                p.set_workspace_shown(true);
                tell(p, ws_wire::ENTER, ws);
            }
        }
        // While the person is asked whether it may run, the panels show the question instead.
        None => {
            if app.addins.question_about(id).is_none() {
                launch(app, id);
            }
        }
    }
}

/// The user left it: the program idles until the grace period ends.
fn left(app: &mut SolveApp, id: &str, ws: &str) {
    if let Some(r) = app.addins.running.get_mut(id) {
        r.left_at = Some(Instant::now());
        if r.stopped.is_none()
            && let Some(p) = r.sup.current()
        {
            p.set_workspace_shown(false);
            tell(p, ws_wire::LEAVE, ws);
        }
    }
}

fn tell(process: &AddinProcess, method: &str, ws: &str) {
    if process.negotiated.minor(ws_wire::NAME, ws_wire::MAJOR).is_some()
        && let Err(e) = process.conn.notify(method, &ws_wire::Switch { id: ws.to_owned() })
    {
        // The reader reports the closed stream; this only says what was not sent.
        log::warn!("add-in {}: {method} was not sent: {}", process.hello.addin.id, e.message());
    }
}

/// Why the add-in's commands cannot run now; `None` when they can.
fn waiting_for(app: &SolveApp, id: &str) -> Option<String> {
    let name = || app.addins.active.as_ref().map_or_else(|| id.to_owned(), |a| a.decl.name.clone());
    if app.addins.starting.contains_key(id) {
        return Some(tr!("addins.starting_tip", name = &name()));
    }
    let why = match app.addins.running.get(id) {
        Some(r) => r.stopped.clone()?,
        None => app.addins.failed.get(id).map_or_else(|| tr!("addins.not_running", name = &name()), |failed| failed.text.clone()),
    };
    Some(tr!("addins.reopen", reason = &why))
}

/// Runs one of the add-in's commands; its answer is taken in [`tick`].
fn run_command(app: &mut SolveApp, id: &str, command: &str) {
    let Some(r) = app.addins.running.get_mut(id).filter(|r| r.stopped.is_none()) else { return };
    let known = r.commands.iter().find(|c| c.name == command);
    let title = known.map_or_else(|| command.to_owned(), |c| c.title.clone());
    let stoppable = known.is_some_and(|c| c.cancellable);
    let Some(p) = r.sup.current() else { return };
    let pending = p.request(commands::RUN, &commands::Run { name: command.to_owned(), params: json!({}) });
    r.asked.push((Asked::Command { title, stoppable, caller: None }, pending));
}

/// Stops the add-in's program off the window thread; [`State::is_ending`] until it has ended.
fn stop(app: &mut SolveApp, id: &str) {
    app.addins.overlays.clear(id, None);
    if let Some(starting) = app.addins.starting.remove(id) {
        end_process(&mut app.addins, id, move || starting.rx.recv().ok()?.ok().map(|started| started.process));
    }
    if let Some(process) = app.addins.running.remove(id).and_then(|mut r| r.sup.take()) {
        end_process(&mut app.addins, id, || Some(process));
    }
}

/// Ends the program that `process` gives, off the window thread.
fn end_process(state: &mut State, id: &str, process: impl FnOnce() -> Option<AddinProcess> + Send + 'static) {
    let (tx, rx) = mpsc::channel();
    let wake = state.ctx.clone();
    let stopping = std::thread::Builder::new().name("addin-stop".into()).spawn(move || {
        if let Some(process) = process() {
            process.shutdown(Duration::from_secs(2));
        }
        let _ = tx.send(());
        if let Some(ctx) = wake {
            ctx.request_repaint();
        }
    });
    match stopping {
        Ok(_) => state.ending.push((id.to_owned(), rx)),
        // The program was handed to the thread that did not start, which ended it.
        Err(e) => log::warn!("add-in {id}: stopped without a farewell: {e}"),
    }
}

impl State {
    /// Whether a program of this add-in was told to end and has not yet.
    fn is_ending(&mut self, id: &str) -> bool {
        self.ending.retain(|(_, ended)| matches!(ended.try_recv(), Err(TryRecvError::Empty)));
        self.ending.iter().any(|(of, _)| of == id)
    }
}

impl State {
    /// Why the person is being asked whether the add-in may run, while they are. To start it again
    /// would ask them about what is in its folder by then, which is not what they looked at; so only
    /// they do that.
    fn question_about(&self, id: &str) -> Option<&str> {
        self.failed.get(id).filter(|failed| failed.yes.is_some() && self.settings.developer_addins).map(|failed| failed.text.as_str())
    }
}

/// Why an add-in is gone, and what went with it.
fn with_loss(why: String, unsaved: Option<&str>) -> String {
    match unsaved {
        Some(what) => tr!("addins.lost_with_it", why = &why, what = what),
        None => why,
    }
}

/// An add-in's own text, as much of it as is shown.
fn said(text: &str) -> String {
    match text.char_indices().nth(MAX_SAID) {
        Some((end, _)) => format!("{}…", text.get(..end).unwrap_or_default()),
        None => text.to_owned(),
    }
}

/// Why the watchdog says an add-in does not answer.
fn reason_text(reason: &Reason) -> String {
    match reason {
        Reason::MissedPings(count) => tr!("addins.no_answer", count = &count.to_string()),
        Reason::WriteStalled => tr!("addins.not_reading").to_owned(),
    }
}

/// Sends what the user did to every running add-in and takes what it sent since the last frame;
/// whether it told the user something.
fn tick(app: &mut SolveApp) -> bool {
    let mut messages = Vec::new();
    let mut questions = Vec::new();
    let (mut behind, mut flooding, mut ended) = (false, Vec::new(), Vec::new());
    for (id, running) in &mut app.addins.running {
        let Some(process) = running.sup.current() else { continue };
        let started = Instant::now();
        // Of each panel only the newest tree: the ones before it would not be seen.
        let mut snapshots: BTreeMap<String, Value> = BTreeMap::new();
        while started.elapsed() < TAKE_FOR
            && let Ok(incoming) = process.incoming.try_recv()
        {
            match incoming {
                Incoming::Notify { method, params } if method == core::LOG => {
                    log::info!("add-in {id}: {}", params.get("message").and_then(Value::as_str).unwrap_or_default());
                }
                Incoming::Notify { method, params } if method == wire::SNAPSHOT => {
                    let module = params.get("module").and_then(Value::as_str).unwrap_or_default().to_owned();
                    snapshots.insert(module, params);
                }
                Incoming::Notify { method, params } if overlay::takes(&method) => {
                    match app.addins.overlays.take(id, &method, params, &running.sent) {
                        Ok(told) => told.iter().for_each(|told| overlay::tell(process, told)),
                        Err(e) => {
                            log::warn!("add-in {id}: {method}: {e}");
                            messages.push((tr!("addins.overlay_refused", name = &running.name, error = &e), true));
                        }
                    }
                }
                Incoming::Notify { method, params } if method == files_wire::UNSAVED => running.unsaved = files::unsaved(id, params),
                Incoming::Notify { method, params } if method == core::PROGRESS => match serde_json::from_value::<core::Progress>(params) {
                    // One that was answered meanwhile is not under way.
                    Ok(p) if running.asked.iter().any(|(_, pending)| pending.id == p.request) => {
                        for (asked, _) in running.asked.iter_mut().filter(|(_, pending)| pending.id == p.request) {
                            if let Asked::Command { caller: Some(caller), .. } = asked {
                                caller.heard = Instant::now();
                            }
                        }
                        let doing = running.doing.entry(p.request).or_default();
                        doing.fraction = p.fraction;
                        doing.message = p.message.map(|m| said(&m));
                    }
                    Ok(_) => {}
                    Err(e) => log::warn!("add-in {id}: {method} was not read: {e}"),
                },
                Incoming::Notify { .. } => {}
                Incoming::Request { id: request, method, params } => {
                    questions.push((id.clone(), method, params, process.conn.reply_to(request)));
                }
                Incoming::Health(Health::NotResponding(reason)) => {
                    let text = tr!("addins.not_responding", name = &running.name, reason = &reason_text(&reason));
                    messages.push((text.clone(), true));
                    running.unresponsive = Some(text);
                }
                Incoming::Health(Health::Responsive) => running.unresponsive = None,
                Incoming::Refused { method } => log::warn!("add-in {id}: asked for {method}, which it was not granted"),
                Incoming::Closed { reason } => {
                    let text = match reason {
                        Some(reason) => tr!("addins.stopped_because", name = &running.name, reason = &reason),
                        None => tr!("addins.stopped", name = &running.name),
                    };
                    let text = with_loss(text, running.unsaved.as_deref());
                    messages.push((text.clone(), true));
                    app.addins.overlays.clear(id, None);
                    running.stopped = Some(text);
                }
            }
        }
        for snapshot in snapshots.into_values() {
            match serde_json::from_value(snapshot) {
                Ok(snapshot) => panels::accept(&running.panels, snapshot),
                Err(e) => log::warn!("add-in {id}: a panel's tree was not read: {e}"),
            }
        }
        if process.incoming.waiting() == 0 {
            running.behind = Duration::ZERO;
        } else {
            behind = true;
            running.behind += started.elapsed();
            if running.behind >= FLOOD_AFTER && running.stopped.is_none() {
                let text = with_loss(tr!("addins.flooded", name = &running.name), running.unsaved.as_deref());
                messages.push((text.clone(), true));
                app.addins.overlays.clear(id, None);
                running.stopped = Some(text);
                flooding.push(id.clone());
            }
        }
        if running.stopped.is_none() {
            panels::send_input(&running.panels, process, &mut running.seq, &mut running.asked);
        }
        let mut waiting = Vec::new();
        for (mut asked, pending) in std::mem::take(&mut running.asked) {
            let Some(answer) = pending.try_take() else {
                if let Asked::Command { caller, .. } = &mut asked
                    && caller.take_if(|caller| caller.gave_up()).is_some()
                {
                    process.conn.cancel(pending.id);
                    running.doing.entry(pending.id).or_default().stopping = true;
                }
                waiting.push((asked, pending));
                continue;
            };
            running.doing.remove(&pending.id);
            if let Asked::Command { caller: Some(caller), .. } = &mut asked {
                caller.answer(&answer);
            }
            let outcome = match &answer {
                Ok(_) => Outcome::Done,
                Err(f) if f.class() == Class::Stopped => Outcome::Cancelled,
                Err(f) => Outcome::Failed(said(f.message())),
            };
            ended.push((work_key(id, pending.id), outcome));
            let text = match (asked, answer) {
                (Asked::Command { .. }, Ok(_)) => continue,
                (Asked::Describe(module) | Asked::Panel(module), Ok(answer)) => {
                    panels::answered(&running.panels, &module, answer);
                    continue;
                }
                // The end of the program is reported once, not once per question.
                (_, Err(_)) if running.stopped.is_some() => continue,
                (Asked::Command { title, .. }, Err(f)) if f.class() == Class::Stopped => (tr!("operations.cancelled", name = &title), false),
                (Asked::Command { title, .. }, Err(f)) => {
                    (tr!("addins.command_failed", name = &running.name, command = &title, error = &said(f.message())), f.class() == Class::Defect)
                }
                (Asked::Describe(_) | Asked::Panel(_), Err(f)) => {
                    (tr!("addins.failed", name = &running.name, error = &said(f.message())), f.class() == Class::Defect)
                }
            };
            messages.push(text);
        }
        running.asked = waiting;
    }
    for (key, outcome) in ended {
        crate::operations::ended(app, &key, outcome);
    }
    let told = !messages.is_empty();
    for (text, error) in messages {
        app.set_localized_status(text, error);
    }
    for id in flooding {
        // What it still sends is dropped with it; the card and the panels keep the reason.
        let Some(running) = app.addins.running.get_mut(&id) else { continue };
        running.asked.clear();
        running.doing.clear();
        if let Some(process) = running.sup.take() {
            end_process(&mut app.addins, &id, || Some(process));
        }
    }
    for (id, method, params, reply) in questions {
        files::asked(app, &id, &method, params, reply);
    }
    files::poll(app);
    told || behind
}

/// Idle add-ins stop after the grace period, unless one still works, has work that is not saved, or
/// the user chose to keep it.
fn stop_idle(app: &mut SolveApp, ctx: &egui::Context) {
    let idle = app.addins.settings.idle();
    let State { running, settings, .. } = &mut app.addins;
    let left: Vec<(String, Duration)> = running
        .iter_mut()
        .filter_map(|(id, r)| (settings.of(id).policy == Policy::WhenOpen && r.unsaved.is_none() && !r.works()).then_some((id, r)))
        .filter_map(|(id, r)| r.left_at.map(|t| (id.clone(), idle.saturating_sub(t.elapsed()))))
        .collect();
    let mut next: Option<Duration> = None;
    for (id, wait) in left {
        if wait.is_zero() {
            log::info!("add-in {id}: idle, stopping");
            stop(app, &id);
        } else {
            next = Some(next.map_or(wait, |n| n.min(wait)));
        }
    }
    // Woken again when the next idle add-in is due.
    if let Some(wait) = next {
        ctx.request_repaint_after(wait + Duration::from_millis(50));
    }
}

/// The add-ins' part of a frame: start, take what arrived, idle out.
pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    if app.addins.ctx.is_none() {
        app.addins.ctx = Some(ctx.clone());
    }
    ensure_scanned(app);
    logos::upload(app, ctx);
    let starting = app.addins.starting.len();
    poll_starting(app);
    calls::send_waiting(app);
    workspace::retry_restore(app, ctx);
    panels::take_input(app);
    design::sync(app);
    let told = tick(app);
    // The ribbon and the panels were drawn before this: what changed shows in the next frame.
    if panels::prepare(app) || told || app.addins.starting.len() != starting {
        ctx.request_repaint();
    }
    stop_idle(app, ctx);
    settings::poll_removals(app, ctx);
    leaving::show(app, ctx);
}
