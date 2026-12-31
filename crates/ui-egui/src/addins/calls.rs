//! Add-in commands called from outside the window (MCP, a device app, any client of the control
//! channel) as `<add-in>.<command>`: `engine.execute` runs them, and the add-in's answer is the
//! reply. An add-in that does not run is started first.
//!
//! The caller always gets an answer: the add-in's, or why there is none. A call waits at most
//! [`SILENT_FOR`] without a word from the add-in; [`Caller`] answers when it is dropped.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use solidcraft_control::ControlRequest;
use solidcraft_engine::addins::{AddinCommand, Workspace as ListedWorkspace, may_add};

use super::*;

/// Calls of one add-in that wait for an answer at a time.
const MAX_CALLS: usize = 16;
/// How long an add-in may work on a call without reporting progress.
const SILENT_FOR: Duration = Duration::from_secs(600);

/// Who asked for a command, and waits for its answer.
pub(super) struct Caller {
    /// The command's id, as the reply names it.
    id: String,
    /// Taken by the one answer it gets.
    request: Option<ControlRequest>,
    /// Its client cancelled it (`control.cancel`).
    cancelled: Arc<AtomicBool>,
    /// When the add-in last said something about it.
    pub heard: Instant,
}

impl Caller {
    fn new(id: String, request: ControlRequest, ctx: &egui::Context) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let (flag, wake) = (cancelled.clone(), ctx.clone());
        request.ticket.on_stop(move || {
            flag.store(true, Ordering::Release);
            wake.request_repaint();
        });
        request.ticket.computing(false);
        Self { id, request: Some(request), cancelled, heard: Instant::now() }
    }

    fn reply(&mut self, reply: Value) {
        if let Some(request) = self.request.take() {
            let _ = request.reply.send(reply);
        }
    }

    fn refuse(&mut self, why: &str) {
        self.reply(json!({"ok": false, "error": format!("{}: {why}", self.id)}));
    }

    /// Passes the add-in's answer on.
    pub fn answer(&mut self, answer: &Result<Value, Failure>) {
        match answer {
            Ok(Value::Null) => self.reply(json!({"ok": true, "result": {}})),
            Ok(result) => self.reply(json!({"ok": true, "result": result})),
            Err(failure) => self.refuse(&said(failure.message())),
        }
    }

    /// Whether nobody waits for the answer any more, or it took too long: the caller has been told,
    /// and the add-in is to stop.
    pub fn gave_up(&mut self) -> bool {
        if self.cancelled.load(Ordering::Acquire) {
            let error =
                format!("stopped: `{}` was cancelled (control.cancel); the add-in was told to stop, and what it did until then stays", self.id);
            self.reply(json!({"ok": false, "cancelled": true, "error": error}));
        } else if self.heard.elapsed() >= SILENT_FOR {
            self.refuse(&format!("the add-in said nothing for {} minutes, so it was told to stop", SILENT_FOR.as_secs() / 60));
        }
        self.request.is_none()
    }
}

impl Drop for Caller {
    fn drop(&mut self) {
        self.refuse("the add-in ended before it answered");
    }
}

/// A call that waits until its add-in has started.
pub(super) struct Call {
    addin: String,
    command: String,
    params: Value,
    caller: Caller,
}

/// The command `request` runs, as sent.
fn command_of(step: &Value) -> Option<&str> {
    step.get("command").or_else(|| step.get("id")).and_then(Value::as_str)
}

/// The add-in and its command that `id` names; `None` for everything that is not an add-in's.
fn split(app: &SolveApp, id: &str) -> Option<(String, String)> {
    let (addin, command) = solidcraft_engine::normalize_command_id(id)?.split_once('.')?;
    let known = offering(&app.addins);
    let addin = known.into_iter().find(|known| known.eq_ignore_ascii_case(addin))?;
    may_add(&app.session, &addin).then(|| (addin, command.to_owned()))
}

/// The add-ins whose commands are listed: those that are on and can run here.
fn offering(state: &State) -> BTreeSet<String> {
    let usable = installed(state).into_iter().filter_map(id_of).filter(|id| usable(state, id).is_some());
    usable.map(str::to_owned).chain(state.running.iter().filter(|(_, r)| r.stopped.is_none()).map(|(id, _)| id.clone())).collect()
}

