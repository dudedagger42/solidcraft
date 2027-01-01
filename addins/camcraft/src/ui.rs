//! The three panels: the job's tree with the fields of its chosen row on the left, the pocket's page
//! on the right, issues, checks and the post at the bottom.
//!
//! Rows, groups and field labels have the names CamCraft's own window gives them, and a state is
//! CamCraft's word for it. CamCraft's messages are shown as they came; ours say that they are ours.

use craft_addin::{Value, node};

use crate::app::{Page, RELEASES, State};
use crate::demo::{NOTICE, STAGES};
use crate::job::{Group, SETTINGS, UNKNOWN, Zero};
use crate::post::{Confirm, MACHINE};
use crate::trouble::FROM_CAMCRAFT;

pub const JOB: &str = "camcraft.job";
pub const OPERATION: &str = "camcraft.operation";
pub const CHECKS: &str = "camcraft.checks";

type Tree = fn(&State) -> Value;
pub const PANELS: &[(&str, &str, Tree)] = &[(JOB, "CamCraft job", job), (OPERATION, "2D Pocket", operation), (CHECKS, "Checks", checks)];

const TREE: &str = "camcraft.job/tree";
pub const DEMO_STAGE: &str = "camcraft.job/demo/stage";
pub const DEMO_LEAVE: &str = "camcraft.job/demo/leave";
/// The two ways on without a CamCraft on this PC.
pub const DEMO_SHOW: &str = "camcraft.job/absent/demo";
pub const GET_CAMCRAFT: &str = "camcraft.job/absent/get";
pub const CONFIRM_CANCEL: &str = "camcraft.job/confirm/cancel";
/// Followed by what only the open confirm's button has ([`State::confirm_button`]).
pub const CONFIRM_GO: &str = "camcraft.job/confirm/go-";
pub const IMPORT: &str = "camcraft.job/part/import";
pub const STEP_FILE: &str = "camcraft.job/part/file";
/// The button, not the machine.
pub const CHOOSE_MACHINE: &str = "camcraft.job/machine/choose";
pub const SIDE: &str = "camcraft.job/stock/side";
pub const TOP: &str = "camcraft.job/stock/top";
pub const ZERO: &str = "camcraft.job/stock/zero";
pub const OFFSET: &str = "camcraft.job/stock/offset";
pub const STOCK: &str = "camcraft.job/stock/apply";
pub const DIAMETER: &str = "camcraft.job/tool/diameter";
pub const FIND_TOOL: &str = "camcraft.job/tool/find";
pub const TOOL_LIST: &str = "camcraft.job/tool/list";
pub const ADD_TOOL: &str = "camcraft.job/tool/add";
pub const JOB_FILE: &str = "camcraft.job/save/file";
pub const SAVE: &str = "camcraft.job/save/save";
pub const PROGRAM: &str = "camcraft.job/program/path";
pub const PROGRAM_USE: &str = "camcraft.job/program/use";
pub const POCKET: &str = "camcraft.operation/pick/use";
/// Followed by CamCraft's name of the setting.
pub const SETTING: &str = "camcraft.operation/settings/";
pub const VERIFY: &str = "camcraft.checks/verify/run";
pub const POST_LIST: &str = "camcraft.checks/post/list";
/// The option for "no post chosen here".
const AS_THE_JOB: &str = "as-the-job-says";
pub const GCODE_FILE: &str = "camcraft.checks/post/file";
pub const POST: &str = "camcraft.checks/post/post";

fn id(section: &str, rest: &str) -> String {
    format!("{section}/{rest}")
}

/// Lines of text with numbered ids, so the same text twice is no clash.
fn lines<'a>(section: &str, severity: Option<&str>, texts: impl Iterator<Item = &'a str>) -> Vec<Value> {
    texts
        .enumerate()
        .map(|(i, t)| {
            let n = id(section, &i.to_string());
            match severity {
                Some(s) => node::notice(&n, s, t),
                None => node::body(&n, t),
            }
        })
        .collect()
}

