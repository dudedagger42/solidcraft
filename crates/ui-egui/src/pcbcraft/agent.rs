//! PCBCraft for agents, through SolidCraft's own server. PCBCraft's tools are here under their own
//! names with their own parameters and answers (`pcbcraft.execute`, `pcbcraft.inspect_project`…);
//! five commands are SolidCraft's: where it stands, its guide, the boards of the design, the board as a part
//! of the model, and a tab for a project file of its own.
//!
//! They work on the board the shown design keeps, or on the project file whose tab is in front.
//!
//! A tool waits for PCBCraft, which runs on the window's thread, so it runs beside it ([`Answer::Later`]).
use pcbcraft_app::host::agent::{self, Running};
use pcbcraft_app::step_export::Options;
use serde_json::{Value, json};

use crate::SolveApp;
use crate::built_in_tools::{Answer, ToolCommand, Work};

/// PCBCraft's tools: its name, what it does, whether it only reads, and whether it can use files.
const TOOLS: [(&str, &str, &str, bool, bool); 11] = [
    (
        "pcbcraft.list_commands",
        "List PCBCraft commands",
        "Find PCBCraft's commands for schematics and boards by words (`filter`), or page through all. Run them with pcbcraft.execute.",
        true,
        false,
    ),
    (
        "pcbcraft.skill_reference",
        "Read a PCBCraft skill",
        "Read PCBCraft's own instructions for schematic and board work. Without `skill`: the list of them.",
        true,
        false,
    ),
    ("pcbcraft.describe_command", "Describe a PCBCraft command", "One PCBCraft command's summary and parameters.", true, false),
    ("pcbcraft.describe_commands", "Describe PCBCraft commands", "Summaries and parameters of up to 64 PCBCraft commands in one call.", true, false),
    (
        "pcbcraft.execute",
        "Run a PCBCraft command",
        "Run one PCBCraft command on the board of the shown design, or on the project file whose tab is in front: `command` with its `params`. Lengths are in nanometres (`_nm`). Edits share PCBCraft's undo; the board is saved with the design, by file.save. Set `inspect` to false for a short answer. Commands that begin with ui. need PCBCraft on screen.",
        false,
        true,
    ),
    (
        "pcbcraft.design_check_job",
        "Check a PCBCraft board",
        "Start PCBCraft's design rule check, then poll or cancel it with the ticket it returned.",
        true,
        false,
    ),
    ("pcbcraft.cross_probe", "Find a linked pin or pad", "The board pad of a schematic pin, or the pin of a pad.", true, false),
    (
        "pcbcraft.resolve_counterparts",
        "Resolve linked pins and pads",
        "All pins and pads linked to one, at a stated revision of the project.",
        true,
        false,
    ),
    ("pcbcraft.inspect_project", "Inspect the PCBCraft project", "The open board project with its schematic, boards and undo history.", true, false),
    (
        "pcbcraft.inspect_project_page",
        "Inspect the PCBCraft project in pages",
        "One page of a large PCBCraft project: its summary, terminals, tracks or vias.",
        true,
        false,
    ),
    ("pcbcraft.inspect_editor", "Inspect the PCBCraft editor", "PCBCraft's views, panels, selection and settings.", true, false),
];

const fn tool<const I: usize>() -> ToolCommand {
    let (id, label, description, read_only, files) = TOOLS[I];
    ToolCommand { id, label, description, input: input::<I>, read_only, files, run: run::<I> }
}

