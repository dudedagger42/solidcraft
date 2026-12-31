//! A built-in tool's commands, called from outside the window (MCP, a device app, any client of the
//! control channel) as an add-in's are: `engine.execute` runs them, and the caller always gets an
//! answer. Work that takes longer than a frame is asked for its result once a frame ([`Work`]).
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use solidcraft_control::ControlRequest;
use solidcraft_engine::addins::AddinCommand;

use super::{Tool, is_on};
use crate::SolveApp;

/// The longest a command may work before it is stopped.
const LONGEST: Duration = Duration::from_secs(3600);
/// Commands that work at a time, of all tools.
const MAX_WORKING: usize = 16;
/// How soon the window looks at them again when nothing else draws it.
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// One command. `label` and `description` are English: they are read by agents.
pub(crate) struct ToolCommand {
    /// `<family>.<name>`, the family one of its tool's [`Tool::families`].
    pub id: &'static str,
    pub label: &'static str,
    /// What it does and answers, with the units.
    pub description: &'static str,
    /// The JSON Schema of its parameters, an object. They are checked against it before `run`.
    pub input: fn() -> Value,
    /// It changes neither the design nor what the tool holds, so the Assistant runs it unasked, also
    /// while it only plans. A debug build stops at one that changed the design all the same.
    pub read_only: bool,
    /// It reads or writes files: those its parameters name, or one the tool was told before. It is not for a caller that may use some folders
    /// only, which the tool would not hold to them.
    pub files: bool,
    /// Runs on the window's thread, with the design shown. It never waits: what takes longer is
    /// [`Answer::Later`]. The tool's workspace need not be open.
    pub run: fn(&mut SolveApp, &Value) -> Answer,
}

#[allow(dead_code, reason = "for the tools, which a build may have none of")]
pub(crate) enum Answer {
    /// The result, or what is wrong in plain words.
    Now(Result<Value, String>),
    Later(Work),
}

/// Asked once a frame; the result, once there is one.
pub(crate) type Poll = Box<dyn FnMut(&mut SolveApp) -> Option<Result<Value, String>>>;

/// Work that goes on after `run` returned. The window may show another design by the time it is
/// asked: work remembers the design it began with, and says so when that one is gone.
pub(crate) struct Work {
    pub poll: Poll,
    /// Ends the work: its caller cancelled it, or it took too long. Nobody asks for the result then.
    pub stop: fn(&mut SolveApp),
}

/// A command that works, and who waits for it. The caller is told when it is dropped unanswered.
pub(super) struct Working {
    tool: &'static Tool,
    id: &'static str,
    read_only: bool,
    work: Work,
    /// Taken by the one answer.
    request: Option<ControlRequest>,
    cancelled: Arc<AtomicBool>,
    since: Instant,
}

impl Working {
    fn reply(&mut self, reply: Value) {
        if let Some(request) = self.request.take() {
            let _ = request.reply.send(reply);
        }
    }

    /// Why nobody waits for it any more; `None` while somebody does.
    fn given_up(&self, on: bool) -> Option<Value> {
        let id = self.id;
        if self.cancelled.load(Ordering::Acquire) {
            let error = format!("stopped: `{id}` was cancelled (control.cancel)");
            return Some(json!({"ok": false, "cancelled": true, "error": error}));
        }
        let turn = self.request.as_ref().and_then(|request| request.chat_turn.as_deref());
        let why = if crate::control::chat_turn_cancelled(turn) {
            "stopped: the Assistant's turn ended".to_owned()
        } else if !on {
            "stopped: it was turned off in Preferences".to_owned()
        } else if self.since.elapsed() >= LONGEST {
            format!("stopped: it took longer than {} minutes", LONGEST.as_secs() / 60)
        } else {
            return None;
        };
        Some(json!({"ok": false, "error": format!("{id}: {why}")}))
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        let error = format!("{}: it ended without an answer", self.id);
        self.reply(json!({"ok": false, "error": error}));
    }
}

fn answer(id: &str, result: Result<Value, String>) -> Value {
    match result {
        Ok(Value::Null) => json!({"ok": true, "result": {}}),
        Ok(result) => json!({"ok": true, "result": result}),
        Err(why) => json!({"ok": false, "error": format!("{id}: {why}")}),
    }
}