/// CamCraft's words for an operation's state, as its window shows them.
fn state_word(status: &str) -> &str {
    match status {
        "never" => "Never generated",
        "ok" => "Up to date",
        "stale" => "Needs regenerate",
        UNKNOWN => "Not known",
        "failed" => "Failed",
        "incomplete" => "Incomplete",
        "refused" | "blocked" => "Refused",
        other => other,
    }
}

/// What to do next, in one line, and where its fields are.
fn next(s: &State) -> (&'static str, Option<Page>) {
    let steps = &s.job.steps;
    let Some(part) = &steps.part else {
        return ("Next: import the part.", Some(Page::Model));
    };
    if s.seen().body(&part.body).map(|b| b.revision) != Some(part.revision) {
        return ("Next: import the part again.", Some(Page::Model));
    }
    if steps.machine.is_none() {
        return ("Next: choose the machine.", Some(Page::Machine));
    }
    if !steps.stock || steps.offset.is_none() {
        return ("Next: set the stock and the work zero.", Some(Page::Stock));
    }
    if steps.tool.is_none() {
        return ("Next: add an end mill.", Some(Page::Tools));
    }
    let text = match &steps.pocket {
        None => "Next: pick the pocket's flat floor in the view, then press 2D Pocket.",
        Some(p) if !p.floor_is_current => "Next: pick the pocket's floor again, then press 2D Pocket.",
        Some(p) if p.needs_generate() => "Next: press Generate on the Actions tab.",
        Some(_) => match &steps.checks {
            None => "Next: press Verify.",
            Some(c) if c.ok != Some(true) => "Next: look at the issues below the view. Post is off until Verify says ok.",
            Some(_) if steps.posted.is_empty() => "Next: press Post. It asks before it writes a file.",
            Some(_) => "The program is written.",
        },
    };
    (text, None)
}

// ---- left ---------------------------------------------------------------------------

/// The page a row of the tree opens. The setup's own row and the pocket's go back to the next step:
/// the pocket has its page on the right.
pub fn page_of(row: &str) -> Option<Page> {
    match row.strip_prefix(TREE)?.strip_prefix('/')? {
        "job" => Some(Page::Job),
        "model" => Some(Page::Model),
        "machine" => Some(Page::Machine),
        "stock" => Some(Page::Stock),
        "zero" => Some(Page::Zero),
        "tools" => Some(Page::Tools),
        "program" => Some(Page::Program),
        _ => None,
    }
}

fn job(s: &State) -> Value {
    let mut all = Vec::new();
    if let Some(stage) = s.demo() {
        let options: Vec<(&str, &str)> = STAGES.iter().map(|(_, id, label)| (*id, *label)).collect();
        all.push(node::section(
            "camcraft.job/demo",
            Some("Demo"),
            vec![
                node::notice("camcraft.job/demo/text", "info", NOTICE),
                node::choice(DEMO_STAGE, "Show", &options, stage.id(), s.form.revision),
                node::action(DEMO_LEAVE, "Leave the demo", "camcraft.demo", None),
            ],
        ));
    }
    all.extend(confirm(s));
    if let Some(why) = s.before_person() {
        all.push(node::notice("camcraft.job/person", "warning", why));
    }
    if s.job.is_stale(s.seen()) {
        let text = "Design changed. The toolpath is for the old part, so Post is off.";
        all.push(node::notice("camcraft.job/changed", "warning", text));
    }
    if let Some(n) = &s.job.news {
        all.push(node::notice("camcraft.job/news", "info", n));
    }
    let absent = if s.demo().is_none() { s.job.session.absent() } else { None };
    let page = if let Some(t) = &absent {
        all.push(node::section(
            "camcraft.job/absent",
            Some("No CamCraft on this PC"),
            vec![
                node::notice("camcraft.job/absent/text", "warning", t.text()),
                node::person_only(node::action(GET_CAMCRAFT, "Get CamCraft (opens the browser)", "camcraft.releases", s.before_person())),
                node::body("camcraft.job/absent/address", RELEASES),
                node::action(DEMO_SHOW, "Show the demo", "camcraft.demo", s.job.is_started().then_some("There is a job.")),
            ],
        ));
        // Where its path can be typed.
        Some(Page::Program)
    } else {
        let (text, page) = next(s);
        all.push(node::body("camcraft.job/next", text));
        page
    };
    let page = s.form.page.or(page);
    all.push(tree(s, page, absent.is_some()));
    all.extend(page.map(|p| match p {
        Page::Job => job_file(s),
        Page::Model => model(s),
        Page::Machine => machine(s),
        Page::Stock => stock(s),
        Page::Zero => zero(s),
        Page::Tools => tools(s),
        Page::Program => program(s),
    }));
    node::section(JOB, None, all)
}

