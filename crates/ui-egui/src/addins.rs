//! Add-ins (feature `addins`, desktop only).
//!
//! An add-in is a separate program in a folder with an `addin.json`, found under
//! `SOLIDCRAFT_ADDINS` (a path list) or `<exe dir>/addins`. SolidCraft checks its folder against
//! what was installed ([`TrustPolicy`]), starts the program in the background, watches that it
//! answers, and stops it when it has not been used for a while. What the user chose per add-in is
//! in [`settings`].

pub(crate) mod settings;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use craft_addin_host::craft_channel::commands;
use craft_addin_host::craft_channel::message::core::{self, CapabilityVersion, Product};
use craft_addin_host::craft_channel::message::{Class, Failure};
use craft_addin_host::craft_channel::ui as wire;
use craft_addin_host::craft_channel::workspace as ws_wire;
use craft_addin_host::{
    AddinProcess, Discovered, Health, HostInfo, Incoming, LaunchSpec, PinStore, Reason, Status, Supervisor, TrustPolicy, discover,
};
use serde_json::Value;

use crate::SolveApp;
use settings::{Policy, Settings};

/// How long an add-in has to start and answer.
const START_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Default)]
pub(crate) struct State {
    scanned: bool,
    roots: Vec<PathBuf>,
    found: Vec<Discovered>,
    settings: Settings,
    settings_path: Option<PathBuf>,
    /// What the host installed and trusts, by add-in id (`addin-pins.json` beside the settings).
    pins: Arc<Mutex<PinStore>>,
    /// Why that file could not be read. Nothing starts then: without the record an installed
    /// add-in could not be told from another program with its id.
    pins_unreadable: Option<String>,
    running: BTreeMap<String, Running>,
    starting: BTreeMap<String, Starting>,
    /// Woken from the channel threads when an add-in sends something.
    ctx: Option<egui::Context>,
}

struct Running {
    sup: Supervisor,
    name: String,
    /// Why the program is gone, when it is.
    stopped: Option<String>,
    /// Since when it is not in use; `None` while it is.
    left_at: Option<Instant>,
}

struct Starting {
    spec: LaunchSpec,
    name: String,
    rx: Receiver<Result<AddinProcess, Failure>>,
}

/// The launch check of this host for the add-in in `dir`: pins are the installer's record, the
/// Developer add-ins switch lets an unpinned, unsigned add-in run and pins it on first use.
fn trust_of(state: &State, dir: Option<&Path>) -> TrustPolicy {
    let root = dir.and_then(|dir| state.roots.iter().find(|root| dir.starts_with(root)));
    let mut trust = TrustPolicy::enforcing(state.pins.clone(), root.cloned());
    trust.developer_addins = state.settings.developer_addins;
    trust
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
    ];
    let mut info = HostInfo::new(product, offers, trust);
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
    if !state.scanned {
        state.settings_path = settings::path();
        state.settings = settings::load(state.settings_path.as_deref());
        load_pins(state);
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
    let Some((d, spec)) = usable(&app.addins, id) else { return };
    let (spec, name) = (spec.clone(), name_of(d));
    let info = host_info(trust_of(&app.addins, Some(&d.dir)), data_dir_of(&app.addins));
    if let Some(error) = &app.addins.pins_unreadable {
        let text = tr!("addins.pins_unreadable", name = &name, error = error);
        app.set_localized_status(text, true);
        return;
    }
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
        Err(e) => app.set_localized_status(tr!("addins.could_not_start", name = &name, error = &e.to_string()), true),
    }
}

/// Checks and starts the program. Every message it sends later wakes the window.
fn start_process(spec: &LaunchSpec, info: &HostInfo, wake: Option<egui::Context>) -> Result<AddinProcess, Failure> {
    let process = AddinProcess::launch(spec, info, START_TIMEOUT)?;
    if let Some(ctx) = wake {
        process.conn.set_waker(Arc::new(move || ctx.request_repaint()));
    }
    Ok(process)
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
            Ok(process) => adopt(app, &id, starting, process),
            Err(f) => {
                let text = tr!("addins.could_not_start", name = &starting.name, error = f.message());
                app.set_localized_status(text, f.class() == Class::Defect);
            }
        }
    }
}

/// Takes over a program that started.
fn adopt(app: &mut SolveApp, id: &str, starting: Starting, process: AddinProcess) {
    // A developer add-in is pinned on its first launch, so the next one is checked against it.
    if let Some(v) = process.verified.as_ref().filter(|v| v.first_use) {
        if let Ok(mut pins) = app.addins.pins.lock() {
            pins.set(id, v.pin.clone());
        }
        save_pins(&app.addins);
    }
    let dir = starting.spec.trust.as_ref().map(|t| t.dir.clone());
    let mut sup = Supervisor::new(starting.spec, host_info(trust_of(&app.addins, dir.as_deref()), data_dir_of(&app.addins)));
    sup.timeout = START_TIMEOUT;
    sup.adopt(process);
    let running = Running { sup, name: starting.name, stopped: None, left_at: Some(Instant::now()) };
    app.addins.running.insert(id.to_owned(), running);
}

/// Stops the add-in's program off the window thread.
fn stop(app: &mut SolveApp, id: &str) {
    app.addins.starting.remove(id);
    if let Some(mut r) = app.addins.running.remove(id)
        && let Some(p) = r.sup.take()
    {
        let stopping = std::thread::Builder::new().name("addin-stop".into()).spawn(move || p.shutdown(Duration::from_secs(2)));
        if let Err(e) = stopping {
            // The program was handed to the thread that did not start, which ended it.
            log::warn!("add-in {id}: stopped without a farewell: {e}");
        }
    }
}

/// Why the watchdog says an add-in does not answer.
fn reason_text(reason: &Reason) -> String {
    match reason {
        Reason::MissedPings(count) => tr!("addins.no_answer", count = &count.to_string()),
        Reason::WriteStalled => tr!("addins.not_reading").to_owned(),
    }
}

/// Takes what every running add-in sent since the last frame.
fn tick(app: &mut SolveApp) {
    let mut messages = Vec::new();
    for (id, running) in &mut app.addins.running {
        let Some(process) = running.sup.current() else { continue };
        while let Ok(incoming) = process.incoming.try_recv() {
            match incoming {
                Incoming::Notify { method, params } if method == core::LOG => {
                    log::info!("add-in {id}: {}", params.get("message").and_then(Value::as_str).unwrap_or_default());
                }
                Incoming::Notify { .. } => {}
                Incoming::Health(Health::NotResponding(reason)) => {
                    messages.push(tr!("addins.not_responding", name = &running.name, reason = &reason_text(&reason)));
                }
                Incoming::Health(Health::Responsive) => {}
                Incoming::Refused { method } => log::warn!("add-in {id}: asked for {method}, which it was not granted"),
                Incoming::Closed { reason } => {
                    let text = match reason {
                        Some(reason) => tr!("addins.stopped_because", name = &running.name, reason = &reason),
                        None => tr!("addins.stopped", name = &running.name),
                    };
                    messages.push(text.clone());
                    running.stopped = Some(text);
                }
            }
        }
    }
    for text in messages {
        app.set_localized_status(text, true);
    }
}

/// Idle add-ins stop after the grace period, unless the user chose to keep them.
fn stop_idle(app: &mut SolveApp, ctx: &egui::Context) {
    let idle = app.addins.settings.idle();
    let left: Vec<(String, Duration)> = app
        .addins
        .running
        .iter()
        .filter(|(id, _)| app.addins.settings.of(id).policy == Policy::WhenOpen)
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
    poll_starting(app);
    tick(app);
    stop_idle(app, ctx);
}