/// The tool whose command `id` names, and the command. The tool alone where it has none of that name;
/// `None` for everything that is not a tool's.
fn find(app: &SolveApp, id: &str) -> Option<(&'static Tool, Option<&'static ToolCommand>)> {
    let id = solidcraft_engine::normalize_command_id(id)?;
    if solidcraft_engine::find_command(id).is_some() {
        return None;
    }
    let (family, _) = id.split_once('.')?;
    let of = |command: &ToolCommand| command.id.split_once('.').is_some_and(|(own, _)| own.eq_ignore_ascii_case(family));
    let tool = app.built_in_tools.tools.iter().find(|tool| tool.commands.iter().any(of))?;
    Some((tool, tool.commands.iter().find(|command| command.id.eq_ignore_ascii_case(id))))
}

/// Answers a request that runs a tool's command, now or once it has a result; gives every other
/// request back. `shown`: it is for the design the window shows, the only one the tools know.
pub(crate) fn intercept(app: &mut SolveApp, ctx: &egui::Context, request: ControlRequest, shown: bool) -> Option<ControlRequest> {
    let command_of = |step: &Value| step.get("command").or_else(|| step.get("id")).and_then(Value::as_str).map(str::to_owned);
    let refuse = |request: &ControlRequest, error: String| {
        let _ = request.reply.send(json!({"ok": false, "error": error}));
        None
    };
    if request.method == "engine.batch" {
        // Refused before anything ran, so its client sends the steps one by one.
        let steps = request.params.get("commands").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let own = steps.iter().take(10_000).enumerate().find_map(|(i, step)| command_of(step).filter(|id| find(app, id).is_some()).map(|id| (i, id)));
        return match own {
            Some((i, id)) => refuse(&request, format!("engine.batch unavailable: step {i} ({id}) runs in a tool of the window")),
            None => Some(request),
        };
    }
    if !matches!(request.method.as_str(), "engine.execute" | "command") {
        return Some(request);
    }
    let Some(asked) = command_of(&request.params) else { return Some(request) };
    let Some((tool, command)) = find(app, &asked) else { return Some(request) };
    let name = solidcraft_ui_text::tr_by_id(tool.name);
    if !is_on(&app.preferences, tool) {
        return refuse(&request, format!("{asked}: {name} is turned off; the person at the computer can turn it on in Preferences"));
    }
    let Some(command) = command else {
        let names: Vec<&str> = tool.commands.iter().map(|command| command.id).collect();
        return refuse(&request, format!("{asked}: unknown command; {name} has {}", names.join(", ")));
    };
    let id = command.id;
    if command.files && request.params.get("allow_paths").is_some() {
        return refuse(&request, format!("{id}: it uses files, and this caller is limited to folders (`allow_paths`) that it would not be held to"));
    }
    if !shown {
        return refuse(&request, format!("{id}: {name} works with the design the window shows; show this one first (document.activate)"));
    }
    if app.built_in_tools.working.len() >= MAX_WORKING {
        return refuse(&request, format!("{id}: {MAX_WORKING} commands still work; try again when some have ended"));
    }
    let params = request.params.get("params").filter(|p| !p.is_null()).cloned().unwrap_or_else(|| json!({}));
    if !params.is_object() {
        return refuse(&request, format!("{id}: `params` must be a JSON object"));
    }
    if let Err(e) = craft_plugin::check_input(&(command.input)(), &params) {
        return refuse(&request, format!("{id}: {e}"));
    }
    let before = app.session.doc_revision();
    let answered = (command.run)(app, &params);
    debug_assert!(!command.read_only || app.session.doc_revision() == before, "{id} is marked read_only and changed the design");
    match answered {
        Answer::Now(result) => {
            let _ = request.reply.send(answer(id, result));
        }
        Answer::Later(work) => {
            let cancelled = Arc::new(AtomicBool::new(false));
            let (flag, wake) = (cancelled.clone(), ctx.clone());
            request.ticket.on_stop(move || {
                flag.store(true, Ordering::Release);
                wake.request_repaint();
            });
            request.ticket.computing(false);
            app.built_in_tools.working.push(Working {
                tool,
                id,
                read_only: command.read_only,
                work,
                request: Some(request),
                cancelled,
                since: Instant::now(),
            });
        }
    }
    ctx.request_repaint();
    None
}