fn tree(s: &State, page: Option<Page>, absent: bool) -> Value {
    let steps = &s.job.steps;
    let row = |name: &str, label: &str, depth: u16| {
        let id = id(TREE, name);
        let chosen = page.is_some() && page == page_of(&id);
        node::Row::new(&id, label).depth(depth).selected(chosen)
    };
    let or = |v: Option<&str>, none: &str| v.unwrap_or(none).to_owned();
    let saved = match (s.demo().is_some(), s.job.is_started(), s.job.is_saved()) {
        (true, ..) => "demo",
        (_, false, _) => "empty",
        (_, true, true) => "saved",
        (_, true, false) => "not saved",
    };
    let name = s.job.saved_at().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    let mut rows = vec![row("job", name.as_deref().unwrap_or("New job"), 0).badge(saved)];
    let mut setup = row("setup", "Setup 1", 1).expanded(!s.form.folded);
    if let Some(offset) = &steps.offset {
        setup = setup.badge(offset);
    }
    rows.push(setup);
    if !s.form.folded {
        let model = steps.part.as_ref().map(|p| p.body.as_str());
        let stock = if steps.stock { "around the model" } else { "Not set" };
        rows.push(row("model", &format!("Model: {}", or(model, "None")), 2));
        rows.push(row("machine", &format!("Machine: {}", or(steps.machine.as_deref(), "Choose a machine")), 2));
        rows.push(row("stock", &format!("Stock: {stock}"), 2));
        rows.push(row("zero", &format!("Work zero: {}", or(steps.offset.as_deref(), "Not set")), 2));
        rows.push(row("tools", &format!("Tools: {}", or(steps.tool.as_deref(), "None yet")), 2));
        if let Some(p) = &steps.pocket {
            rows.push(row("pocket", "2D Pocket", 2).badge(state_word(&p.status)));
        }
    }
    let running = match (s.demo().is_some(), s.job.session.is_running()) {
        (true, _) => "not used",
        (_, true) => "running",
        (_, false) if absent => "not found",
        (_, false) => "not running",
    };
    rows.push(row("program", "CamCraft on this PC", 0).badge(running));
    node::tree(TREE, rows)
}

fn machine(s: &State) -> Value {
    node::section(
        "camcraft.job/machine",
        Some("Machine"),
        vec![
            node::readout("camcraft.job/machine/now", "Machine", s.job.steps.machine.as_deref().unwrap_or("Choose a machine")),
            node::action(CHOOSE_MACHINE, &format!("Use {MACHINE}"), "camcraft.machine", s.before_person()),
        ],
    )
}