/// Answers a request that runs an add-in's command, now or once the add-in has; gives every other
/// request back. `shown`: it is for the design the window shows, the only one add-ins know.
pub(crate) fn intercept(app: &mut SolveApp, ctx: &egui::Context, request: ControlRequest, shown: bool) -> Option<ControlRequest> {
    let refuse = |request: &ControlRequest, why: String| {
        let _ = request.reply.send(json!({"ok": false, "error": why}));
        None
    };
    if request.method == "engine.batch" {
        // Refused before anything ran, so its client sends the steps one by one.
        let steps = request.params.get("commands").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let addins =
            steps.iter().take(10_000).enumerate().find_map(|(i, step)| command_of(step).filter(|id| split(app, id).is_some()).map(|id| (i, id)));
        return match addins {
            Some((i, id)) => refuse(&request, format!("engine.batch unavailable: step {i} ({id}) runs in an add-in")),
            None => Some(request),
        };
    }
    if !matches!(request.method.as_str(), "engine.execute" | "command") {
        return Some(request);
    }
    let Some((addin, command)) = command_of(&request.params).and_then(|id| split(app, id)) else { return Some(request) };
    let id = format!("{addin}.{command}");
    if !shown {
        return refuse(&request, format!("{id}: an add-in works with the design the window shows; show this one first (document.activate)"));
    }
    let params = request.params.get("params").filter(|p| !p.is_null()).cloned().unwrap_or_else(|| json!({}));
    if let Err(why) = within_folders(app, &request, &params) {
        return refuse(&request, format!("{id}: {why}"));
    }
    let waiting = app.addins.calls.iter().filter(|call| call.addin == addin).count();
    if waiting + app.addins.running.get(&addin).map_or(0, |r| r.asked.len()) >= MAX_CALLS {
        return refuse(&request, format!("{id}: the add-in still works on {MAX_CALLS} requests; try again when it has answered some"));
    }
    // The person is being asked whether it may run. Another try would put the question to them about
    // what is in its folder now, which is not what they looked at.
    if let Some(asks) = app.addins.failed.get(&addin).filter(|failed| failed.yes.is_some()) {
        let why = format!("{id}: {} Only the person at the computer can allow it.", asks.text);
        return refuse(&request, why);
    }
    launch(app, &addin);
    app.addins.calls.push(Call { addin, command, params, caller: Caller::new(id, request, ctx) });
    send_waiting(app);
    ctx.request_repaint();
    None
}

/// A caller limited to folders may not have an add-in read or write a file outside them, nor work
/// with a shown design that is saved outside them.
fn within_folders(app: &SolveApp, request: &ControlRequest, params: &Value) -> Result<(), String> {
    fn paths<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
        match value {
            Value::String(text) => out.extend(path_in(text)),
            Value::Array(items) => items.iter().for_each(|item| paths(item, out)),
            Value::Object(fields) => fields.values().for_each(|field| paths(field, out)),
            _ => {}
        }
    }
    let mut named = Vec::new();
    paths(params, &mut named);
    let scope = crate::control::request_scope_for_control(&app.session, request)?;
    solidcraft_engine::io::vfs::scoped(scope, || named.iter().try_for_each(|path| solidcraft_engine::io::vfs::check(path).map_err(|e| e.to_string())))
}

/// The path `text` may be to an add-in, which may take quotes and spaces around it for nothing.
fn path_in(text: &str) -> Option<&str> {
    let text = text.trim_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\''));
    let drive = matches!(text.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    let leads_away = text.starts_with(['/', '~']) || text.contains('\\') || text.contains("://") || text.split('/').any(|part| part == "..");
    (drive || leads_away || Path::new(text).is_absolute()).then_some(text)
}