pub(super) const COMMANDS: &[ToolCommand] = &[
    ToolCommand {
        id: "pcbcraft.status",
        label: "PCBCraft status",
        description: "The board PCBCraft's commands work on: `of` says whether it belongs to the shown design or is a project file in a tab of its own, with its name and whether it has unsaved changes. Start with pcbcraft.guide to make a board.",
        input: || object(json!({})),
        read_only: true,
        files: false,
        run: status,
    },
    ToolCommand {
        id: "pcbcraft.guide",
        label: "PCBCraft guide",
        description: "How to get from parts to a checked board, step by step, with the commands of each step.",
        input: || object(json!({})),
        read_only: true,
        files: false,
        run: guide,
    },
    ToolCommand {
        id: "pcbcraft.to_design",
        label: "Board to design",
        description: "Put the board as it is now into the 3D model, as one undo step: a component with the board and its parts at their real heights. The design's own board keeps one component, which is brought up to date and stays where it was placed. A project file from a tab of its own is inserted as a new component each time. The board needs an outline and must state its finished thickness: pcbcraft.execute with pcb.set_board_setup, as pcbcraft.guide says.",
        input: || {
            object(json!({
                "components": {"type": "boolean", "default": true, "description": "With the parts that have a 3D model"},
                "copper": {"type": "boolean", "default": false, "description": "With the outer copper as solids"}
            }))
        },
        read_only: false,
        files: false,
        run: to_design,
    },
    ToolCommand {
        id: "pcbcraft.boards",
        label: "Boards of the design",
        description: "The boards the shown design keeps, and which one is being edited. With `show`, the number of one of them: edit that one.",
        input: || object(json!({"show": {"type": "integer", "minimum": 1, "description": "The `board` number of the one to edit"}})),
        read_only: false,
        files: false,
        run: boards,
    },
    ToolCommand {
        id: "pcbcraft.own_tab",
        label: "PCBCraft in its own tab",
        description: "Show PCBCraft in a tab of its own, for a PCBCraft project file that is no part of a design. Then open the file with pcbcraft.execute and file.open.",
        input: || object(json!({})),
        read_only: false,
        files: false,
        run: |app, _| Answer::Now(super::bar::open_own_tab(app).map(|()| json!({"shown": true}))),
    },
    tool::<0>(),
    tool::<1>(),
    tool::<2>(),
    tool::<3>(),
    tool::<4>(),
    tool::<5>(),
    tool::<6>(),
    tool::<7>(),
    tool::<8>(),
    tool::<9>(),
    tool::<10>(),
];

fn object(properties: Value) -> Value {
    json!({"type": "object", "properties": properties, "additionalProperties": false})
}

fn own_name(id: &str) -> &str {
    id.strip_prefix("pcbcraft.").unwrap_or(id)
}

fn input<const I: usize>() -> Value {
    let name = own_name(TOOLS[I].0);
    let of = |mut tool: Value| (tool["name"] == name).then(|| tool["inputSchema"].take());
    let mut schema = agent::tools().into_iter().find_map(of).unwrap_or_else(|| object(json!({})));
    say_what_is_open(&mut schema);
    schema
}

/// An object of which PCBCraft names no fields takes any, such as a command's own `params`: PCBCraft checks
/// those itself. SolidCraft's check reads one that says nothing as having none, so it is said here.
fn say_what_is_open(schema: &mut Value) {
    match schema {
        Value::Object(fields) => {
            let says_more = ["properties", "additionalProperties", "oneOf", "anyOf", "allOf"].iter().any(|key| fields.contains_key(*key));
            if !says_more && fields.get("type").is_some_and(|kind| kind == "object") {
                fields.insert("additionalProperties".to_owned(), Value::Bool(true));
            }
            fields.values_mut().for_each(say_what_is_open);
        }
        Value::Array(values) => values.iter_mut().for_each(say_what_is_open),
        _ => {}
    }
}

fn run<const I: usize>(app: &mut SolveApp, params: &Value) -> Answer {
    // PCBCraft starts here without being shown, so an agent need not open it first.
    let hosted = match project_in_use(app) {
        Ok(hosted) => hosted,
        Err(why) => return Answer::Now(Err(why)),
    };
    let params = if params.is_null() { json!({}) } else { params.clone() };
    match hosted.call_tool(own_name(TOOLS[I].0), params) {
        Ok(running) => later(move |_| Some(running.poll()?.and_then(|answer| answer).and_then(plain))),
        Err(why) => Answer::Now(Err(why)),
    }
}

/// What a command works on: the project file whose tab is in front, else the shown design's board.
fn project_in_use(app: &mut SolveApp) -> Result<&mut pcbcraft_app::host::Hosted, String> {
    if own_tab_in_front(app) {
        return app.pcbcraft.hosted.as_deref_mut().ok_or_else(|| "PCBCraft did not start".to_owned());
    }
    super::open_board(app).map(|board| &mut *board.hosted)
}

fn own_tab_in_front(app: &SolveApp) -> bool {
    super::in_front(app) && app.pcbcraft.alone
}