fn job_file(s: &State) -> Value {
    let saved = match (s.job.saved_at(), s.job.is_saved()) {
        (None, _) => "not saved".to_owned(),
        (Some(p), true) => p.display().to_string(),
        (Some(p), false) => format!("{} (changed since)", p.display()),
    };
    let mut rows = vec![node::readout("camcraft.job/save/now", "Job file", &saved)];
    if let Some(t) = s.files.typed_now() {
        rows.push(node::text_field(JOB_FILE, "Save as (.cc)", &t.job, s.form.revision));
    }
    rows.push(node::action(SAVE, "Save job", "camcraft.save-job", (!s.job.is_started()).then_some("There is no job yet.")));
    node::section("camcraft.job/save", Some("Job"), rows)
}

fn program(s: &State) -> Value {
    let chosen = s.job.session.setting.as_ref().map(|p| p.path.display().to_string());
    let (place, version) = match &s.job.session.program {
        Some((p, v)) => (p.as_str(), v.as_str()),
        None => (chosen.as_deref().unwrap_or("The installed one, looked for at the first step"), "Not known yet"),
    };
    node::section(
        "camcraft.job/program",
        Some("CamCraft on this PC"),
        vec![
            node::readout("camcraft.job/program/place", "Program", place),
            node::readout("camcraft.job/program/version", "Version", version),
            node::text_field(PROGRAM, "Path of camcraft-cli (empty: the installed one)", &s.form.program, s.form.revision),
            node::action(PROGRAM_USE, "Use this program...", "camcraft.program", s.before_person()),
        ],
    )
}

/// Written out in full, Cancel first. `ui@0` has no default button, so Enter does nothing here.
fn confirm(s: &State) -> Option<Value> {
    let at = |rest: &str| id("camcraft.job/confirm", rest);
    let button = s.confirm_button()?;
    let (title, mut rows, go) = match s.confirm()? {
        Confirm::Machine => (
            "Set this machine?",
            vec![
                node::readout(&at("machine"), "Machine", MACHINE),
                node::body(&at("text"), "This changes the machine of the CamCraft job. Its toolpaths and checks count as old after it."),
            ],
            "Set the machine",
        ),
        Confirm::NewJob => ("Throw this job away?", vec![node::body(&at("text"), "The CamCraft job is not saved, or changed since.")], "New job"),
        Confirm::Restart => (
            "Restart CamCraft?",
            vec![node::body(&at("text"), "The CamCraft job is not saved, or changed since. What is not saved will be gone.")],
            "Restart CamCraft",
        ),
        Confirm::Program(path) => (
            "Start this program as CamCraft?",
            vec![
                node::readout(
                    &at("program"),
                    "Program",
                    &path.as_ref().map_or_else(|| "The installed CamCraft".to_owned(), |p| p.path.display().to_string()),
                ),
                node::body(
                    &at("text"),
                    "It can do what you can do on this PC. It is used from CamCraft's next start on, and kept. A changed one asks again.",
                ),
            ],
            "Use it",
        ),
        Confirm::Post(p) => {
            let mut rows = vec![
                node::readout(&at("machine"), "Machine", &p.machine),
                node::readout(&at("post"), "Post", &p.post),
                node::readout(&at("offset"), "Work offset", &p.offset),
                node::readout(&at("file"), "File", &p.file.display().to_string()),
            ];
            if p.replaces {
                let name = p.file.file_name().unwrap_or_default().to_string_lossy();
                let whose = if s.job.wrote(&p.file) { "is there from an earlier post" } else { "exists and was not written from here" };
                rows.push(node::notice(&at("exists"), "warning", &format!("{name} {whose}. CamCraft will replace it.")));
            }
            let holds = s.job.steps.checks.as_ref().map_or(0, |c| c.findings.iter().filter(|f| f.holds_post).count());
            let open = s.job.steps.checks.as_ref().map_or(0, |c| c.not_checked.len());
            if holds > 0 {
                rows.push(node::notice(&at("holds"), "warning", &format!("CamCraft's Verify has {holds} findings that hold the post. See Checks.")));
            }
            if open > 0 {
                rows.push(node::notice(&at("open"), "warning", &format!("CamCraft did not check {open} things. See Checks.")));
            }
            ("Write the G-code file?", rows, "Post now")
        }
    };
    rows.push(node::action(CONFIRM_CANCEL, "Cancel", "camcraft.cancel", None));
    rows.push(node::person_only(node::action(button, go, "camcraft.confirm", None)));
    Some(node::section("camcraft.job/confirm", Some(title), rows))
}