/// Sends the calls whose add-in runs, and answers those whose add-in did not start.
pub(super) fn send_waiting(app: &mut SolveApp) {
    let mut waiting = Vec::new();
    for mut call in std::mem::take(&mut app.addins.calls) {
        if call.caller.gave_up() {
            continue;
        }
        if app.addins.starting.contains_key(&call.addin) {
            waiting.push(call);
        } else if app.addins.running.get(&call.addin).is_some_and(|r| r.stopped.is_none()) {
            send(app, call);
        } else {
            let why = app.addins.failed.get(&call.addin).map(|failed| failed.text.clone());
            call.caller.refuse(&why.unwrap_or_else(|| "the add-in does not run".to_owned()));
        }
    }
    app.addins.calls.extend(waiting);
}

fn send(app: &mut SolveApp, call: Call) {
    let Call { addin, command, params, mut caller } = call;
    let Some(running) = app.addins.running.get_mut(&addin) else { return };
    let Some(spec) = running.commands.iter().find(|c| c.name.eq_ignore_ascii_case(&command)) else {
        let names: Vec<String> = running.commands.iter().take(40).map(|c| format!("{addin}.{}", c.name)).collect();
        return caller.refuse(&format!("unknown command; {} has {}", running.name, names.join(", ")));
    };
    if !params.is_object() {
        return caller.refuse("`params` must be a JSON object");
    }
    if spec.params.is_object()
        && let Err(e) = craft_plugin::check_input(&spec.params, &params)
    {
        return caller.refuse(&e.to_string());
    }
    let (name, title, stoppable) = (spec.name.clone(), spec.title.clone(), spec.cancellable);
    let Some(process) = running.sup.current() else { return };
    caller.heard = Instant::now();
    let pending = process.request(commands::RUN, &commands::Run { name, params });
    running.asked.push((Asked::Command { title, stoppable, caller: Some(caller) }, pending));
}

/// The add-ins' commands for the registry. What an add-in takes is known once it has run; before
/// that its commands are the buttons its manifest declares.
pub(crate) fn listed_commands(app: &SolveApp) -> Vec<AddinCommand> {
    let mut out: Vec<AddinCommand> = Vec::new();
    for id in offering(&app.addins).into_iter().filter(|id| may_add(&app.session, id)) {
        let found = installed(&app.addins).into_iter().find(|d| id_of(d) == Some(id.as_str()));
        let name = found.map(name_of).or_else(|| app.addins.running.get(&id).map(|r| r.name.clone())).unwrap_or_else(|| id.clone());
        let disabled = app.addins.failed.get(&id).filter(|failed| failed.yes.is_some()).map(|failed| failed.text.clone());
        let mut add = |command: &str, label: &str, description: String, input: Option<Value>| {
            let id = format!("{id}.{command}");
            if solidcraft_engine::normalize_command_id(&id).is_some() && !out.iter().any(|c| c.id.eq_ignore_ascii_case(&id)) {
                out.push(AddinCommand { id, addin: name.clone(), label: said(label), description, input, disabled: disabled.clone() });
            }
        };
        if let Some(specs) = app.addins.running.get(&id).map(|r| &r.commands).or_else(|| app.addins.known.get(&id)) {
            for c in specs {
                let input = if c.params.is_object() { c.params.clone() } else { json!({"type": "object"}) };
                add(&c.name, &c.title, said(&c.description), Some(input));
            }
        } else {
            let tabs = workspace::declarations(app, &id).iter().flat_map(|w| &w.ribbon);
            for c in tabs.flat_map(|tab| &tab.groups).flat_map(|group| &group.commands) {
                add(&c.command, &c.title, format!("Starts {name}, which then tells what this command takes."), None);
            }
        }
    }
    out
}

/// The add-ins' workspaces for the registry.
pub(crate) fn listed_workspaces(app: &SolveApp) -> Vec<ListedWorkspace> {
    let of = |id: String| {
        let about = installed(&app.addins).into_iter().find(|d| id_of(d) == Some(id.as_str())).and_then(|d| d.manifest.as_ref());
        let about = about.map(|m| said(&m.description)).unwrap_or_default();
        let families = if may_add(&app.session, &id) { vec![id.clone()] } else { Vec::new() };
        workspace::declarations(app, &id)
            .iter()
            .map(|w| ListedWorkspace { id: workspace::host_id(&id, &w.id), name: w.name.clone(), about: about.clone(), families: families.clone() })
            .collect::<Vec<_>>()
    };
    offering(&app.addins).into_iter().flat_map(of).collect()
}