/// Dropping the work cancels it.
fn later(poll: impl FnMut(&mut SolveApp) -> Option<Result<Value, String>> + 'static) -> Answer {
    Answer::Later(Work { poll: Box::new(poll), stop: |_| {} })
}

/// An MCP tool's result as a command's: the JSON it holds, or its text. A refusal becomes the message with
/// PCBCraft's code and details, since an error here is text.
fn plain(answer: Value) -> Result<Value, String> {
    let parts: Vec<&str> = answer["content"].as_array().into_iter().flatten().filter_map(|part| part["text"].as_str()).collect();
    if answer["isError"] == true {
        let error = &answer["structuredContent"]["error"];
        let message = parts.first().copied().unwrap_or("PCBCraft refused it");
        let code = error["code"].as_str().map(|code| format!(" [{code}]")).unwrap_or_default();
        let details = error["details"].as_object().filter(|details| !details.is_empty());
        return Err(format!("{message}{code}{}", details.map(|details| format!(" {}", Value::Object(details.clone()))).unwrap_or_default()));
    }
    let value = |text: &str| serde_json::from_str(text).unwrap_or_else(|_| Value::from(text));
    let first = parts.first().map_or(Value::Null, |text| value(text));
    if parts.len() < 2 && answer["structuredContent"].is_null() {
        return Ok(if first.is_object() { first } else { json!({"result": first}) });
    }
    let mut out = json!({"result": first});
    if parts.len() > 1 {
        out["notes"] = parts[1..].iter().map(|text| value(text)).collect();
    }
    if !answer["structuredContent"].is_null() {
        out["structured"] = answer["structuredContent"].clone();
    }
    Ok(out)
}

fn status(app: &mut SolveApp, _: &Value) -> Answer {
    let shown = super::shown(app);
    let alone = own_tab_in_front(app);
    let keeps = app.session.doc.plugin_data.keys().any(|key| key.starts_with("pcbcraft/blobs/"));
    let kept = app.pcbcraft.boards.get(&app.session.uid).map(|board| &board.hosted);
    let hosted = if alone { app.pcbcraft.hosted.as_ref() } else { kept };
    let unsaved = |hosted: &pcbcraft_app::host::Hosted| if alone { hosted.unsaved() } else { app.session.is_dirty() };
    let project = hosted.and_then(|hosted| {
        let project = hosted.app().session().project()?;
        Some(json!({"name": project.name, "has_board": project.board_target().is_some(), "unsaved": unsaved(hosted)}))
    });
    let busy = hosted.is_some_and(|hosted| hosted.busy());
    let of = if alone { "project_file" } else { "design" };
    Answer::Now(Ok(json!({"of": of, "design_keeps_a_board": keeps, "started": hosted.is_some(), "shown": shown, "busy": busy, "project": project})))
}

fn boards(app: &mut SolveApp, params: &Value) -> Answer {
    let shown = super::open_board(app).map(|_| ()).and_then(|()| match params["show"].as_u64().map(u32::try_from) {
        Some(Ok(slot)) => super::bar::show_board(app, slot).map_err(|why| format!("board {slot}: {why}")),
        Some(Err(_)) => Err("there is no such board".to_owned()),
        None => Ok(()),
    });
    if let Err(why) = shown {
        return Answer::Now(Err(why));
    }
    let Some(board) = app.pcbcraft.boards.get(&app.session.uid) else { return Answer::Now(Err("PCBCraft did not start".to_owned())) };
    let now = board.slot();
    let all: Vec<_> =
        board.entries().iter().map(|entry| json!({"board": entry.slot, "name": entry.name, "edited": now == Some(entry.slot)})).collect();
    Answer::Now(Ok(json!({"boards": all})))
}

/// How an agent states what a new board does not.
const STATE_THE_THICKNESS: &str = "`pcbcraft.inspect_project` gives `project.board.setup` and `revision`. If there is no setup, first run `pcbcraft.execute` with `pcb.initialize_board_setup` and `{\"copper_layers\": 2, \"expected_revision\": revision}`, and inspect again. Then put `finished_thickness_nm` into `setup.stackup` (1600000 is the usual 1.6 mm) and send the whole setup back: `pcbcraft.execute` with `pcb.set_board_setup` and `{\"setup\": setup, \"expected_revision\": revision}`.";