fn model(s: &State) -> Value {
    let part = s.job.steps.part.as_ref();
    let stale = s.job.is_stale(s.seen());
    let now = match part {
        None => "None".to_owned(),
        Some(p) if stale => format!("{} (older than the design)", p.body),
        Some(p) => format!("{} (as in the design)", p.body),
    };
    let mut rows = vec![node::readout("camcraft.job/part/now", "Model", &now)];
    if let Some(p) = part {
        rows.extend(lines("camcraft.job/part/note", Some("info"), p.notes.iter().map(String::as_str)));
    }
    if let Some(t) = s.files.typed_now() {
        let text = "Export the body as STEP and type the file's path: SolidCraft cannot hand it over yet. Whether the file is the current design cannot be checked.";
        rows.push(node::body("camcraft.job/part/stub", text));
        rows.push(node::text_field(STEP_FILE, "STEP file", &t.step, s.form.revision));
    }
    rows.push(node::action(IMPORT, if stale { "Import again" } else { "Import part" }, "camcraft.import-part", None));
    node::section("camcraft.job/part", Some("Model"), rows)
}

fn stock(s: &State) -> Value {
    let (f, limit) = (&s.form, (Some(0.0), Some(1000.0)));
    let rows = vec![
        node::readout("camcraft.job/stock/now", "Stock", if s.job.steps.stock { "Box around the model" } else { "Not set" }),
        node::number_field(SIDE, "Extra on each side", f.side, Some("mm"), limit.0, limit.1, f.revision),
        node::number_field(TOP, "Extra on top", f.top, Some("mm"), limit.0, limit.1, f.revision),
        set_both(s),
    ];
    node::section("camcraft.job/stock", Some("Stock"), rows)
}

fn zero(s: &State) -> Value {
    let f = &s.form;
    let zero = match f.zero {
        Zero::Corner => "corner",
        Zero::Centre => "centre",
    };
    let offsets = [("1", "G54"), ("2", "G55"), ("3", "G56"), ("4", "G57"), ("5", "G58"), ("6", "G59")];
    let rows = vec![
        node::readout("camcraft.job/stock/zero-now", "Work zero", s.job.steps.offset.as_deref().unwrap_or("Not set")),
        node::choice(ZERO, "Point on the stock's top", &[("corner", "Front left corner"), ("centre", "Centre")], zero, f.revision),
        node::choice(OFFSET, "Work offset", &offsets, &f.offset.to_string(), f.revision),
        set_both(s),
    ];
    node::section("camcraft.job/zero", Some("Work zero"), rows)
}

/// CamCraft gets the stock and the zero on it together, from either page.
fn set_both(s: &State) -> Value {
    node::action(STOCK, "Set stock and work zero", "camcraft.stock", s.job.before_setup(s.seen()))
}

fn tools(s: &State) -> Value {
    let f = &s.form;
    let blocked = s.job.before_setup(s.seen()).or(s.job.steps.pocket.is_some().then_some("The pocket already uses its tool."));
    let mut rows = vec![
        node::readout("camcraft.job/tool/now", "Tool", s.job.steps.tool.as_deref().unwrap_or("None yet")),
        node::number_field(DIAMETER, "End mill diameter", f.diameter, Some("mm"), Some(0.1), Some(200.0), f.revision),
        node::action(FIND_TOOL, "Find in CamCraft's catalog", "camcraft.tool", blocked),
    ];
    if !f.tools.is_empty() {
        let options: Vec<(&str, &str)> = f.tools.iter().map(|(n, l)| (n.as_str(), l.as_str())).collect();
        rows.push(node::choice(TOOL_LIST, "End mill", &options, &f.tool, f.revision));
        rows.push(node::action(ADD_TOOL, "Add this tool", "camcraft.tool", blocked));
    }
    node::section("camcraft.job/tool", Some("Tools"), rows)
}