/// Asks the commands that work for their results.
pub(crate) fn poll(app: &mut SolveApp, ctx: &egui::Context) {
    let mut still = Vec::new();
    for mut working in std::mem::take(&mut app.built_in_tools.working) {
        if let Some(reply) = working.given_up(is_on(&app.preferences, working.tool)) {
            (working.work.stop)(app);
            working.reply(reply);
            continue;
        }
        let before = app.session.doc_revision();
        let result = (working.work.poll)(app);
        let id = working.id;
        debug_assert!(!working.read_only || app.session.doc_revision() == before, "{id} is marked read_only and changed the design");
        match result {
            Some(result) => working.reply(answer(id, result)),
            None => still.push(working),
        }
    }
    if !still.is_empty() {
        ctx.request_repaint_after(LOOK_AGAIN);
    }
    // What a command started meanwhile stays.
    still.append(&mut app.built_in_tools.working);
    app.built_in_tools.working = still;
}

/// The commands of the tools that are on, for the registry.
pub(crate) fn listed(app: &SolveApp) -> Vec<AddinCommand> {
    let on = app.built_in_tools.tools.iter().filter(|tool| is_on(&app.preferences, tool));
    let of = |tool: &'static Tool| {
        tool.commands.iter().map(|command| AddinCommand {
            id: command.id.to_owned(),
            addin: solidcraft_ui_text::tr_by_id(tool.name).to_owned(),
            label: command.label.to_owned(),
            description: command.description.to_owned(),
            input: Some((command.input)()),
            disabled: None,
            read_only: command.read_only,
            own_files: command.files,
        })
    };
    on.flat_map(of).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;

    use super::super::Place;
    use super::*;
    use crate::scenario::Harness;

    const ID: &str = "builtin:sums";

    fn never(_: &mut SolveApp) -> Option<Result<Value, String>> {
        None
    }

    static COMMANDS: &[ToolCommand] = &[
        ToolCommand {
            id: "sums.add",
            label: "Add",
            description: "Adds a and b.",
            input: || json!({"type": "object", "properties": {"a": {"type": "number"}, "b": {"type": "number"}}, "required": ["a", "b"]}),
            read_only: true,
            files: false,
            run: |_, params| Answer::Now(Ok(json!({"sum": params["a"].as_f64().unwrap() + params["b"].as_f64().unwrap()}))),
        },
        ToolCommand {
            id: "sums.count",
            label: "Count",
            description: "Counts three frames.",
            input: || json!({"type": "object"}),
            read_only: false,
            files: false,
            run: |_, _| {
                let mut frames = 0;
                let poll = move |_: &mut SolveApp| {
                    frames += 1;
                    (frames == 3).then(|| Ok(json!({"frames": frames})))
                };
                Answer::Later(Work { poll: Box::new(poll), stop: |_| {} })
            },
        },
        ToolCommand {
            id: "sums.forever",
            label: "Go on",
            description: "Never ends.",
            input: || json!({"type": "object"}),
            read_only: false,
            files: false,
            run: |_, _| Answer::Later(Work { poll: Box::new(never), stop: |app| app.ui.tab = "stopped".to_owned() }),
        },
        ToolCommand {
            id: "sums.read",
            label: "Read",
            description: "Reads a file.",
            input: || json!({"type": "object"}),
            read_only: true,
            files: true,
            run: |_, _| Answer::Now(Err("there is no file".to_owned())),
        },
    ];

    static SUMS: &[Tool] = &[Tool {
        id: ID,
        name: "addins.built_in",
        about: "addins.page_intro",
        tabs: "addins.runs",
        icon: "compute",
        logo: None,
        place: Place::BuiltIn,
        families: &["sums"],
        commands: COMMANDS,
        on_by_default: true,
        when_off: "addins.none_match",
        window: None,
        enter: |_| Ok(()),
        leave: |_| {},
    }];

    fn window() -> Harness {
        crate::i18n::install();
        let mut h = Harness::new();
        h.app.built_in_tools.tools = SUMS;
        h
    }

    /// Sends a request the way a client of the control channel does.
    fn request(h: &mut Harness, method: &str, params: Value, shown: bool) -> (Arc<solidcraft_control::Ticket>, Receiver<Value>) {
        let (request, reply) = ControlRequest::new(method, params);
        let ticket = request.ticket.clone();
        let ctx = h.ctx.clone();
        crate::workspace::share_catalog(&mut h.app, None, &request);
        if let Some(request) = intercept(&mut h.app, &ctx, request, shown) {
            h.app.run_control(&ctx, request);
        }
        (ticket, reply)
    }

    fn call(h: &mut Harness, command: &str, params: Value) -> Value {
        request(h, "engine.execute", json!({"command": command, "params": params}), true).1.try_recv().expect("answered at once")
    }

    fn error(reply: &Value) -> &str {
        assert_eq!(reply["ok"], false, "{reply}");
        reply["error"].as_str().unwrap()
    }

    /// A tool's commands are listed and described under its workspace, take parameters that are
    /// checked, and answer whichever workspace is shown. Turned off, the tool has none and says why.
    #[test]
    fn a_client_runs_a_tools_command_and_gets_its_answer() {
        let mut h = window();
        let all = call(&mut h, "workspace.list", json!({"commands": true}));
        let sums = all["result"]["workspaces"].as_array().unwrap().iter().find(|w| w["id"] == ID).expect("its workspace");
        assert_eq!(sums["families"], json!(["sums"]));
        let described = call(&mut h, "engine.describe", json!({"command": "sums.add"}));
        assert_eq!(described["result"]["input"]["required"], json!(["a", "b"]), "{described}");
        assert_eq!(call(&mut h, "SUMS.add", json!({"a": 2, "b": 3})), json!({"ok": true, "result": {"sum": 5.0}}));
        assert!(error(&call(&mut h, "sums.add", json!({"a": 2}))).starts_with("sums.add: "));
        assert!(error(&call(&mut h, "sums.sub", json!({}))).contains("sums.add, sums.count"));
        assert_eq!(error(&call(&mut h, "sums.read", json!({}))), "sums.read: there is no file");

        h.app.preferences.built_in_tools.insert(ID.to_owned(), false);
        assert!(error(&call(&mut h, "sums.add", json!({"a": 2, "b": 3}))).contains("turned off"));
        assert!(!call(&mut h, "engine.commands", json!({})).to_string().contains("sums.add"));
    }

    /// Not in a batch, not for a design behind, and one that uses files not for a caller held to folders.
    #[test]
    fn a_tools_command_is_refused_where_it_cannot_run() {
        let mut h = window();
        let step = json!({"command": "sums.add", "params": {"a": 1, "b": 1}});
        let batch = request(&mut h, "engine.batch", json!({"commands": [{"command": "body.list"}, step]}), true).1.try_recv().unwrap();
        assert!(error(&batch).starts_with("engine.batch unavailable: step 1 (sums.add)"), "{batch}");
        let behind = request(&mut h, "engine.execute", step.clone(), false).1.try_recv().unwrap();
        assert!(error(&behind).contains("document.activate"), "{behind}");
        let limited = |command: &str, params: &Value| json!({"command": command, "params": params, "allow_paths": ["work"]});
        let read = request(&mut h, "engine.execute", limited("sums.read", &json!({})), true).1.try_recv().unwrap();
        assert!(error(&read).contains("limited to folders"), "{read}");
        let add = request(&mut h, "engine.execute", limited("sums.add", &step["params"]), true).1.try_recv().unwrap();
        assert_eq!(add["result"]["sum"], 2.0, "{add}");
    }

    /// Work answers when it has a result. Cancelled, or with its tool turned off, it is stopped and
    /// its caller told; it is never left without an answer.
    #[test]
    fn long_work_answers_later_and_can_be_stopped() {
        let mut h = window();
        let ctx = h.ctx.clone();
        let (_, reply) = request(&mut h, "engine.execute", json!({"command": "sums.count"}), true);
        for _ in 0..2 {
            poll(&mut h.app, &ctx);
            assert!(reply.try_recv().is_err(), "it works on");
        }
        poll(&mut h.app, &ctx);
        assert_eq!(reply.try_recv().unwrap()["result"]["frames"], 3);

        for off in [false, true] {
            h.app.ui.tab = "MODEL".to_owned();
            let (ticket, reply) = request(&mut h, "engine.execute", json!({"command": "sums.forever"}), true);
            poll(&mut h.app, &ctx);
            if off {
                h.app.preferences.built_in_tools.insert(ID.to_owned(), false);
            } else {
                assert!(matches!(ticket.cancel(), solidcraft_control::Cancel::Stopped { .. }));
            }
            poll(&mut h.app, &ctx);
            let ended = reply.try_recv().unwrap();
            assert_eq!((ended["cancelled"] == true, h.app.ui.tab.as_str()), (!off, "stopped"), "{ended}");
            assert!(h.app.built_in_tools.working.is_empty());
        }
        h.app.preferences.built_in_tools.clear();
        let (_, reply) = request(&mut h, "engine.execute", json!({"command": "sums.forever"}), true);
        h.app.built_in_tools.working.clear();
        assert!(error(&reply.try_recv().unwrap()).contains("without an answer"));
    }
}