fn guide(_: &mut SolveApp, _: &Value) -> Answer {
    let here = "In SolidCraft every tool this guide names begins with `pcbcraft.`: `execute` is `pcbcraft.execute`, `describe_commands` is `pcbcraft.describe_commands`. Lengths are in nanometres. The board belongs to the shown design and is saved with it (`file.save`), so there is no project file to open or save first. `pcbcraft.to_design` puts the finished board into the 3D model.";
    let thickness = format!("A board goes into the model only when it states its finished thickness. {STATE_THE_THICKNESS}");
    Answer::Now(Ok(json!({"here": here, "before_to_design": thickness, "guide": agent::guide()})))
}

/// Ends with the command: takes the file away again, and takes back an insert that has not happened yet.
struct Handover {
    folder: std::path::PathBuf,
    ticket: Option<std::sync::Arc<solidcraft_control::Ticket>>,
}

impl Drop for Handover {
    fn drop(&mut self) {
        if let Some(ticket) = &self.ticket {
            ticket.cancel();
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

enum Step {
    Making(Running<Result<agent::BoardStep, String>>),
    Inserting { reply: std::sync::mpsc::Receiver<Value>, summary: Value, omissions: Vec<String>, _file: Handover },
}

fn to_design(app: &mut SolveApp, params: &Value) -> Answer {
    let alone = own_tab_in_front(app);
    let hosted = match project_in_use(app) {
        Ok(hosted) => hosted,
        Err(why) => return Answer::Now(Err(why)),
    };
    let project = hosted.app().session().project();
    let name = project.map(|project| project.name.clone()).unwrap_or_default();
    // Bottom parts sit on the board's underside, so PCBCraft guesses no thickness. An agent is told how to give it.
    let board = project.and_then(|project| project.board_view(project.board_target()?));
    if board.is_some_and(|board| board.setup().and_then(|setup| setup.stackup().finished_thickness_nm).is_none()) {
        return Answer::Now(Err(format!("the board does not state its finished thickness. {STATE_THE_THICKNESS}")));
    }
    if !alone {
        return follow(app, params);
    }
    let options = Options {
        include_components: params["components"].as_bool().unwrap_or(true),
        include_copper: params["copper"].as_bool().unwrap_or(false),
        ..Options::default()
    };
    let mut step = match hosted.board_step(options) {
        Ok(running) => Step::Making(running),
        Err(why) => return Answer::Now(Err(why)),
    };
    let design = app.session.uid;
    later(move |app| match &step {
        Step::Making(running) => {
            let made = match running.poll()?.and_then(|made| made) {
                Ok(made) => made,
                Err(why) => return Some(Err(why)),
            };
            // The board belongs in the design it was asked for, not in the one shown by now.
            if app.session.uid != design {
                return Some(Err("another design is shown now, so the board was not inserted. Show the design and call it again".to_owned()));
            }
            match insert(app, &name, &made.step) {
                Ok((reply, file)) => {
                    step = Step::Inserting { reply, summary: made.summary, omissions: made.omissions, _file: file };
                    None
                }
                Err(why) => Some(Err(why)),
            }
        }
        Step::Inserting { reply, summary, omissions, .. } => {
            let reply = match reply.try_recv() {
                Ok(reply) => reply,
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return Some(Err("the insert ended without an answer".to_owned())),
            };
            Some(if reply["ok"] == true {
                Ok(json!({"inserted": reply["result"], "board": summary, "missing": omissions}))
            } else {
                Err(reply["error"].as_str().unwrap_or("the board was not inserted").to_owned())
            })
        }
    })
}

/// The design's own board: its one component of the model follows it.
fn follow(app: &mut SolveApp, params: &Value) -> Answer {
    let (reply, done) = std::sync::mpsc::channel();
    let options = (params["components"].is_boolean() || params["copper"].is_boolean())
        .then(|| (params["components"].as_bool().unwrap_or(true), params["copper"].as_bool().unwrap_or(false)));
    super::part::ask(app, options, Some(reply));
    let design = app.session.uid;
    later(move |app| match done.try_recv() {
        Ok(answer) => {
            Some(answer.map(
                |inserted| json!({"inserted": {"component": inserted["component"]}, "board": inserted["board"], "missing": inserted["missing"]}),
            ))
        }
        Err(std::sync::mpsc::TryRecvError::Empty) if app.session.uid != design => {
            Some(Err("another design is shown now. The board goes into its own design when that is shown again".to_owned()))
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => None,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err("the design was closed".to_owned())),
    })
}

/// Hands the STEP file to SolidCraft's loader, which reads it off the window's thread.
fn insert(app: &mut SolveApp, name: &str, step: &[u8]) -> Result<(std::sync::mpsc::Receiver<Value>, Handover), String> {
    let failed = |e: std::io::Error| format!("the board's file could not be written: {e}");
    let folder = std::env::temp_dir().join(format!("solidcraft-board-{}-{}", std::process::id(), crate::now_ms() as u64));
    std::fs::create_dir_all(&folder).map_err(failed)?;
    let mut file = Handover { folder, ticket: None };
    // The new component is named after the file.
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') { c } else { '_' }).take(60).collect();
    let path = file.folder.join(format!("{}.step", if safe.trim().is_empty() { "Board" } else { safe.trim() }));
    std::fs::write(&path, step).map_err(failed)?;
    let params = json!({"path": path.to_string_lossy(), "link": false});
    let (request, reply) = crate::control::ControlRequest::new("engine.execute", json!({"command": "file.insert_step", "params": params}));
    file.ticket = Some(request.ticket.clone());
    match crate::file_load::control(app, request) {
        None => Ok((reply, file)),
        Some(_) => Err("SolidCraft cannot insert a file now".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each of PCBCraft's tools is a command here, with its own schema and the same promise to only read.
    #[test]
    fn every_pcbcraft_tool_is_a_command() {
        let theirs: Vec<_> =
            agent::tools().iter().map(|tool| (tool["name"].as_str().unwrap().to_owned(), tool["annotations"]["readOnlyHint"] == true)).collect();
        let ours: Vec<_> = TOOLS.iter().map(|tool| (own_name(tool.0).to_owned(), tool.3)).collect();
        assert_eq!(ours, theirs);
        for command in &COMMANDS[5..] {
            assert_eq!((command.input)()["type"], "object", "{}", command.id);
        }
    }

    /// SolidCraft checks the parameters first, and lets through what PCBCraft has to check.
    #[test]
    fn what_pcbcraft_checks_itself_reaches_it() {
        let check = |id: &str, params: Value| {
            let command = COMMANDS.iter().find(|command| command.id == id).unwrap();
            craft_plugin::check_input(&(command.input)(), &params).map_err(|e| e.to_string())
        };
        let moved = json!({"command": "pcb.move_footprint", "params": {"footprint": "footprint-1", "at": {"x_nm": 1}}});
        assert_eq!(check("pcbcraft.execute", moved), Ok(()));
        assert_eq!(check("pcbcraft.design_check_job", json!({"action": "start", "params": {"board": "b"}})), Ok(()));
        assert_eq!(check("pcbcraft.cross_probe", json!({"terminal": {"symbol": "symbol-1", "terminal": "1"}})), Ok(()));
        assert_eq!(check("pcbcraft.inspect_project_page", json!({"kind": "via", "cursor": {"at": 1}})), Ok(()));
        assert!(check("pcbcraft.execute", json!({"command": "edit.undo", "parms": {}})).is_err());
    }

    #[test]
    fn an_answer_keeps_its_data_and_an_error_its_code() {
        let text = |text: &str| json!({"type": "text", "text": text});
        assert_eq!(plain(json!({"content": [text("{\"revision\":4}")]})), Ok(json!({"revision": 4})));
        assert_eq!(plain(json!({"content": [text("a"), text("{\"b\":1}")]})), Ok(json!({"result": "a", "notes": [{"b": 1}]})));
        let error = json!({"error": {"code": "stale_revision", "message": "old", "details": {"current_revision": 7}}});
        let refused = json!({"isError": true, "content": [text("old"), text("x")], "structuredContent": error});
        assert_eq!(plain(refused), Err("old [stale_revision] {\"current_revision\":7}".to_owned()));
    }
}