// ---- right --------------------------------------------------------------------------

/// The groups stand in the order of CamCraft's milling pages. "Entry and exit" and "Accuracy and
/// output" are left out: this add-in cannot change anything in them yet.
fn operation(s: &State) -> Value {
    let picked = match s.seen().picked() {
        Ok((b, _)) => format!("One face of {}", b.name),
        Err(_) => "None".to_owned(),
    };
    let steps = &s.job.steps;
    let mut geometry = vec![node::readout("camcraft.operation/pick/now", "Picked in the view", &picked)];
    let Some(p) = &steps.pocket else {
        let why = s.job.before_pocket(s.seen());
        geometry.push(node::action(POCKET, "Add a pocket on this floor", "camcraft.pocket", why));
        let text = why.unwrap_or("Pick the flat floor of the pocket in the view.");
        return node::section(
            OPERATION,
            None,
            vec![
                node::heading("camcraft.operation/title", "No operation yet"),
                node::body("camcraft.operation/empty", text),
                node::section("camcraft.operation/pick", Some("Geometry"), geometry),
            ],
        );
    };
    geometry.insert(
        0,
        node::readout("camcraft.operation/pick/source", "Source", if p.floor_is_current { "Picked floor" } else { "Pick the floor again" }),
    );
    geometry.push(node::action(POCKET, "Use the picked floor", "camcraft.pocket", s.job.before_pocket(s.seen())));

    let mut head = vec![node::readout("camcraft.operation/state/now", "State", state_word(&p.status))];
    if let Some(why) = s.job.before_generate(s.seen()) {
        head.push(node::body("camcraft.operation/state/next", why));
    } else if p.needs_generate() {
        head.push(node::body(
            "camcraft.operation/state/next",
            "Press Generate on the Actions tab. It can be stopped in the list of running operations in the view.",
        ));
    }
    head.extend(lines("camcraft.operation/state/note", Some("warning"), p.notes.iter().map(String::as_str)));

    let fields = |group: Group| {
        SETTINGS.iter().filter(move |f| f.group == group).filter_map(|f| {
            let (_, v) = p.values.iter().find(|(n, _)| n == f.name)?;
            Some(node::number_field(&format!("{SETTING}{}", f.name), f.label, *v, Some(f.unit), Some(0.0), None, s.form.revision))
        })
    };
    let mut tool = vec![node::readout("camcraft.operation/tool/now", "Tool", steps.tool.as_deref().unwrap_or("None yet"))];
    tool.extend(fields(Group::Tool));
    let mut heights = vec![
        node::readout("camcraft.operation/heights/top", "Top Z", "Top of the stock"),
        node::readout("camcraft.operation/heights/bottom", "Bottom Z", "Picked floor"),
    ];
    heights.extend(fields(Group::Heights));
    let passes: Vec<Value> = fields(Group::Passes).collect();

    let mut all = vec![
        node::heading("camcraft.operation/title", "2D Pocket"),
        node::section("camcraft.operation/state", None, head),
        node::section("camcraft.operation/tool", Some("Tool"), tool),
        node::section("camcraft.operation/pick", Some("Geometry"), geometry),
        node::section("camcraft.operation/heights", Some("Heights"), heights),
    ];
    if !passes.is_empty() {
        all.push(node::section("camcraft.operation/passes", Some("Passes"), passes));
    }
    node::section(OPERATION, None, all)
}

// ---- bottom -------------------------------------------------------------------------

fn checks(s: &State) -> Value {
    let checks = s.job.steps.checks.as_ref();
    let mut all = Vec::new();
    if let Some(t) = &s.trouble {
        // The label stands apart, so the text below it is exactly what was said.
        let mut rows = vec![node::notice("camcraft.checks/trouble/text", "error", t.text())];
        let findings = crate::job::read_findings(t.findings());
        rows.extend(lines("camcraft.checks/trouble/finding", Some("error"), findings.iter().map(|f| f.text.as_str())));
        all.push(node::section("camcraft.checks/trouble", Some(t.label()), rows));
    }

    let findings = checks.map(|c| c.findings.as_slice()).unwrap_or_default();
    let (stop, review) = (findings.iter().filter(|f| f.holds_post).count(), findings.iter().filter(|f| !f.holds_post).count());
    let counts = match checks {
        None => "Nothing is checked yet.".to_owned(),
        Some(_) if findings.is_empty() => format!("{FROM_CAMCRAFT}: no issues."),
        Some(_) => format!("{FROM_CAMCRAFT}: {stop} stop the post, {review} to review."),
    };
    let mut rows = vec![node::body("camcraft.checks/issues/counts", &counts)];
    // What stops the post comes first.
    let (first, then): (Vec<_>, Vec<_>) = findings.iter().partition(|f| f.holds_post);
    rows.extend(first.into_iter().chain(then).enumerate().map(|(i, f)| {
        let severity = if f.holds_post { "error" } else { "warning" };
        node::notice(&format!("camcraft.checks/findings/{i}"), severity, &f.text)
    }));
    all.push(node::section("camcraft.checks/issues", Some("Issues"), rows));

    let summary = match checks {
        None => "Did not run on this toolpath",
        Some(c) => match (c.ok, c.not_checked.is_empty()) {
            (Some(true), true) => "CamCraft: ok",
            (Some(true), false) => "CamCraft: ok, but not everything was checked",
            (Some(false), _) => "CamCraft: not ok",
            (None, _) => "CamCraft gave no overall answer",
        },
    };
    let path = match s.shown {
        None => "Not in the view".to_owned(),
        Some(p) if p.simplified => format!("{} moves in the view, simplified for display", p.moves),
        Some(p) => format!("{} moves in the view", p.moves),
    };
    let mut rows = vec![node::readout("camcraft.checks/path/now", "Toolpath", &path), node::readout("camcraft.checks/verify/now", "Verify", summary)];
    if let Some(c) = checks {
        let open: Vec<String> = c.not_checked.iter().map(|t| format!("Did not check: {t}")).collect();
        rows.extend(lines("camcraft.checks/open", Some("warning"), open.iter().map(String::as_str)));
    }
    rows.push(node::action(VERIFY, "Verify", "camcraft.verify", s.job.before_verify(s.seen())));
    all.push(node::section("camcraft.checks/verify", Some("Checks"), rows));

    let mut options = vec![(AS_THE_JOB, "As the job says")];
    options.extend(s.form.posts.iter().map(|p| (p.as_str(), p.as_str())));
    let mut rows = vec![node::choice(POST_LIST, "Post", &options, if s.form.post.is_empty() { AS_THE_JOB } else { &s.form.post }, s.form.revision)];
    if let Some(t) = s.files.typed_now() {
        rows.push(node::text_field(GCODE_FILE, "G-code file (full path)", &t.gcode, s.form.revision));
    }
    rows.push(node::action(POST, "Post...", "camcraft.post", s.before_person().or(s.job.before_post(s.seen()))));
    if !s.job.steps.posted.is_empty() {
        rows.push(node::body("camcraft.checks/post/done", "CamCraft wrote:"));
        rows.extend(lines("camcraft.checks/post/wrote", None, s.job.steps.posted.iter().map(String::as_str)));
    }
    all.push(node::section("camcraft.checks/post", Some("Post"), rows));
    node::section(CHECKS, None, all)
}
