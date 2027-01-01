//! The add-in host against this test program playing the add-in, and against folders on disk.
use super::*;
use craft_addin::{App, Command, Context, node};
use craft_addin_host::{Transport, TrustSpec};
use serde_json::json;

use crate::scenario::{Harness, rect_of};
use crate::ui_intent::{Act, HostInstance, InstanceEpoch, Intent, ModuleId, Node, NodeId, NodeKind, Phase, SelectMode, ValueData};

/// The test below that is not one: it is the add-in's program.
const ECHO: &str = "addins::tests::the_echo_addin_the_other_tests_start";

/// This program, started again to be the add-in. The channel is `local-1`, so what the test runner
/// prints is only a log.
fn echo_spec() -> LaunchSpec {
    LaunchSpec {
        executable: std::env::current_exe().unwrap(),
        args: ["--exact", ECHO, "--ignored", "--nocapture"].map(str::to_owned).to_vec(),
        cwd: None,
        transports: vec![Transport::Local1],
        scope: None,
        trust: None,
    }
}

#[derive(Default)]
struct Echo {
    said: u32,
    picked: String,
    /// The body it was sent last, and what it heard of its moves.
    body: Option<(String, u64)>,
    outdated: Option<bool>,
    /// How often "Post now" was pressed.
    posted: u32,
    /// What came of its save dialog.
    kept: String,
    /// The file typed into its panel.
    file: String,
}

fn parts(echo: &Echo) -> Value {
    let row = |id: &str, name: &str| node::Row::new(id, name).selected(echo.picked == id);
    let rows = vec![row("echo.parts/list/pin", "Pin"), row("echo.parts/list/plate", "Plate")];
    let picked = node::body("echo.parts/picked", &format!("picked {}", echo.picked));
    let design = node::body("echo.parts/design", &format!("body {:?} outdated {:?}", echo.body, echo.outdated));
    let posted = node::body("echo.parts/posted", &format!("posted {}", echo.posted));
    let post = node::person_only(node::action("echo.parts/post", "Post now", "echo.post", None));
    let kept = node::body("echo.parts/kept", &format!("kept {}", echo.kept));
    let file = node::text_field("echo.parts/file", "File", &echo.file, 0);
    // "tall" in the file field puts more above the button than the panel can show.
    let above = (0..if echo.file == "tall" { 150 } else { 0 }).map(|i| node::body(&format!("echo.parts/above{i}"), "above the button"));
    let below = [post, picked, design, kept, node::list("echo.parts/list", rows), file];
    node::section("echo.parts", None, std::iter::once(posted).chain(above).chain(below).collect())
}

/// A setup's moves over the body it knows: a rapid of 100 mm and a cut.
fn moves(echo: &Echo) -> overlay_wire::MoveSet {
    let bodies = echo.body.iter().map(|(body, revision)| overlay_wire::BodyRevision { body: body.clone(), revision: *revision });
    overlay_wire::MoveSet {
        id: "op1".into(),
        setup: "Setup 1".into(),
        title: "Pocket".into(),
        bodies: bodies.collect(),
        moves: vec![
            overlay_wire::Move { kind: overlay_wire::MoveKind::Rapid, points: vec![0.0, 0.0, 30.0, 100.0, 0.0, 30.0] },
            overlay_wire::Move { kind: overlay_wire::MoveKind::Feed, points: vec![0.0, 0.0, 20.0, 10.0, 0.0, 20.0, 10.0, 10.0, 20.0] },
        ],
    }
}

fn echo() -> App<Echo> {
    App::new("echo", "Echo", "1.2.3", Echo::default)
        .command(
            Command::new("say", "Say", "Gives back what it was given.")
                .params_schema(json!({"type": "object", "properties": {"text": {"type": "string"}}})),
            |echo: &mut Echo, _: &Context, params: Value| -> Result<Value, Failure> {
                echo.said += 1;
                Ok(json!({"said": params.get("text"), "count": echo.said}))
            },
        )
        .optional(design_wire::DESIGN, design_wire::MAJOR, design_wire::MINOR)
        .optional(overlay_wire::OVERLAY, overlay_wire::MAJOR, overlay_wire::MINOR)
        .command(Command::new("cut", "Cut", "Shows its moves."), |echo: &mut Echo, cx: &Context, _: Value| -> Result<Value, Failure> {
            cx.show_moves(&moves(echo)).map_err(|e| core::Code::Internal.failure(e))?;
            Ok(Value::Null)
        })
        .optional(files_wire::NAME, files_wire::MAJOR, files_wire::MINOR)
        .command(Command::new("keep", "Keep", "Asks where to save, and is unsaved until it knows."), |echo: &mut Echo, cx: &Context, _: Value| {
            cx.unsaved(Some("Part.nc"));
            echo.kept = match cx.pick_save("Part.nc", &["nc"]) {
                Ok(path) => path.unwrap_or_else(|| "nowhere".into()),
                Err(f) => f.message().to_owned(),
            };
            Ok::<_, Failure>(Value::Null)
        })
        .command(Command::new("wait", "Wait", "Goes on until it is stopped.").cancellable(), |_: &mut Echo, cx: &Context, _: Value| {
            let started = Instant::now();
            while !cx.cancelled() && started.elapsed() < START_TIMEOUT {
                cx.progress(Some(0.25), "Waiting for Stop");
                std::thread::sleep(Duration::from_millis(5));
            }
            Err::<Value, _>(craft_addin::stopped())
        })
        .command(Command::new("flood", "Flood", "Sends a hundred large sets of moves at once."), |_: &mut Echo, cx: &Context, _: Value| {
            let cut = overlay_wire::Move { kind: overlay_wire::MoveKind::Feed, points: vec![1.5; 30_000] };
            let set = overlay_wire::MoveSet { moves: vec![cut], ..moves(&Echo::default()) };
            (0..100).for_each(|_| cx.notify(overlay_wire::SHOW_MOVES, &set));
            Ok::<_, Failure>(Value::Null)
        })
        .command(Command::new("saved", "Saved", "Nothing is unsaved."), |_: &mut Echo, cx: &Context, _: Value| {
            cx.unsaved(None);
            Ok::<_, Failure>(Value::Null)
        })
        .command(Command::new("typed", "Typed", "Gives back the file typed into its panel."), |echo: &mut Echo, _: &Context, _: Value| {
            Ok::<_, Failure>(json!({"file": echo.file}))
        })
        .on_notify(design_wire::BODIES, |echo: &mut Echo, cx: &Context, params: Value| {
            let sent: design_wire::Bodies = serde_json::from_value(params).unwrap();
            echo.body = sent.bodies.first().map(|b| (b.name.clone(), b.revision));
            cx.snapshot("echo.parts", parts(echo));
        })
        .on_notify(overlay_wire::OUTDATED, |echo: &mut Echo, cx: &Context, params: Value| {
            echo.outdated = Some(serde_json::from_value::<overlay_wire::Outdated>(params).unwrap().outdated);
            cx.snapshot("echo.parts", parts(echo));
        })
        .panel("echo.parts", "Parts", "tool_panel", parts)
        .panel("other.parts", "Not its own", "tool_panel", |_: &Echo| node::body("other.parts", "never shown"))
        .on_intent(|echo: &mut Echo, _: &Context, _: &str, id: &str, act: &Value, _: &str| {
            echo.posted += u32::from(id == "echo.parts/post" && node::is_activate(act));
            if let Some(text) = node::set_value(act).and_then(Value::as_str) {
                echo.file = text.to_owned();
            }
            if let Some((rows, node::SelectMode::Replace)) = node::selection(act) {
                echo.picked = rows.first().copied().unwrap_or_default().to_owned();
            }
            Ok(())
        })
}

#[test]
#[ignore = "not a test: the add-in program the other tests start"]
fn the_echo_addin_the_other_tests_start() {
    // Run by hand (`--ignored`) there is no host, and its stdin would be waited on for ever.
    if std::env::var_os("CRAFT_CHANNEL").is_some_and(|v| v == "1") {
        echo().serve().unwrap();
    }
}

/// The running echo add-in, taken over the way a background start is.
fn adopt_echo(h: &mut Harness) {
    let spec = echo_spec();
    let (tx, rx) = mpsc::channel();
    tx.send(start_process(&spec, &host_info(TrustPolicy::off(), None), None)).unwrap();
    h.app.addins.starting.insert("echo".into(), Starting { spec, name: "Echo".into(), rx });
    poll_starting(&mut h.app);
    assert!(h.app.addins.running.contains_key("echo"), "{:?}", h.app.status);
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sc-addins-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// An add-in folder for this platform whose program is `program`.
fn install(root: &Path, folder: &str, id: &str, program: &[u8]) -> PathBuf {
    let dir = root.join(folder);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join("bin/x.exe"), program).unwrap();
    let here = HostInfo::platform_here();
    let manifest = json!({"id": id, "name": "Trial", "version": "1.0.0", "requires": [],
        "platforms": [{"os": here.os, "arch": here.arch, "executable": "bin/x.exe"}]});
    std::fs::write(dir.join("addin.json"), manifest.to_string()).unwrap();
    dir
}

/// A window that found the add-ins in `root`, as if it had scanned it.
fn found_in(root: &Path) -> Harness {
    let mut h = Harness::new();
    h.frames(1);
    h.app.addins.roots = vec![root.to_owned()];
    h.app.addins.found = discover(&h.app.addins.roots, &HostInfo::platform_here(), &host_info(TrustPolicy::off(), None).offers);
    h
}

#[test]
fn the_echo_addin_starts_answers_and_stops() {
    let started = start_process(&echo_spec(), &host_info(TrustPolicy::off(), None), None).unwrap();
    let Started { process, commands: declared, workspaces, modules } = started;
    assert_eq!(declared.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Say", "Cut", "Keep", "Wait", "Flood", "Saved", "Typed"]);
    assert!(workspaces.is_empty(), "it declares none: the manifest's count");
    assert_eq!(modules.len(), 2);
    assert_eq!((process.hello.addin.id.as_str(), process.hello.addin.version.as_str()), ("echo", "1.2.3"));
    let run = commands::Run { name: "say".into(), params: json!({"text": "hi"}) };
    assert_eq!(process.call(commands::RUN, &run, START_TIMEOUT).unwrap(), json!({"said": "hi", "count": 1}));
    assert_eq!(process.call(commands::RUN, &run, START_TIMEOUT).unwrap()["count"], 2);
    // Asked to end, it ends by itself, well before it would be killed.
    let asked = Instant::now();
    process.shutdown(Duration::from_secs(20));
    assert!(asked.elapsed() < Duration::from_secs(15), "it left when asked");
}

#[test]
fn an_addin_that_ends_by_itself_is_reported_and_can_be_started_again() {
    crate::i18n::install();
    let mut h = Harness::new();
    adopt_echo(&mut h);
    h.app.addins.running.get_mut("echo").unwrap().sup.kill();
    let deadline = Instant::now() + START_TIMEOUT;
    while h.app.addins.running["echo"].stopped.is_none() && Instant::now() < deadline {
        tick(&mut h.app);
        std::thread::sleep(Duration::from_millis(5));
    }
    let stopped = h.app.addins.running["echo"].stopped.clone().expect("the end of the program is seen");
    assert!(stopped.starts_with("Echo stopped"), "{stopped}");
    assert_eq!(h.app.status.as_ref().map(|s| s.0.as_str()), Some(stopped.as_str()));
    adopt_echo(&mut h);
    assert!(h.app.addins.running["echo"].stopped.is_none());
    stop(&mut h.app, "echo");
    assert!(h.app.addins.running.is_empty());
}

#[test]
fn an_idle_addin_stops_unless_it_is_kept() {
    let mut h = Harness::new();
    adopt_echo(&mut h);
    let ctx = h.ctx.clone();
    stop_idle(&mut h.app, &ctx);
    assert!(h.app.addins.running.contains_key("echo"), "it has five minutes");
    h.app.addins.settings.idle_minutes = 0;
    h.app.addins.settings.addins.insert("echo".into(), settings::PerAddin { policy: Policy::KeepRunning, ..Default::default() });
    stop_idle(&mut h.app, &ctx);
    assert!(h.app.addins.running.contains_key("echo"), "kept until SolidCraft closes");
    h.app.addins.settings.addins.clear();
    stop_idle(&mut h.app, &ctx);
    assert!(h.app.addins.running.is_empty());
}

/// One with work that is not saved, or that is in the middle of something, does not stop for not
/// being used.
#[test]
fn an_idle_addin_with_something_to_lose_is_not_stopped() {
    let mut h = Harness::new();
    adopt_echo(&mut h);
    h.app.addins.settings.idle_minutes = 0;
    let ctx = h.ctx.clone();
    let echo = |h: &mut Harness| h.app.addins.running.get_mut("echo").map(|r| (r.unsaved.clone(), r.works())).expect("it still runs");
    h.app.addins.running.get_mut("echo").unwrap().unsaved = Some("Part.nc".into());
    stop_idle(&mut h.app, &ctx);
    assert_eq!(echo(&mut h), (Some("Part.nc".into()), false));
    h.app.addins.running.get_mut("echo").unwrap().unsaved = None;
    // Pressed in its panel: what a button there starts is work too.
    let node = NodeId::new("echo.parts/post").unwrap();
    let intent = Intent {
        node,
        instance: InstanceEpoch { module: "echo.parts".into(), instance: h.app.addins.starts },
        act: Act::Activate,
        phase: Phase::Commit,
    };
    h.app.addins.bridge.0.borrow().input.sink(HostInstance::default()).post(intent).unwrap();
    panels::take_input(&mut h.app);
    let running = h.app.addins.running.get_mut("echo").unwrap();
    panels::send_input(&running.panels, running.sup.current().unwrap(), &mut running.seq, &mut running.asked);
    stop_idle(&mut h.app, &ctx);
    assert_eq!(echo(&mut h), (None, true));
    pump(&mut h, |h| !h.app.addins.running["echo"].asked_work());
    // Its panel may still be on its way.
    let deadline = Instant::now() + START_TIMEOUT;
    while h.app.addins.running.contains_key("echo") {
        assert!(Instant::now() < deadline, "it has nothing to do any more");
        tick(&mut h.app);
        stop_idle(&mut h.app, &ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The window's own input, as the person at the computer makes it.
fn person_clicks(h: &mut Harness, target: &str) {
    let at = rect_of(target).unwrap_or_else(|| panic!("{target} is drawn")).center();
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.frame_with(vec![egui::Event::PointerMoved(at)]);
    h.frame_with(vec![button(true)]);
    h.frame_with(vec![button(false)]);
}

/// Every other way to end it asks first, and "Keep running" puts back what was chosen. A script may
/// say that, and never that the work is lost.
#[test]
fn an_addin_with_unsaved_work_is_ended_only_after_a_yes() {
    crate::i18n::install();
    let (mut h, root) = addins_page("unsaved");
    adopt_echo(&mut h);
    let keep_unsaved = |h: &mut Harness| h.app.addins.running.get_mut("echo").unwrap().unsaved = Some("Part.nc".into());
    keep_unsaved(&mut h);
    let script_keeps = |h: &mut Harness| {
        h.frames(2);
        assert!(h.app.addins.question.is_some(), "it asks");
        h.step(&json!({"click": {"handle": "dialog:Keep running"}})).unwrap();
        h.frames(2);
        assert!(h.app.addins.question.is_none());
    };
    let person_loses_it = |h: &mut Harness, letter: &str| {
        h.frames(2);
        let at = rect_of("dialog:ok").expect("the question is drawn").center();
        h.call("ui.click", json!({"x": at.x, "y": at.y}));
        h.frames(3);
        h.call("ui.key", json!({"key": letter}));
        h.frames(3);
        assert!(h.app.addins.question.is_some() && h.app.addins.running.contains_key("echo"), "a script does not end it");
        assert!(!h.app.quit_requested);
        assert_eq!(h.app.status.as_ref().map(|s| s.0.as_str()), Some("This button needs a click from the person at the computer."));
        person_clicks(h, "dialog:ok");
        h.frames(2);
        assert!(h.app.addins.question.is_none());
    };
    let runs = |h: &Harness| h.app.addins.running.contains_key("echo");
    let all_ways: [fn(&mut SolveApp); 4] = [
        |app| leaving::end(app, leaving::Then::Close("echo".into())),
        |app| leaving::end(app, leaving::Then::Restart("echo".into())),
        |app| settings::turn_off(app, "echo"),
        |app| crate::documents::request_quit(app),
    ];
    for way in all_ways {
        way(&mut h.app);
        assert!(runs(&h), "nothing ends before the answer");
        script_keeps(&mut h);
        assert!(runs(&h) && h.app.addins.settings.of("echo").enabled && !h.app.quit_requested);
    }
    let refused = h.call("app.quit", json!({"ask": false}));
    assert!(refused["error"].as_str().is_some_and(|e| e.contains("Part.nc")), "{refused}");
    leaving::end(&mut h.app, leaving::Then::Close("echo".into()));
    person_loses_it(&mut h, "S");
    assert!(!runs(&h));
    // Nothing to lose: nothing is asked.
    adopt_echo(&mut h);
    leaving::end(&mut h.app, leaving::Then::Close("echo".into()));
    assert!(!runs(&h) && h.app.addins.question.is_none());
    // A yes to a quit that has ended meanwhile is kept for no later one.
    leaving::end(&mut h.app, leaving::Then::Quit);
    assert!(!h.app.addins.quit_agreed);
    // Nor is one when the person cancels at a design that is not saved.
    h.app.run("parameters.add", json!({"name": "width", "expression": "12 mm"})).unwrap();
    crate::documents::request_quit(&mut h.app);
    h.app.addins.quit_agreed = true;
    crate::documents::answer_prompt(&mut h.app, crate::documents::Answer::Cancel);
    assert!(!h.app.addins.quit_agreed && h.app.docs.quitting.is_none());
    h.app.run("edit.undo", json!({})).unwrap();
    h.app.session.discard_unsaved();
    adopt_echo(&mut h);
    keep_unsaved(&mut h);
    // A quit that was called off takes its question along, and a yes left over from one is none.
    crate::documents::request_quit(&mut h.app);
    assert!(h.app.addins.question.is_some());
    crate::documents::quit_cancelled(&mut h.app);
    assert!(h.app.addins.question.is_none());
    h.app.addins.quit_agreed = true;
    crate::documents::request_quit(&mut h.app);
    assert!(h.app.addins.question.is_some() && !h.app.quit_requested, "it asks again");
    person_loses_it(&mut h, "Q");
    assert!(h.app.quit_requested);
    stop(&mut h.app, "echo");
    let _ = std::fs::remove_dir_all(root);
}

/// A quit that may not ask is refused while an add-in has unsaved work, and says whose.
#[test]
fn a_quit_without_questions_names_the_addin_with_unsaved_work() {
    crate::i18n::install();
    let mut h = Harness::new();
    adopt_echo(&mut h);
    h.app.addins.running.get_mut("echo").unwrap().unsaved = Some("Part.nc".into());
    let refused = h.call("app.quit", json!({"ask": false}));
    assert!(refused["error"].as_str().is_some_and(|e| e.contains("Echo: Part.nc is not saved.")), "{refused}");
    assert!(!h.app.quit_requested && h.app.addins.running.contains_key("echo"));
    stop(&mut h.app, "echo");
}

/// One that is forced goes ahead as it does for designs, and says what the add-in lost.
#[test]
fn a_forced_quit_names_what_an_addin_lost() {
    crate::i18n::install();
    let mut h = Harness::new();
    adopt_echo(&mut h);
    h.app.addins.running.get_mut("echo").unwrap().unsaved = Some("Part.nc".into());
    let reply = h.call("app.quit", json!({"ask": false, "force": true}));
    assert_eq!(reply["result"]["quitting"], true, "{reply}");
    assert_eq!(reply["result"]["addins_lost"], json!(["Echo: Part.nc is not saved."]), "{reply}");
    stop(&mut h.app, "echo");
}

/// Starts the add-in and gives back why that failed: the text, and what the user is asked.
fn start_fails(h: &mut Harness, id: &str) -> (String, Option<Yes>) {
    launch(&mut h.app, id);
    let deadline = Instant::now() + START_TIMEOUT;
    while !h.app.addins.starting.is_empty() && Instant::now() < deadline {
        poll_starting(&mut h.app);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(h.app.addins.running.is_empty() && h.app.addins.starting.is_empty());
    let failed = &h.app.addins.failed[id];
    assert_eq!(h.app.status.as_ref().map(|s| (s.0.as_str(), s.2)), Some((failed.text.as_str(), false)), "shown, as a refusal");
    (failed.text.clone(), failed.yes)
}

/// Gives `root` permissions of its own: another program may have let its accounts write to the
/// temporary folder, and an add-in others can change is not started.
#[cfg(windows)]
fn make_private(root: &Path) {
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    let who = std::process::Command::new(system.join("whoami.exe")).args(["/user", "/fo", "csv", "/nh"]).output().unwrap();
    let who = String::from_utf8_lossy(&who.stdout);
    let user = who.trim().rsplit(',').next().unwrap().trim_matches('"');
    assert!(user.starts_with("S-1-"), "{who}");
    let mut icacls = std::process::Command::new(system.join("icacls.exe"));
    icacls.arg(root).args(["/inheritance:r", "/grant:r"]);
    let done = icacls.args([user, "S-1-5-18", "S-1-5-32-544"].map(|sid| format!("*{sid}:(OI)(CI)F"))).output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stdout));
}

/// An add-in folder with a program that runs and ends, so a start that is not refused is told from
/// one that is by what it says.
fn install_real(root: &Path) -> PathBuf {
    #[cfg(windows)]
    make_private(root);
    let dir = install(root, "trial", "trial", b"");
    let real =
        if cfg!(windows) { PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/whoami.exe") } else { "/usr/bin/true".into() };
    std::fs::copy(real, dir.join("bin/x.exe")).unwrap();
    dir
}

/// An add-in nobody installed is refused before its program runs. The Developer add-ins switch lets
/// it in only after a yes, once for each folder and each change.
#[test]
fn an_addin_that_was_not_installed_starts_only_after_a_yes() {
    const RAN: &str = "The add-in stopped";
    crate::i18n::install();
    let root = scratch("uninstalled");
    let dir = install_real(&root);
    let mut h = found_in(&root);
    h.app.addins.settings_path = Some(root.join("addins.json"));
    assert!(usable(&h.app.addins, "trial").is_some(), "it is for this platform");
    assert!(!h.app.addins.settings.developer_addins, "off unless the user turns it on");
    let (text, yes) = start_fails(&mut h, "trial");
    assert!(text.contains("while Developer add-ins is on") && !text.contains("Reinstall") && yes.is_none(), "{text}");
    panels::trust_this_build(&mut h.app, "trial");
    assert!(h.app.addins.starting.is_empty(), "with the switch off there is nothing to allow");

    h.app.addins.settings.developer_addins = true;
    for _ in 0..2 {
        let (text, yes) = start_fails(&mut h, "trial");
        assert!(yes == Some(Yes::New) && text.contains(&*dir.join("bin").to_string_lossy()), "it names the program: {text}");
    }
    let allowed = |h: &mut Harness| {
        panels::trust_this_build(&mut h.app, "trial");
        let (text, yes) = start_fails(h, "trial");
        assert!(text.contains(RAN) && yes.is_none(), "its program ran: {text}");
    };
    allowed(&mut h);
    let (text, _) = start_fails(&mut h, "trial");
    assert!(text.contains(RAN), "asked once: {text}");
    load_pins(&mut h.app.addins);
    assert!(start_fails(&mut h, "trial").0.contains(RAN), "and kept for the next run of SolidCraft");
    // Another file beside the program is another build.
    std::fs::write(dir.join("bin/more.txt"), "x").unwrap();
    assert!(start_fails(&mut h, "trial").1 == Some(Yes::Changed));
    // And one more while the question is open: that is not what was asked.
    std::fs::write(dir.join("bin/more.txt"), "y").unwrap();
    // To enter its workspace does not make it so.
    entered(&mut h.app, "trial", "study");
    assert!(h.app.addins.starting.is_empty());
    panels::trust_this_build(&mut h.app, "trial");
    let failed = &h.app.addins.failed["trial"];
    assert!(h.app.addins.starting.is_empty() && failed.yes == Some(Yes::Changed), "{}", failed.text);
    assert!(failed.text.contains("after you were asked"), "{}", failed.text);
    allowed(&mut h);
    // The switch off again: the yes does not count without it.
    h.app.addins.settings.developer_addins = false;
    let (text, yes) = start_fails(&mut h, "trial");
    assert!(!text.contains(RAN) && yes.is_none(), "{text}");
    let _ = std::fs::remove_dir_all(root);
}

/// An add-in this build comes with starts with the Developer add-ins switch off and without a question,
/// and stays when the switch goes off. Another build of it in the same place is one nobody installed.
#[test]
fn an_addin_this_build_comes_with_needs_no_switch() {
    const RAN: &str = "The add-in stopped";
    crate::i18n::install();
    let root = scratch("shipped");
    let dir = install_real(&root);
    let list = |dir: &Path| {
        let mut manifest: Value = serde_json::from_slice(&std::fs::read(dir.join("addin.json")).unwrap()).unwrap();
        let files = craft_addin_host::trust::manifest_files(dir).unwrap();
        manifest["files"] = files.iter().map(|f| json!({"path": f.path, "sha256": f.sha256})).collect();
        let bytes = serde_json::to_vec_pretty(&manifest).unwrap();
        std::fs::write(dir.join("addin.json"), &bytes).unwrap();
        craft_addin_host::craft_channel::auth::to_hex(&<sha2::Sha256 as sha2::Digest>::digest(&bytes))
    };
    let hash = list(&dir);
    let mut h = found_in(&root);
    assert!(start_fails(&mut h, "trial").0.contains("Developer add-ins"));
    h.app.addins.shipped = shipped_in(&format!("other={},trial={hash}", "0".repeat(64)));
    assert_eq!(h.app.addins.shipped.len(), 2);
    let (text, yes) = start_fails(&mut h, "trial");
    assert!(text.contains(RAN) && yes.is_none(), "its program ran: {text}");
    let (_, spec) = usable(&h.app.addins, "trial").unwrap();
    assert!(trust_of(&h.app.addins, None).ships(spec.trust.as_ref().unwrap()));

    std::fs::write(dir.join("bin/more.txt"), "x").unwrap();
    assert!(start_fails(&mut h, "trial").0.contains("more.txt"));
    list(&dir);
    let mut h = found_in(&root);
    h.app.addins.shipped = shipped_in(&format!("trial={hash}"));
    assert!(start_fails(&mut h, "trial").0.contains("Developer add-ins"));
    let _ = std::fs::remove_dir_all(root);
}

/// A finished package before it goes out: `SHIPPED_IN` is the add-ins folder as its user gets it,
/// `SHIPPED` what SolidCraft is built with (`SOLIDCRAFT_SHIPPED_ADDINS`). Each named add-in starts with
/// the Developer add-ins switch off and shows its own icon.
#[test]
#[ignore = "needs a finished package: SHIPPED_IN=<its add-ins folder> SHIPPED=<id>=<SHA-256 of its addin.json>"]
fn the_addins_of_a_finished_package_start() {
    crate::i18n::install();
    let root = PathBuf::from(std::env::var_os("SHIPPED_IN").expect("SHIPPED_IN names the add-ins folder"));
    let list = std::env::var("SHIPPED").expect("SHIPPED names the add-ins");
    let mut h = found_in(&root);
    h.app.addins.logos = logos::read_all(&h.app.addins.found);
    h.app.addins.shipped = shipped_in(&list);
    assert_eq!(h.app.addins.shipped.len(), list.split(',').count(), "{list}");
    let data = scratch("package");
    h.app.addins.settings_path = Some(data.join("addins.json"));
    assert!(!h.app.addins.settings.developer_addins);
    for id in h.app.addins.shipped.iter().map(|s| s.id.clone()).collect::<Vec<_>>() {
        launch(&mut h.app, &id);
        let deadline = Instant::now() + START_TIMEOUT;
        while !h.app.addins.starting.is_empty() && Instant::now() < deadline {
            h.frames(1);
            std::thread::sleep(Duration::from_millis(5));
        }
        let failed = h.app.addins.failed.get(&id).map(|f| f.text.clone());
        assert!(h.app.addins.running.contains_key(&id), "{id}: {failed:?}");
        h.frames(2);
        assert!(logos::logo(&h.app, &id).is_some(), "{id} has an icon of its own");
        stop(&mut h.app, &id);
    }
    let _ = std::fs::remove_dir_all(data);
}

#[test]
fn the_list_of_shipped_addins_takes_whole_hashes_only() {
    let hash = "0a".repeat(32);
    let read = shipped_in(&format!(" one={hash}, two={hash}0,three,={hash},four={}", "0A".repeat(32)));
    assert_eq!(read, [Shipped { id: "one".into(), manifest_sha256: hash }]);
    assert!(shipped_in("").is_empty());
}

/// Where only the switch keeps an add-in from starting, its panels lead to the switch, and turning it
/// on asks about the open one at once.
#[test]
fn an_addin_that_only_the_switch_stops_leads_to_the_switch() {
    let (mut h, root) = addins_page("switch");
    h.app.prefs_window.shell.open = false;
    crate::workspace::enter(&mut h.app, "addin:trial/study").unwrap();
    let settle = |h: &mut Harness| {
        let deadline = Instant::now() + START_TIMEOUT;
        while !h.app.addins.starting.is_empty() && Instant::now() < deadline {
            h.frames(1);
            std::thread::sleep(Duration::from_millis(5));
        }
        h.frames(3);
    };
    settle(&mut h);
    let refused = core::Code::AddinUntrusted.failure("Nobody installed it.").with_remedy(Remedy::DeveloperAddins);
    could_not_start(&mut h.app, "trial", "Trial", &refused);
    h.frames(3);
    assert!(rect_of("addin:restart:trial.tree").is_none(), "to start it again would change nothing");
    h.step(&json!({"click": {"handle": "addin:settings:trial.tree"}})).unwrap();
    h.frames(3);
    assert!(h.app.prefs_window.shell.open);
    crate::prefs::reveal_preference(&mut h, "prefs:addins:developer");
    h.app.addins.settings.developer_addins = true;
    settings::changed_from(&mut h.app, false);
    assert!(h.app.addins.starting.contains_key("trial"), "the open one is started, which asks");
    settle(&mut h);
    let _ = std::fs::remove_dir_all(root);
}

/// "Allow this add-in" is on its card, and a script cannot press it.
#[test]
fn a_new_addin_is_allowed_by_the_person_only() {
    let (mut h, root) = addins_page("allow");
    h.app.addins.settings.developer_addins = true;
    let failure = core::Code::AddinUntrusted.failure("You have not allowed it yet.").with_remedy(Remedy::TrustBuild);
    could_not_start(&mut h.app, "trial", "Trial", &failure);
    h.frames(2);
    crate::prefs::reveal_preference(&mut h, "prefs:addin:trial:trust");
    let at = rect_of("prefs:addin:trial:trust").expect("the button is drawn").center();
    assert!(h.widget("Allow this add-in").is_some());
    let reply = h.call("ui.click", json!({"x": at.x, "y": at.y}));
    assert_eq!(reply["error"], "This button needs a click from the person at the computer.", "{reply}");
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.app.synthetic.extend([egui::Event::PointerMoved(at), button(true), button(false)]);
    h.frames(5);
    assert_eq!(h.app.status.as_ref().map(|s| s.0.as_str()), Some("This button needs a click from the person at the computer."));
    assert!(h.app.addins.pins.lock().unwrap().get("trial").is_none());
    let _ = std::fs::remove_dir_all(root);
}

/// Without the record of what was installed nothing starts, Developer add-ins or not.
#[test]
fn an_unreadable_pin_record_starts_nothing_and_is_not_overwritten() {
    crate::i18n::install();
    let root = scratch("pins");
    install(&root, "trial", "trial", b"not a program");
    let mut h = found_in(&root);
    h.app.addins.settings_path = Some(root.join("addins.json"));
    h.app.addins.settings.developer_addins = true;
    let pins = root.join("addin-pins.json");
    std::fs::write(&pins, "not a record").unwrap();
    load_pins(&mut h.app.addins);
    launch(&mut h.app, "trial");
    assert!(h.app.addins.starting.is_empty() && h.app.addins.running.is_empty());
    assert!(h.app.status.as_ref().is_some_and(|s| s.0.contains("could not be read")), "{:?}", h.app.status);
    save_pins(&h.app.addins);
    assert_eq!(std::fs::read_to_string(&pins).unwrap(), "not a record");
    let _ = std::fs::remove_dir_all(root);
}

/// Two folders with one id: the one that can start is the one used.
#[test]
fn one_folder_stands_for_an_addin_id() {
    let root = scratch("twice");
    install(&root.join("a"), "one", "trial", b"x");
    install(&root.join("b"), "two", "trial", b"x");
    let mut state = State { roots: vec![root.join("b"), root.join("a")], ..Default::default() };
    state.found = discover(&state.roots, &HostInfo::platform_here(), &host_info(TrustPolicy::off(), None).offers);
    assert_eq!((state.found.len(), installed(&state).len()), (2, 1));
    let (d, spec) = usable(&state, "trial").expect("the one under the first root");
    assert!(d.dir.starts_with(root.join("b")), "{}", d.dir.display());
    // Its launch is checked up to the folder it was found under, not up to another.
    assert_eq!(trust_of(&state, spec.trust.as_ref().map(|t: &TrustSpec| t.dir.as_path())).root, Some(root.join("b")));
    state.settings.addins.insert("trial".into(), settings::PerAddin { enabled: false, ..Default::default() });
    assert!(usable(&state, "trial").is_none(), "turned off by the user");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn unreadable_settings_are_the_safe_defaults() {
    let root = scratch("settings");
    let path = root.join("addins.json");
    assert_eq!(settings::load(Some(&path)), Settings::default());
    std::fs::write(&path, "{ not json").unwrap();
    assert!(!settings::load(Some(&path)).developer_addins);
    std::fs::write(&path, r#"{"idle_minutes": 9999, "addins": {"echo": {"policy": "at_startup"}}, "later": 1}"#).unwrap();
    let settings = settings::load(Some(&path));
    assert_eq!((settings.of("echo").policy, settings.of("other").policy), (Policy::AtStartup, Policy::WhenOpen));
    assert!(settings.of("echo").enabled && settings.idle() == Duration::from_secs(240 * 60));
    let _ = std::fs::remove_dir_all(root);
}

/// Three add-ins as the menu meets them: one with its icon and two workspaces' tabs, one blocked
/// on this platform, one that declares no workspace. None of their programs can start.
fn install_three(h: &mut Harness, name: &str) -> PathBuf {
    let root = scratch(name);
    let manifest = |id: &str, name: &str, extra: Value| {
        let mut m = json!({"id": id, "name": name, "version": "1.2.0", "description": format!("{name} does a thing. More words here."),
            "platforms": [{"os": "windows", "arch": "x86_64", "executable": "bin/x.exe"}], "requires": []});
        for (k, v) in extra.as_object().into_iter().flatten() {
            m[k] = v.clone();
        }
        serde_json::from_value::<craft_addin_host::Manifest>(m).unwrap()
    };
    // Named like a built-in workspace: its row must still be its own.
    let ws = json!([{"id": "study", "name": "Design", "ribbon": [
        {"name": "Setup", "groups": [{"name": "Study", "commands": [{"command": "stress", "title": "Stress", "icon": "mesh_body"}]}]},
        {"name": "Solve", "groups": [{"name": "Solve", "commands": [{"command": "solve", "title": "Solve", "icon": "timeline_play"}]}]}],
        "panels": [{"module": "trial.tree", "zone": "left"}, {"module": "trial.sizes", "zone": "left"}, {"module": "trial.log", "zone": "bottom"}]}]);
    let trial = root.join("trial");
    std::fs::create_dir_all(&trial).unwrap();
    image::RgbaImage::from_pixel(64, 64, image::Rgba([40, 120, 220, 255])).save(trial.join("icon.png")).unwrap();
    let available = |dir: &Path| {
        let spec =
            LaunchSpec { executable: dir.join("bin/x.exe"), args: vec![], cwd: None, transports: vec![Transport::Local1], scope: None, trust: None };
        Status::Available(spec)
    };
    let blocked = core::Code::PlatformUnsupported.failure("Blocked is not available here: no ARM build yet.");
    // The first frame looks for add-ins itself.
    h.frames(1);
    h.app.addins.found = vec![
        Discovered {
            dir: trial.clone(),
            manifest: Some(manifest("trial", "Trial", json!({"workspaces": ws, "icon": "icon.png"}))),
            status: available(&trial),
        },
        Discovered { dir: root.join("blocked"), manifest: Some(manifest("blocked", "Blocked", json!({}))), status: Status::Blocked(blocked) },
        Discovered { dir: root.join("bare"), manifest: Some(manifest("bare", "Bare", json!({}))), status: available(&root.join("bare")) },
    ];
    h.app.addins.logos = logos::read_all(&h.app.addins.found);
    h.frames(2);
    root
}

/// Every row of the workspace menu is the same large row; an add-in that is blocked, or has no
/// workspace, is not in it.
#[test]
fn addin_rows_of_the_workspace_menu_are_as_tall_as_designs() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.preferences.workspace_follows_view = false;
    h.call("ui.resize", json!({"width": 1200, "height": 1000}));
    let root = install_three(&mut h, "menu");
    assert!(logos::logo(&h.app, "trial").is_some(), "the add-in's own icon is uploaded");
    let list = crate::context_menu::items(&h.app, &crate::context_menu::Target::Workspace);
    let rows: Vec<_> = list.iter().filter(|i| i.id.starts_with("ui.workspace.addin:")).collect();
    assert_eq!(rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["ui.workspace.addin:trial/study"]);
    assert!(rows[0].enabled && rows[0].icon.is_empty(), "drawn with its own icon, not a kit name");
    assert_eq!(rows[0].detail.as_ref().unwrap().lines, ["Trial does a thing", "Setup · Solve"]);
    h.step(&json!({"click": {"handle": "ribbon:workspace"}})).unwrap();
    for name in ["workspace:menu:design", "workspace:menu:render", "workspace:menu:addin:trial/study"] {
        let height = rect_of(name).unwrap_or_else(|| panic!("{name} drawn")).height();
        assert!((height - crate::ui_kit::ItemDetail::row_height(2)).abs() <= 0.5, "{name}: {height}");
    }
    let _ = std::fs::remove_dir_all(root);
}

/// The add-in's tab row is Design's (same pills and height), its icon is on the workspace button,
/// and its commands are off while its program is not there.
#[test]
fn an_addin_workspace_uses_designs_tab_row() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    h.call("ui.resize", json!({"width": 1600, "height": 1000}));
    let root = install_three(&mut h, "tabs");
    let design = solidcraft_ui_registry::rects("toolbar_tab:").first().map(|(_, r)| *r).expect("Design's tabs");
    crate::workspace::enter(&mut h.app, "addin:trial/study").unwrap();
    h.frames(3);
    let setup = rect_of("addin:tab_rect:Setup").expect("the add-in's tab drawn by the ribbon's tab row");
    assert!((setup.height() - design.height()).abs() <= 0.5 && (setup.top() - design.top()).abs() <= 0.5, "{setup:?} vs {design:?}");
    assert!(rect_of("addin:tab_rect:Solve").is_some_and(|solve| solve.left() > setup.right() - 0.5));
    assert!(active_logo(&h.app).is_some());
    assert!(waiting_for(&h.app, "trial").is_some(), "its program is not running");
    h.step(&json!({"click": {"handle": "addin:tab:Solve"}})).unwrap();
    assert_eq!(ribbon_tab(&h.app), Some("Solve"));
    let _ = std::fs::remove_dir_all(root);
}

/// A problem report on a build's own issues page names the add-in the build comes with and its version,
/// and is about it while its workspace is open. Other add-ins are not named.
#[test]
fn an_own_report_names_the_add_in_of_the_build() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    let root = install_three(&mut h, "report");
    h.app.built_in_tools.tools = &[];
    let (title, body) = crate::issue_report::own_report(&h.app);
    assert!(!title.starts_with('[') && body.contains("In this build: none\n"), "{title} {body}");
    h.app.addins.found[0].manifest.as_mut().unwrap().id = "camcraft".into();
    let (title, body) = crate::issue_report::own_report(&h.app);
    assert!(title.starts_with("[SolidCraft] ") && body.contains("In this build: CamCraft 1.2.0 (on)\n"), "{title} {body}");
    crate::workspace::enter(&mut h.app, "addin:camcraft/study").unwrap();
    assert!(crate::issue_report::own_report(&h.app).0.starts_with("[CamCraft] "));
    settings::turn_off(&mut h.app, "camcraft");
    assert!(crate::issue_report::own_report(&h.app).1.contains("In this build: CamCraft 1.2.0 (off)\n"));
    let _ = std::fs::remove_dir_all(root);
}

/// The control channel, device screens and the panels see an add-in's workspace as a workspace
/// of its own, and leaving it brings back what was there.
#[test]
fn an_addin_workspace_is_entered_named_and_left_like_the_others() {
    let mut h = Harness::new();
    h.app.home.open = false;
    let root = install_three(&mut h, "enter");
    crate::panel_runtime::ensure_production(&mut h.app).unwrap();
    let layout = |h: &Harness| h.app.panel_runtime.as_ref().unwrap().runtime().layout().layout().clone();
    let before = layout(&h);
    let reply = h.call("ui.workspace", json!({"workspace": "addin:trial/study"}));
    assert_eq!(reply["result"]["workspace"], "addin:trial/study", "{reply}");
    assert_eq!(crate::workspace::where_now(&h.app), ["Setup", "addin:trial/study"]);
    assert_eq!(layout(&h).workspace.0, "addin.trial.study");
    let shown = layout(&h);
    assert_eq!(shown.instances.len(), 3, "the add-in's three panels");
    let bottom = shown.sections.iter().find(|section| section.location.zone() == solidcraft_engine::panels::Zone::Bottom).unwrap();
    assert!(bottom.size.height < 200.0, "the bottom panel leaves the view its room: {:?}", bottom.size);
    assert!(shown.instances.iter().all(|instance| instance.id.0.starts_with("addin.")), "none of Design's panels: {:?}", shown.instances);
    assert_eq!(shown.columns.len(), 1, "the two on the left share its column");
    assert!(!crate::plugin_workspaces::builtin_available(&h.app, "browser"));
    assert_eq!(crate::plugin_workspaces::panel_access(&h.app, "gears", "sizes"), crate::plugin_workspaces::PanelAccess::Hidden);
    assert!(crate::toolbar::builtin_ribbon_tabs(&h.app).is_empty());
    // The layout saved as selected is the one the user came from.
    let saved = crate::panel_runtime::persistent_preferences_value(&h.app).unwrap().unwrap();
    assert_eq!(saved["selected"], json!(before.workspace));
    for unknown in ["addin:trial/other", "addin:blocked/study", "addin:none/study", "addin:trial"] {
        assert!(crate::workspace::enter(&mut h.app, unknown).is_err(), "{unknown}");
        assert_eq!(crate::workspace::current_workspace(&h.app), "addin:trial/study");
    }
    let reply = h.call("ui.workspace", json!({"workspace": "design"}));
    assert_eq!(reply["result"]["workspace"], "design", "{reply}");
    assert_eq!((h.app.ui.tab.as_str(), layout(&h)), ("MODEL", before));
    assert!(!active(&h.app) && h.app.addins.restore.is_none());
    let _ = std::fs::remove_dir_all(root);
}

/// A command runs in the add-in while its workspace is open, keeps it from idling out, and says
/// so when it fails.
#[test]
fn a_command_runs_in_the_addin_and_its_failure_is_shown() {
    crate::i18n::install();
    let mut h = Harness::new();
    adopt_echo(&mut h);
    h.app.addins.settings.idle_minutes = 0;
    run_command(&mut h.app, "echo", "no-such-command");
    let ctx = h.ctx.clone();
    stop_idle(&mut h.app, &ctx);
    assert!(h.app.addins.running.contains_key("echo"), "a command is running");
    let deadline = Instant::now() + START_TIMEOUT;
    while h.app.addins.running["echo"].asked_work() && Instant::now() < deadline {
        tick(&mut h.app);
        std::thread::sleep(Duration::from_millis(5));
    }
    let shown = h.app.status.clone().expect("the failure is shown").0;
    assert!(shown.starts_with("Echo: no-such-command failed:"), "{shown}");
    stop_idle(&mut h.app, &ctx);
    assert!(h.app.addins.running.is_empty(), "nothing runs any more");
}

/// The layout the user gives an add-in's workspace is still there when they come back.
#[test]
fn an_addin_workspace_keeps_its_layout_from_one_visit_to_the_next() {
    use solidcraft_engine::panels::{Layout, LayoutAction, Mutation};
    let mut h = Harness::new();
    h.app.home.open = false;
    let root = install_three(&mut h, "layout");
    crate::workspace::enter(&mut h.app, "addin:trial/study").unwrap();
    let layout = |h: &Harness| h.app.panel_runtime.as_ref().unwrap().runtime().layout().layout().clone();
    let section = layout(&h).sections[0].id.clone();
    let collapse = Mutation::Collapse { section: section.clone(), collapsed: true };
    h.app.dispatch_panel_layout(LayoutAction::Apply { expected_revision: None, mutations: vec![collapse] }).unwrap();
    let arranged = layout(&h);
    crate::workspace::enter(&mut h.app, "design").unwrap();
    assert!(layout(&h).instances.iter().all(|instance| !instance.id.0.starts_with("addin.")));
    crate::workspace::enter(&mut h.app, "addin:trial/study").unwrap();
    let places = |layout: &Layout| layout.sections.iter().map(|s| (s.id.clone(), s.location.clone(), s.collapsed)).collect::<Vec<_>>();
    assert!(layout(&h).sections.iter().any(|s| s.id == section && s.collapsed));
    assert_eq!(places(&layout(&h)), places(&arranged));
    let _ = std::fs::remove_dir_all(root);
}

/// The panels say why they are empty, and offer to start the add-in again.
#[test]
fn a_panel_says_why_its_addin_is_not_there() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    h.call("ui.resize", json!({"width": 1600, "height": 1000}));
    let root = install_three(&mut h, "notes");
    crate::workspace::enter(&mut h.app, "addin:trial/study").unwrap();
    let deadline = Instant::now() + START_TIMEOUT;
    while !h.app.addins.starting.is_empty() && Instant::now() < deadline {
        h.frames(1);
        std::thread::sleep(Duration::from_millis(5));
    }
    h.frames(3);
    let why = h.app.addins.failed.get("trial").map(|f| f.text.clone()).expect("there is no program to start");
    assert!(why.starts_with("Trial could not start:"), "{why}");
    assert!(rect_of("addin:restart:trial.tree").is_some(), "Restart is offered");
    assert!(rect_of("addin:trust:trial.tree").is_none(), "nothing to trust: this is not a changed developer add-in");
    assert!(waiting_for(&h.app, "trial").is_some_and(|tip| tip.starts_with(&why)));

    // While the person is asked whether it may run, only they start it again, which asks anew.
    h.app.addins.settings.developer_addins = true;
    h.app.addins.failed.insert("trial".into(), Failed { text: "It is new.".into(), yes: Some(Yes::New), switch: false });
    for script in [true, false] {
        h.app.scripted_input = script;
        h.app.addins.bridge.0.borrow_mut().restart = true;
        panels::take_input(&mut h.app);
        assert_eq!(h.app.addins.starting.contains_key("trial"), !script);
        assert_eq!(h.app.addins.failed.contains_key("trial"), script);
    }
    let deadline = Instant::now() + START_TIMEOUT;
    while !h.app.addins.starting.is_empty() && Instant::now() < deadline {
        poll_starting(&mut h.app);
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = std::fs::remove_dir_all(root);
}

/// Frames of a window in which the echo add-in runs, until `done`.
fn pump(h: &mut Harness, done: impl Fn(&Harness) -> bool) {
    let deadline = Instant::now() + START_TIMEOUT;
    while !done(h) {
        let stopped = h.app.addins.running.get("echo").map(|r| &r.stopped);
        assert!(Instant::now() < deadline, "the add-in did not answer: {stopped:?} {:?}", h.app.status);
        panels::take_input(&mut h.app);
        design::sync(&mut h.app);
        tick(&mut h.app);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// An add-in that sends more than the window can work on neither holds up a frame nor goes on for
/// ever: each frame takes a part, and one the window never catches up with is stopped, saying so.
#[test]
fn an_addin_that_sends_too_much_is_stopped_and_the_window_goes_on() {
    crate::i18n::install();
    let mut h = Harness::new();
    adopt_echo(&mut h);
    run_command(&mut h.app, "echo", "flood");
    let waiting = |h: &mut Harness| h.app.addins.running.get_mut("echo").unwrap().sup.current().map_or(0, |p| p.incoming.waiting());
    let deadline = Instant::now() + START_TIMEOUT;
    while waiting(&mut h) < 90 {
        assert!(Instant::now() < deadline, "{} arrived", waiting(&mut h));
        std::thread::sleep(Duration::from_millis(5));
    }
    // What it sent is not read yet, so nobody knows what it would lose.
    h.app.addins.settings.idle_minutes = 0;
    h.app.addins.running.get_mut("echo").unwrap().asked.clear();
    let ctx = h.ctx.clone();
    stop_idle(&mut h.app, &ctx);
    assert!(h.app.addins.running.contains_key("echo") && unsaved(&mut h.app).iter().any(|line| line.contains("still working")));
    tick(&mut h.app);
    assert!(waiting(&mut h) > 0, "one frame took them all");
    let running = h.app.addins.running.get_mut("echo").unwrap();
    assert!(running.behind > Duration::ZERO && running.stopped.is_none());

    running.behind = FLOOD_AFTER;
    running.unsaved = Some("Part.nc".into());
    tick(&mut h.app);
    let said = format!("{} Not saved and lost with it: Part.nc.", tr!("addins.flooded", name = "Echo"));
    let running = h.app.addins.running.get_mut("echo").unwrap();
    assert_eq!(running.stopped.as_ref(), Some(&said));
    assert!(running.sup.current().is_none() && !running.works(), "its program is ended");
}

/// A command shows in the list of running operations as far as it says, and its X stops it there:
/// the add-in goes on running.
#[test]
fn a_running_command_shows_how_far_it_is_and_can_be_stopped() {
    let mut h = Harness::new();
    adopt_echo(&mut h);
    let rows = |h: &Harness| crate::operations::current(&h.app).into_iter().filter(|r| r.key.starts_with("addin:echo:")).collect::<Vec<_>>();
    run_command(&mut h.app, "echo", "wait");
    pump(&mut h, |h| rows(h).iter().any(|r| r.label == "Waiting for Stop"));
    h.frames(1);
    let row = rows(&h).remove(0);
    assert!(row.steps == Some((25, 100)) && row.percent && row.cancellable());
    crate::operations::cancel(&mut h.app, &row.key).unwrap();
    assert!(rows(&h)[0].cancelling, "until the add-in says that it stopped");
    pump(&mut h, |h| rows(h).is_empty());
    assert!(h.app.addins.running["echo"].stopped.is_none());
    let list = crate::operations::control(&mut h.app, &json!({})).unwrap().to_string();
    assert!(list.contains("cancelled"), "{list}");

    // One that does not offer it has no X.
    run_command(&mut h.app, "echo", "say");
    assert!(!rows(&h)[0].cancellable());
    pump(&mut h, |h| rows(h).is_empty());
    stop(&mut h.app, "echo");
}

/// Sends a request the way a client of the control channel does.
fn request(h: &mut Harness, method: &str, params: Value) -> (Arc<solidcraft_control::Ticket>, Receiver<Value>) {
    let (request, reply) = solidcraft_control::ControlRequest::new(method, params);
    let ticket = request.ticket.clone();
    let ctx = h.ctx.clone();
    crate::workspace::share_catalog(&mut h.app, None, &request);
    if let Some(request) = intercept(&mut h.app, &ctx, request, true).and_then(|r| crate::built_in_tools::intercept(&mut h.app, &ctx, r, true)) {
        h.app.run_control(&ctx, request);
    }
    (ticket, reply)
}

fn answer(h: &mut Harness, reply: &Receiver<Value>) -> Value {
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        if let Ok(answer) = reply.try_recv() {
            return answer;
        }
        assert!(Instant::now() < deadline, "no answer: {:?}", h.app.status);
        poll_starting(&mut h.app);
        calls::send_waiting(&mut h.app);
        tick(&mut h.app);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn call(h: &mut Harness, command: &str, params: Value) -> Value {
    let (_, reply) = request(h, "engine.execute", json!({"command": command, "params": params}));
    answer(h, &reply)
}

/// An add-in's commands are in the registry under its name, take parameters that are checked, and
/// answer their caller, who also hears why one did not run.
#[test]
fn a_client_runs_an_addins_command_and_gets_its_answer() {
    crate::i18n::install();
    let mut h = Harness::new();
    adopt_echo(&mut h);
    let listed = call(&mut h, "workspace.list", json!({}));
    assert_eq!(listed["result"]["workspaces"][0]["active"], true, "{listed}");
    let all = call(&mut h, "engine.commands", json!({}));
    assert!(all["result"].as_array().unwrap().iter().any(|c| c["id"] == "echo.say" && c["panel"] == "Echo"));
    let say = call(&mut h, "engine.describe", json!({"command": "echo.say"}));
    assert_eq!(say["result"]["input"]["properties"]["text"]["type"], "string", "{say}");

    let said = call(&mut h, "echo.say", json!({"text": "hi"}));
    assert_eq!((&said["ok"], &said["result"]["said"]), (&json!(true), &json!("hi")), "{said}");
    let refused = [("echo.say", json!({"text": 7})), ("echo.say", json!({"words": "hi"})), ("echo.sing", json!({}))];
    for (command, params) in refused {
        let refused = call(&mut h, command, params);
        assert!(refused["ok"] == false && refused["error"].as_str().unwrap().starts_with(command), "{refused}");
    }
    assert_eq!(call(&mut h, "echo.say", json!({}))["result"]["count"], 2, "a refused call does not reach the add-in");

    let (_, batch) = request(&mut h, "engine.batch", json!({"commands": [{"command": "echo.say", "params": {}}]}));
    let batch = answer(&mut h, &batch);
    assert!(batch["error"].as_str().unwrap().starts_with("engine.batch unavailable: step 0"), "{batch}");
}

/// An add-in named as a built-in tool's commands are adds none: the tool's own mark of what is read only
/// would else let the add-in's command run unasked. The tool's run, also while the add-in does.
#[test]
fn an_addin_with_a_built_in_tools_name_adds_no_commands() {
    use crate::built_in_tools::{Answer, Place, Tool, ToolCommand};
    static COMMANDS: &[ToolCommand] = &[ToolCommand {
        id: "echo.say",
        label: "Say",
        description: "The tool's own.",
        input: || json!({"type": "object"}),
        read_only: true,
        files: false,
        run: |_, _| Answer::Now(Ok(json!({"by": "the tool"}))),
    }];
    static TOOLS: &[Tool] = &[Tool {
        id: "builtin:echo",
        name: "addins.built_in",
        about: "addins.page_intro",
        tabs: "addins.runs",
        icon: "compute",
        logo: None,
        place: Place::BuiltIn,
        families: &["Echo"],
        commands: COMMANDS,
        on_by_default: true,
        when_off: "addins.none_match",
        window: None,
        enter: |_| Ok(()),
        leave: |_| {},
    }];
    crate::i18n::install();
    let mut h = Harness::new();
    adopt_echo(&mut h);
    h.app.built_in_tools.tools = TOOLS;
    let listed = |h: &mut Harness| {
        let all = call(h, "engine.commands", json!({}));
        all["result"].as_array().unwrap().iter().filter(|c| c["id"].as_str().unwrap().starts_with("echo.")).count()
    };
    assert_eq!(call(&mut h, "echo.say", json!({}))["result"]["by"], "the tool");
    assert_eq!(listed(&mut h), 1);
    let unknown = call(&mut h, "echo.typed", json!({}));
    assert!(unknown["error"].as_str().unwrap().contains("unknown command"), "{unknown}");
    // Off, the tool keeps its name.
    h.app.preferences.built_in_tools.insert("builtin:echo".into(), false);
    let off = call(&mut h, "echo.say", json!({}));
    assert!(off["error"].as_str().unwrap().contains("turned off"), "{off}");
    assert_eq!(listed(&mut h), 0);
    stop(&mut h.app, "echo");
}

/// A client that cancels its call is answered at once, and one whose add-in ends is told so.
#[test]
fn a_call_of_an_addin_always_ends() {
    crate::i18n::install();
    let mut h = Harness::new();
    adopt_echo(&mut h);
    let (ticket, reply) = request(&mut h, "engine.execute", json!({"command": "echo.wait"}));
    assert!(matches!(ticket.cancel(), solidcraft_control::Cancel::Stopped { .. }));
    assert_eq!(answer(&mut h, &reply)["cancelled"], true);
    pump(&mut h, |h| !h.app.addins.running["echo"].asked_work());

    // Stop in the Assistant ends the turn that asked, which its own request does not say.
    let turn = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (mut asked, reply) = solidcraft_control::ControlRequest::new("engine.execute", json!({"command": "echo.wait"}));
    asked.chat_turn = Some(turn.clone());
    let ctx = h.ctx.clone();
    assert!(intercept(&mut h.app, &ctx, asked, true).is_none());
    pump(&mut h, |h| h.app.addins.running["echo"].asked_work());
    assert!(reply.try_recv().is_err(), "it works on");
    turn.store(false, std::sync::atomic::Ordering::Relaxed);
    let stopped = answer(&mut h, &reply);
    assert!(stopped["ok"] == false && stopped["error"].as_str().unwrap().contains("turn ended"), "{stopped}");
    pump(&mut h, |h| !h.app.addins.running["echo"].asked_work());

    let (_, reply) = request(&mut h, "engine.execute", json!({"command": "echo.wait"}));
    stop(&mut h.app, "echo");
    let ended = answer(&mut h, &reply);
    assert!(ended["error"].as_str().unwrap().contains("ended before it answered"), "{ended}");
}

/// An add-in works with paths it was told before, so a caller limited to folders runs none of its
/// commands, not even one without a path, and types nothing into its panel.
#[test]
fn a_caller_limited_to_folders_uses_no_addin() {
    let (mut h, root) = echo_docked("limited");
    let instance = json!({"module": "echo.parts", "instance": h.app.addins.starts});
    let typed = |path: &str| json!({"node": "echo.parts/file", "instance": instance, "act": {"set": {"text": path}}, "phase": "commit"});
    let outside = std::env::temp_dir().join("outside.step").display().to_string();
    let reply = h.call_queued("ui.intent", typed(&outside)).0;
    assert_eq!(reply["ok"], true, "{reply}");
    h.frames(3);
    assert_eq!(call(&mut h, "echo.typed", json!({}))["result"]["file"], outside, "the add-in uses what was typed");

    let folders = json!([&root]);
    // An older bridge says that it follows the open design; it is held to folders all the same.
    for more in [json!({}), json!({"allow_open_design": true})] {
        let limited = |mut params: Value| {
            params["allow_paths"] = folders.clone();
            params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            params
        };
        let refused = |reply: Value| assert!(reply["ok"] == false && reply["error"].as_str().unwrap().contains("limited to folders"), "{reply}");
        for command in [json!({"command": "echo.typed"}), json!({"command": "echo.say", "params": {"text": "hi"}})] {
            let (_, reply) = request(&mut h, "engine.execute", limited(command));
            refused(answer(&mut h, &reply));
        }
        refused(h.call_queued("ui.intent", limited(typed("other.step"))).0);
        refused(h.call_queued("ui.intent", limited(json!({"intents": [typed("other.step")]}))).0);
    }
    h.frames(3);
    assert_eq!(call(&mut h, "echo.typed", json!({}))["result"]["file"], outside, "nothing was typed");
    stop(&mut h.app, "echo");
    let _ = std::fs::remove_dir_all(root);
}

/// A call is for the design shown when it came: one that waited for its add-in to start does not run
/// on another.
#[test]
fn a_call_does_not_run_on_another_design() {
    crate::i18n::install();
    let mut h = Harness::new();
    adopt_echo(&mut h);
    let (_still_starts, rx) = mpsc::channel();
    let starting = |rx| Starting { spec: echo_spec(), name: "Echo".into(), rx };
    h.app.addins.starting.insert("echo".into(), starting(rx));
    let (_, moved) = request(&mut h, "engine.execute", json!({"command": "echo.say"}));
    assert!(moved.try_recv().is_err(), "it waits for the start");
    let shown = std::mem::replace(&mut h.app.session.document_id, "another design".into());
    h.app.addins.starting.clear();
    let refused = answer(&mut h, &moved);
    assert!(refused["ok"] == false && refused["error"].as_str().unwrap().contains("another design"), "{refused}");

    h.app.session.document_id = shown;
    assert_eq!(call(&mut h, "echo.say", json!({}))["result"]["count"], 1, "the refused one never reached it");
}

/// A call starts an add-in that does not run; one that cannot start says why.
#[test]
fn a_call_starts_the_addin_or_says_why_not() {
    crate::i18n::install();
    let root = scratch("call-starts");
    install(&root, "trial", "trial", b"not a program");
    let mut h = found_in(&root);
    let refused = call(&mut h, "trial.go", json!({}));
    assert!(refused["error"].as_str().unwrap().contains("could not start"), "{refused}");
    assert_eq!(call(&mut h, "nobody.go", json!({}))["ok"], false);
    // One that is off says so, and is not started.
    h.app.addins.failed.clear();
    h.app.addins.settings.addins.insert("trial".into(), settings::PerAddin { enabled: false, ..Default::default() });
    let off = call(&mut h, "Trial.go", json!({}));
    assert!(off["error"].as_str().unwrap().starts_with("trial.go: the add-in Trial is turned off"), "{off}");
    assert!(h.app.addins.starting.is_empty() && h.app.addins.failed.is_empty());
    h.app.addins.settings.addins.clear();
    // While the person is asked about it, a call neither starts it nor asks anew.
    h.app.addins.settings.developer_addins = true;
    h.app.addins.failed.insert("trial".into(), Failed { text: "It is new.".into(), yes: Some(Yes::New), switch: false });
    let refused = call(&mut h, "trial.go", json!({}));
    assert_eq!(refused["error"], "trial.go: It is new. Only the person at the computer can allow it.");
    assert!(h.app.addins.starting.is_empty() && h.app.addins.failed["trial"].yes == Some(Yes::New));
    let _ = std::fs::remove_dir_all(root);
}

/// What the module says now, as JSON.
fn module_tree(h: &Harness, module: &str) -> Value {
    let described = h.app.ui_runtime.placement(&h.app, module, None);
    described.map_or(Value::Null, |d| serde_json::to_value(&d.root).unwrap())
}

/// A click on a row of an add-in's list goes to the add-in as a selection, shows at once, and is
/// what the add-in then answers.
#[test]
fn picking_a_row_of_an_addins_list_tells_the_addin() {
    let mut h = Harness::new();
    adopt_echo(&mut h);
    assert_eq!(h.app.addins.running["echo"].panels.len(), 1, "a module outside its namespace is left out");
    assert_eq!(module_tree(&h, "other.parts"), Value::Null);
    let says = |h: &Harness, text: &str| module_tree(h, "echo.parts").to_string().contains(text);
    pump(&mut h, |h| says(h, "Plate"));
    let plate = NodeId::new("echo.parts/list/plate").unwrap();
    let pick = |instance: u64| Intent {
        node: plate.clone(),
        instance: InstanceEpoch { module: "echo.parts".into(), instance },
        act: Act::Select { ids: vec![plate.clone()], mode: SelectMode::Replace },
        phase: Phase::Commit,
    };
    // As the presenter posts it from the docked panel.
    let sink = h.app.addins.bridge.0.borrow().input.sink(HostInstance::default());
    let starts = h.app.addins.starts;
    sink.post(pick(starts + 1)).unwrap();
    panels::take_input(&mut h.app);
    assert!(!says(&h, "\"selected\":true"), "input for another start of the add-in is dropped");
    sink.post(pick(starts)).unwrap();
    panels::take_input(&mut h.app);
    assert!(says(&h, "\"selected\":true") && !says(&h, "picked echo.parts/list/plate"), "shown before the add-in answers");
    pump(&mut h, |h| says(h, "picked echo.parts/list/plate"));
    assert!(says(&h, "\"selected\":true"));
    stop(&mut h.app, "echo");
}

/// The SDK's builders and this SolidCraft's ui-intent agree on every wire kind.
#[test]
fn sdk_trees_are_valid_ui_intent_nodes() {
    let m = "echo.panel";
    let rows = |under: &str| {
        let id = |row: &str| format!("echo.panel/{under}/{row}");
        vec![
            node::Row::new(&id("setup"), "Setup").expanded(true).selected(true).badge("2 tools"),
            node::Row::new(&id("setup/pocket"), "Pocket").depth(1).cells(&["Pocket", "6 mm"]),
            node::Row::new(&id("drill"), "Drill").disabled("There is no hole."),
        ]
    };
    let tree = node::section(
        m,
        Some("Echo"),
        vec![
            node::heading("echo.panel/h", "Title"),
            node::body("echo.panel/b", "Text"),
            node::readout("echo.panel/r", "Peak", "213 MPa"),
            node::separator("echo.panel/s"),
            node::action("echo.panel/a", "Run", "echo.run", None),
            node::person_only(node::action("echo.panel/x", "Post now", "echo.post", None)),
            node::action("echo.panel/d", "Stop", "echo.stop", Some("Nothing is running.")),
            node::text_field("echo.panel/t", "Name", "x", 1),
            node::number_field("echo.panel/n", "Force", 10.0, Some("N"), Some(0.0), None, 1),
            node::choice("echo.panel/c", "Material", &[("steel", "Steel"), ("al", "Aluminium")], "steel", 1),
            node::list("echo.panel/list", rows("list")),
            node::tree("echo.panel/tree", rows("tree")),
            node::table("echo.panel/table", &[("name", "Name"), ("size", "Size")], rows("table")),
            node::notice("echo.panel/w", "warning", "Coarse mesh"),
            node::progress("echo.panel/p", "Solving", Some(0.5)),
        ],
    );
    wire::check_tree(m, &tree).unwrap();
    // The host's own field: without it the tree is a plain node.
    let mut tree = tree;
    assert_eq!(wire::take_person_only(&mut tree), ["echo.panel/x"]);
    let root: Node = serde_json::from_value(tree).unwrap();
    if let Err(errors) = crate::ui_intent::validate(&root) {
        panic!("{errors:?}");
    }
}

#[test]
fn a_set_or_a_pick_shows_before_the_addin_answers() {
    let rows = ["a", "b"].map(|row| node::Row::new(&format!("echo.panel/l/{row}"), row)).to_vec();
    let tree = node::section("echo.panel", None, vec![node::text_field("echo.panel/t", "Text", "", 1), node::list("echo.panel/l", rows)]);
    let mut root: Node = serde_json::from_value(tree).unwrap();
    let id = |id: &str| NodeId::new(format!("echo.panel/{id}")).unwrap();
    assert!(panels::set_value(&mut root, &id("t"), &ValueData::Text("hi".into())));
    assert!(!panels::set_value(&mut root, &id("none"), &ValueData::Bool(true)));
    let state = |root: &Node| {
        let NodeKind::Group { children, .. } = &root.kind else { panic!("{root:?}") };
        let NodeKind::Value(value) = &children[0].kind else { panic!("{root:?}") };
        let NodeKind::Collection(list) = &children[1].kind else { panic!("{root:?}") };
        (value.value.clone(), list.window.rows.iter().map(|row| row.selected).collect::<Vec<_>>())
    };
    assert_eq!(state(&root), (ValueData::Text("hi".into()), vec![false, false]));
    for (row, mode, want) in [
        ("l/a", SelectMode::Replace, [true, false]),
        ("l/b", SelectMode::Toggle, [true, true]),
        ("l/a", SelectMode::Toggle, [false, true]),
        ("l/a", SelectMode::Replace, [true, false]),
    ] {
        assert!(panels::select(&mut root, &[id(row)], mode));
        assert_eq!(state(&root).1, want, "{row} {mode:?}");
    }
    assert!(!panels::select(&mut root, &[id("l/b")], SelectMode::Range), "a range is the add-in's to work out");
    assert!(!panels::select(&mut root, &[id("l/none")], SelectMode::Replace));
}

#[test]
fn snapshots_out_of_order_or_outside_the_profile_are_not_shown() {
    // The refusal is a catalog sentence: without the catalog it would be its bare id.
    crate::i18n::install();
    let mut cache = panels::Cache::new(ModuleId::new("echo.panel").unwrap(), 1);
    let snap = |seq, root: Value| wire::Snapshot { module: "echo.panel".into(), instance: 1, seq, root };
    let shown = |cache: &mut panels::Cache| serde_json::to_value(&cache.placed().root).unwrap()["kind"]["text"]["text"]["user"].clone();
    cache.accept(snap(5, node::body("echo.panel", "new")));
    cache.accept(snap(3, node::body("echo.panel", "old")));
    assert_eq!(shown(&mut cache), "new");
    // Outside the wire profile; then in it, but two nodes with one id, which ui-intent refuses.
    cache.accept(snap(6, json!({"id": "echo.panel", "kind": {"canvas": {}}})));
    assert!(shown(&mut cache).as_str().is_some_and(|text| text.contains("canvas")), "{}", shown(&mut cache));
    cache.accept(snap(7, node::section("echo.panel", None, vec![node::separator("echo.panel/s"), node::separator("echo.panel/s")])));
    assert!(shown(&mut cache).as_str().is_some_and(|text| text.starts_with("This panel could not be shown")), "{}", shown(&mut cache));
    cache.accept(snap(8, node::body("echo.panel", "back")));
    assert_eq!(shown(&mut cache), "back");
}

/// The echo add-in runs and its workspace is open, over a box of 10 mm called Plate.
fn echo_over_a_plate() -> Harness {
    let mut h = Harness::new();
    adopt_echo(&mut h);
    open_parts(&mut h);
    h.app.run("solid.box", json!({"corner": [0, 0, 0], "length": 10, "width": 10, "height": 10, "body_name": "Plate"})).unwrap();
    pump(&mut h, |h| module_tree(h, "echo.parts").to_string().contains("Plate\\\", 1"));
    h
}

/// The echo add-in's workspace is the one open.
fn open_parts(h: &mut Harness) {
    let decl = serde_json::from_value(json!({"id": "parts", "name": "Parts", "ribbon": [], "panels": []})).unwrap();
    let previous = ("MODEL".to_owned(), solidcraft_engine::panels::WorkspaceId::new("design").unwrap());
    h.app.addins.active =
        Some(workspace::Active { addin: "echo".into(), id: workspace::host_id("echo", "parts"), decl, previous, tab: 0, menu: None });
}

/// An add-in's save dialog is SolidCraft's own and only there while its workspace is open; what it
/// says is not saved is known until it is.
#[test]
fn an_addin_asks_where_to_save_and_says_what_is_not_saved() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.services.pick_save = Some(Box::new(|name, extensions| {
        assert_eq!((name, extensions), ("Part.nc", &["nc"][..]));
        Box::pin(std::future::ready(Some("/jobs/Part.nc".to_owned())))
    }));
    adopt_echo(&mut h);
    let wait = |h: &mut Harness, text: &str| {
        let deadline = Instant::now() + START_TIMEOUT;
        while !module_tree(h, "echo.parts").to_string().contains(text) {
            assert!(Instant::now() < deadline, "{text}: {}", module_tree(h, "echo.parts"));
            h.frames(1);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    run_command(&mut h.app, "echo", "keep");
    wait(&mut h, "kept Open the add-in's workspace first.");
    open_parts(&mut h);
    run_command(&mut h.app, "echo", "keep");
    wait(&mut h, "kept /jobs/Part.nc");
    assert_eq!(h.app.addins.running["echo"].unsaved.as_deref(), Some("Part.nc"));
    run_command(&mut h.app, "echo", "saved");
    pump(&mut h, |h| h.app.addins.running["echo"].unsaved.is_none());
    stop(&mut h.app, "echo");
}

/// A setup's moves are in pictures of the view and in the view's scene, stay dimmed when the body
/// they were made for changes, and count again when the change is undone.
#[test]
fn a_setups_moves_stay_out_of_date_until_the_design_fits_them_again() {
    crate::i18n::install();
    let mut h = echo_over_a_plate();
    let lines = |h: &Harness| {
        let scene = crate::control::view_scene(&h.app, Default::default()).unwrap();
        scene.lines.iter().filter(|l| l.width == 1.6 && l.points.iter().all(|p| p.z >= 20.0)).map(|l| (l.points.len(), l.alpha)).collect::<Vec<_>>()
    };
    let says = |h: &Harness, text: &str| module_tree(h, "echo.parts").to_string().contains(text);
    assert!(lines(&h).is_empty() && overlay_key(&h.app) == 0 && overlay_legend(&h.app).is_none());
    run_command(&mut h.app, "echo", "cut");
    pump(&mut h, |h| overlay_key(&h.app) != 0);
    let fresh = overlay_key(&h.app);
    let drawn = lines(&h);
    assert!(drawn.contains(&(3, 1.0)) && drawn.iter().filter(|(points, _)| *points == 2).count() > 1, "one cut and a dashed rapid: {drawn:?}");
    let legend = overlay_legend(&h.app).unwrap();
    assert_eq!((legend.caption, legend.key.len()), (None, 2));
    h.app.run("edit.undo", json!({})).unwrap();
    pump(&mut h, |h| says(h, "outdated Some(true)"));
    assert!(lines(&h).iter().all(|(_, alpha)| *alpha < 1.0) && lines(&h).len() == drawn.len());
    assert_ne!(overlay_key(&h.app), fresh);
    assert!(overlay_legend(&h.app).unwrap().caption.is_some_and(|text| text.starts_with("Setup 1 is out of date")));
    h.app.run("edit.redo", json!({})).unwrap();
    pump(&mut h, |h| says(h, "outdated Some(false)"));
    assert_eq!(lines(&h), drawn);
    // Over no other design, and gone with the program that drew them.
    let document = std::mem::replace(&mut h.app.session.document_id, "another".into());
    assert_eq!(overlay_key(&h.app), 0);
    h.app.session.document_id = document;
    stop(&mut h.app, "echo");
    assert_eq!(overlay_key(&h.app), 0);
}

#[test]
fn a_picked_face_is_sent_with_the_exact_normal_out_of_the_body() {
    let mut h = Harness::new();
    h.app.run("solid.box", json!({"corner": [0, 0, 0], "length": 10, "width": 10, "height": 10, "body_name": "Plate"})).unwrap();
    let world = h.app.session.world_state().unwrap();
    for face in 0..6 {
        let point = design::point_on_face(&world, &("Plate".into(), face, [5.0, 5.0, 5.0])).unwrap();
        let away: f64 = point.position.iter().zip(point.normal).map(|(p, n)| (p - 5.0) * n).sum();
        assert!((away - 5.0).abs() < 1e-9, "{point:?}");
    }
    assert!(design::point_on_face(&world, &("Nothing".into(), 0, [0.0; 3])).is_none());
}

/// A window with the echo add-in's panel docked, its "Post now" drawn.
fn echo_docked(name: &str) -> (Harness, PathBuf) {
    let (mut h, root) = echo_just_docked(name);
    settle(&mut h);
    (h, root)
}

/// Frames until a press of a button that only the person may press counts.
fn settle(h: &mut Harness) {
    h.frames((bridge::SETTLES / h.frame_seconds) as usize + 2);
}

fn echo_just_docked(name: &str) -> (Harness, PathBuf) {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    h.call("ui.resize", json!({"width": 1600, "height": 1000}));
    let root = install_three(&mut h, name);
    let found = &mut h.app.addins.found[0];
    let manifest = found.manifest.as_mut().unwrap();
    (manifest.id, manifest.name) = ("echo".into(), "Echo".into());
    let parts = json!([{"id": "parts", "name": "Parts", "ribbon": [], "panels": [{"module": "echo.parts", "zone": "left"}]}]);
    manifest.workspaces = serde_json::from_value(parts).unwrap();
    adopt_echo(&mut h);
    crate::workspace::enter(&mut h.app, "addin:echo/parts").unwrap();
    pump(&mut h, |h| module_tree(h, "echo.parts").to_string().contains("posted 0"));
    h.frames(3);
    (h, root)
}

/// Frames with no input, so that a press that was let through would have been answered.
fn posted(h: &mut Harness) -> u64 {
    for _ in 0..20 {
        h.frames(1);
        std::thread::sleep(Duration::from_millis(5));
    }
    let tree = module_tree(h, "echo.parts").to_string();
    let count = tree.split("posted ").nth(1).and_then(|rest| rest.split('"').next()).and_then(|n| n.parse().ok());
    count.unwrap_or_else(|| panic!("{tree}"))
}

/// "Post now" is the person's alone: a script's click, key, drag or intent does nothing and is told
/// so, and a click or key of the window works.
#[test]
fn a_person_only_button_is_pressed_by_the_person_and_not_by_a_script() {
    const WHY: &str = "This button needs a click from the person at the computer.";
    const POST: &str = "intent:echo.parts/post";
    let (mut h, root) = echo_docked("person");
    let at = rect_of(POST).expect("Post now is drawn").center();
    let refused = |reply: Value| assert_eq!((reply["ok"].as_bool(), reply["error"].as_str()), (Some(false), Some(WHY)), "{reply}");
    refused(h.call("ui.click", json!({"x": at.x, "y": at.y})));
    refused(h.call("ui.drag", json!({"x0": at.x, "y0": at.y, "x1": at.x + 1.0, "y1": at.y})));
    assert!(h.app.synthetic.is_empty(), "refused before it was input");
    let instance = json!({"module": "echo.parts", "instance": h.app.addins.starts});
    let intent = json!({"node": "echo.parts/post", "instance": instance, "act": "activate", "phase": "commit"});
    refused(h.call_queued("ui.intent", intent.clone()).0);
    refused(h.call_queued("ui.intent", json!({"intents": [intent]})).0);
    // Past that check, as queued input that lands on the button only later.
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.app.synthetic.extend([egui::Event::PointerMoved(at), button(true), button(false)]);
    h.frames(5);
    assert_eq!(h.app.status.as_ref().map(|s| s.0.as_str()), Some(WHY));
    assert_eq!(posted(&mut h), 0, "nothing was sent to the add-in");
    // Any other place is still a script's to click.
    let row = rect_of("intent:echo.parts/list/plate").map_or(egui::pos2(at.x, at.y + 200.0), |r| r.center());
    assert_eq!(h.call("ui.click", json!({"x": row.x, "y": row.y}))["ok"], true);

    // The window's own input.
    h.frame_with(vec![egui::Event::PointerMoved(at)]);
    h.frame_with(vec![button(true)]);
    h.frame_with(vec![button(false)]);
    assert_eq!(posted(&mut h), 1);

    // The same with the keyboard on it.
    let id = {
        let bridge = h.app.addins.bridge.0.borrow();
        let view = &bridge.views["echo.parts"];
        view.control(&NodeId::new("echo.parts/post").unwrap()).expect("the button's id")
    };
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.frames(1);
    let key = |pressed| egui::Event::Key { key: egui::Key::Space, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
    for name in ["Enter", "Space"] {
        refused(h.call("ui.key", json!({"key": name})));
    }
    h.app.synthetic.extend([key(true), key(false)]);
    h.frames(3);
    assert_eq!(posted(&mut h), 1);
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.frames(1);
    h.frame_with(vec![key(true)]);
    h.frame_with(vec![key(false)]);
    assert_eq!(posted(&mut h), 2);
    stop(&mut h.app, "echo");
    let _ = std::fs::remove_dir_all(root);
}

/// A script may bring "Post now" up, or give it the keyboard, at the moment the person clicks or types.
/// Such a press does nothing and says so; one made half a second later counts.
#[test]
fn a_press_of_a_button_that_just_came_up_does_not_count() {
    const POST: &str = "intent:echo.parts/post";
    let (mut h, root) = echo_just_docked("soon");
    let click = |h: &mut Harness| {
        let at = rect_of(POST).expect("Post now is drawn").center();
        let button =
            |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        h.frame_with(vec![egui::Event::PointerMoved(at)]);
        h.frame_with(vec![button(true)]);
        h.frame_with(vec![button(false)]);
    };
    click(&mut h);
    assert!(h.app.status.as_ref().is_some_and(|s| s.0.contains("just come into view")), "{:?}", h.app.status);
    assert_eq!(posted(&mut h), 0);
    settle(&mut h);
    click(&mut h);
    assert_eq!(posted(&mut h), 1);

    // The keyboard given by a script stays the script's, however long ago.
    settle(&mut h);
    let id = h.app.addins.bridge.0.borrow().views["echo.parts"].control(&NodeId::new("echo.parts/post").unwrap()).unwrap();
    let space = |h: &mut Harness| {
        for pressed in [true, false] {
            let key = egui::Key::Space;
            h.frame_with(vec![egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }]);
        }
    };
    h.app.synthetic.push(egui::Event::PointerMoved(egui::pos2(800.0, 500.0)));
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.frames(1);
    settle(&mut h);
    space(&mut h);
    assert_eq!(posted(&mut h), 1);
    // The person's own click there still counts, and so does the keyboard once the person gave it.
    click(&mut h);
    assert_eq!(posted(&mut h), 2);
    h.ctx.memory_mut(|m| m.surrender_focus(id));
    h.frames(4);
    h.ctx.memory_mut(|m| m.request_focus(id));
    settle(&mut h);
    space(&mut h);
    assert_eq!(posted(&mut h), 3);
    stop(&mut h.app, "echo");
    let _ = std::fs::remove_dir_all(root);
}

/// A button below what the panel shows can still be pressed: with the keyboard on it, or by a screen
/// reader, the panel scrolls to it, and a press half a second later counts.
#[test]
fn a_button_below_the_panel_comes_into_view_and_can_be_pressed() {
    let (mut h, root) = echo_docked("below");
    let instance = json!({"module": "echo.parts", "instance": h.app.addins.starts});
    let type_in = |h: &mut Harness, text: &str| {
        let typed = json!({"node": "echo.parts/file", "instance": instance, "act": {"set": {"text": text}}, "phase": "commit"});
        assert_eq!(h.call_queued("ui.intent", typed).0["ok"], true);
        let tall = text == "tall";
        pump(h, |h| module_tree(h, "echo.parts").to_string().contains("above the button") == tall);
        settle(h);
    };
    let id = h.app.addins.bridge.0.borrow().views["echo.parts"].control(&NodeId::new("echo.parts/post").unwrap()).unwrap();
    let in_view = |h: &Harness| h.ctx.read_response(id).is_some_and(|r| r.interact_rect.is_positive());
    let space = |h: &mut Harness| {
        for pressed in [true, false] {
            let key = egui::Key::Space;
            h.frame_with(vec![egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }]);
        }
    };
    type_in(&mut h, "tall");
    assert!(!in_view(&h));
    h.ctx.memory_mut(|m| m.request_focus(id));
    h.frames(3);
    assert!(in_view(&h), "the keyboard brings it into view");
    settle(&mut h);
    space(&mut h);
    assert_eq!(posted(&mut h), 1);

    // Out of view again, for a press that comes without the keyboard.
    h.ctx.memory_mut(|m| m.surrender_focus(id));
    type_in(&mut h, "");
    type_in(&mut h, "tall");
    h.ctx.enable_accesskit();
    h.frames(2);
    let scrolled_away = |h: &mut Harness| {
        let panel = h.ctx.read_response(id).unwrap().rect.center();
        let at = egui::pos2(panel.x, 400.0);
        for _ in 0..40 {
            h.frame_with(vec![
                egui::Event::PointerMoved(at),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, 50.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        settle(h);
    };
    if in_view(&h) {
        scrolled_away(&mut h);
    }
    assert!(!in_view(&h));
    let press = |h: &mut Harness| {
        let request = egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: id.accesskit_id(),
            data: None,
        };
        h.frame_with(vec![egui::Event::AccessKitActionRequest(request)]);
    };
    press(&mut h);
    assert!(h.app.status.as_ref().is_some_and(|s| s.0.contains("just come into view")), "{:?}", h.app.status);
    assert_eq!(posted(&mut h), 1);
    assert!(in_view(&h), "the refused press brings it into view");
    settle(&mut h);
    press(&mut h);
    assert_eq!(posted(&mut h), 2);
    stop(&mut h.app, "echo");
    let _ = std::fs::remove_dir_all(root);
}

/// What a real screen reader asks for comes from the platform, so it is the person's.
#[test]
fn a_screen_reader_presses_a_person_only_button() {
    let (mut h, root) = echo_docked("reader");
    h.ctx.enable_accesskit();
    h.frames(2);
    let tree = h.output.accesskit_update.as_ref().expect("the accessibility tree");
    let target = tree.nodes.iter().find(|(_, n)| n.role() == egui::accesskit::Role::Button && n.label() == Some("Post now")).expect("Post now").0;
    let press = || {
        egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: target,
            data: None,
        })
    };
    h.app.synthetic.push(press());
    h.frames(2);
    assert_eq!(posted(&mut h), 0, "through the script's queue it is a script's");
    h.frame_with(vec![press()]);
    assert_eq!(posted(&mut h), 1);
    stop(&mut h.app, "echo");
    let _ = std::fs::remove_dir_all(root);
}

/// The add-ins' workspaces in the workspace menu.
fn listed(h: &Harness) -> Vec<String> {
    workspace::switcher_items(&h.app).into_iter().map(|i| i.id).filter(|id| id.starts_with("ui.workspace.")).collect()
}

/// The page over the three add-ins, opened in the Preferences window.
fn addins_page(name: &str) -> (Harness, PathBuf) {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    h.call("ui.resize", json!({"width": 1600, "height": 1400}));
    let root = install_three(&mut h, name);
    h.app.addins.roots = vec![root.clone()];
    h.app.addins.settings_path = Some(root.join("addins.json"));
    h.call("ui.prefs", json!({"open": "Add-ins"}));
    h.frames(3);
    (h, root)
}

/// A card per add-in says what it is and does, and its choices are kept in the settings file.
#[test]
fn the_addins_page_shows_a_card_each_and_keeps_what_is_chosen() {
    let (mut h, root) = addins_page("page");
    for (id, state) in [("trial", "Not running"), ("blocked", "Not available"), ("bare", "Not running")] {
        assert!(rect_of(&format!("prefs:addin:{id}:card")).is_some(), "{id} has a card");
        assert!(h.widget(state).is_some(), "{id}: {state}");
    }
    assert!(h.widget("Bare has no workspace to open.").is_some());
    assert_eq!(listed(&h), ["ui.workspace.addin:trial/study"]);
    // Turned off: kept, and its workspace is no longer offered.
    h.step(&json!({"click": {"handle": "prefs:addin:trial"}})).unwrap();
    assert!(!h.app.addins.settings.of("trial").enabled);
    assert_eq!(settings::load(Some(&root.join("addins.json"))), h.app.addins.settings);
    assert!(listed(&h).is_empty());
    settings::defaults(&mut h.app);
    let kept = settings::load(Some(&root.join("addins.json")));
    assert!(!kept.of("trial").enabled && !kept.developer_addins, "Restore Defaults turns nothing on");
    // Removed: asked twice, moved and not deleted.
    h.frames(2);
    h.step(&json!({"click": {"handle": "prefs:addin:trial:remove"}})).unwrap();
    assert!(root.join("trial").is_dir(), "the first press only asks");
    h.step(&json!({"click": {"handle": "prefs:addin:trial:remove"}})).unwrap();
    assert!(!root.join("trial").exists() && root.join(".removed/trial/icon.png").is_file());
    let _ = std::fs::remove_dir_all(root);
}

/// Removed while it runs: its program ends first, then the folder goes, and it does not start again.
#[test]
fn an_addin_that_runs_is_stopped_and_then_removed() {
    let (mut h, root) = addins_page("remove_running");
    // Windows does not move the working folder of a program.
    let dir = root.join("trial");
    let spec = LaunchSpec { cwd: Some(dir.clone()), ..echo_spec() };
    let (tx, rx) = mpsc::channel();
    tx.send(start_process(&spec, &host_info(TrustPolicy::off(), None), None)).unwrap();
    h.app.addins.starting.insert("trial".into(), Starting { spec, name: "Trial".into(), rx });
    poll_starting(&mut h.app);
    assert!(h.app.addins.running.contains_key("trial"), "{:?}", h.app.status);

    leaving::end(&mut h.app, leaving::Then::Remove("trial".into(), dir.clone()));
    assert!(dir.is_dir() && !h.app.addins.running.contains_key("trial"));
    launch(&mut h.app, "trial");
    assert!(h.app.addins.starting.is_empty(), "it is on its way out");
    assert!(!h.app.addins.settings.of("trial").enabled, "and off, should SolidCraft close before the folder is gone");
    let kept = std::fs::read_to_string(h.app.addins.settings_path.as_ref().unwrap()).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&kept).unwrap()["addins"]["trial"]["enabled"], false, "{kept}");
    leaving::end(&mut h.app, leaving::Then::Remove("trial".into(), dir.clone()));
    assert_eq!(h.app.addins.removals.len(), 1, "removed once");
    let deadline = Instant::now() + START_TIMEOUT;
    while !h.app.addins.removals.is_empty() {
        assert!(Instant::now() < deadline);
        h.frames(1);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!dir.exists() && root.join(".removed/trial").is_dir());
    assert!(h.app.addins.settings.of("trial").enabled, "nothing is kept of one that is gone");
    let _ = std::fs::remove_dir_all(root);
}

/// One whose folder cannot be moved away is as it was before.
#[test]
fn an_addin_that_cannot_be_removed_keeps_its_choices() {
    let (mut h, root) = addins_page("remove_fails");
    let was = settings::PerAddin { in_dropdown: false, policy: Policy::KeepRunning, ..Default::default() };
    h.app.addins.settings.addins.insert("trial".into(), was.clone());
    leaving::end(&mut h.app, leaving::Then::Remove("trial".into(), root.join("not there")));
    assert!(!h.app.addins.settings.of("trial").enabled);
    let deadline = Instant::now() + START_TIMEOUT;
    while !h.app.addins.removals.is_empty() {
        assert!(Instant::now() < deadline);
        h.frames(1);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(h.app.addins.settings.of("trial") == was);
    assert!(settings::load(Some(&root.join("addins.json"))).of("trial") == was, "and it is kept");
    let _ = std::fs::remove_dir_all(root);
}

/// Developer add-ins lets programs run that nobody installed: a script cannot turn it on.
#[test]
fn the_addins_page_turns_developer_addins_on_for_the_person_only() {
    let (mut h, root) = addins_page("developer");
    crate::prefs::reveal_preference(&mut h, "prefs:addins:developer");
    let at = rect_of("prefs:addins:developer").expect("the switch is drawn").center();
    let reply = h.call("ui.click", json!({"x": at.x, "y": at.y}));
    assert_eq!(reply["error"], "This button needs a click from the person at the computer.", "{reply}");
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.app.synthetic.extend([egui::Event::PointerMoved(at), button(true), button(false)]);
    h.frames(5);
    assert!(!h.app.addins.settings.developer_addins);
    h.frame_with(vec![egui::Event::PointerMoved(at)]);
    h.frame_with(vec![button(true)]);
    h.frame_with(vec![button(false)]);
    assert!(h.app.addins.settings.developer_addins);
    assert!(settings::load(Some(&root.join("addins.json"))).developer_addins);
    let _ = std::fs::remove_dir_all(root);
}

/// The echo add-in as one the installer did not put there, with Developer add-ins on.
fn adopt_developer_echo(h: &mut Harness) {
    adopt_echo(h);
    let trust = TrustSpec {
        dir: PathBuf::new(),
        id: "echo".into(),
        name: "Echo".into(),
        version: "1.2.3".into(),
        files: Vec::new(),
        executable: String::new(),
        manifest: Vec::new(),
        signature: None,
    };
    h.app.addins.running.get_mut("echo").unwrap().sup.spec.trust = Some(trust);
}

/// With the switch off, what only it let in is stopped; what the installer put there goes on.
#[test]
fn turning_developer_addins_off_stops_the_ones_that_need_it() {
    let (mut h, root) = addins_page("developer_off");
    crate::prefs::reveal_preference(&mut h, "prefs:addins:developer");
    let switch_off = |h: &mut Harness| {
        h.app.addins.settings.developer_addins = true;
        h.frames(2);
        h.step(&json!({"click": {"handle": "prefs:addins:developer"}})).unwrap();
        assert!(!h.app.addins.settings.developer_addins);
    };
    adopt_developer_echo(&mut h);
    switch_off(&mut h);
    assert!(!h.app.addins.running.contains_key("echo"));
    // Its work is asked about; kept, it goes on, and the switch stays off.
    adopt_developer_echo(&mut h);
    h.app.addins.running.get_mut("echo").unwrap().unsaved = Some("Part.nc".into());
    switch_off(&mut h);
    h.frames(2);
    h.step(&json!({"click": {"handle": "dialog:Keep running"}})).unwrap();
    h.frames(2);
    assert!(h.app.addins.running.contains_key("echo") && !h.app.addins.settings.developer_addins);
    h.app.addins.running.get_mut("echo").unwrap().unsaved = None;
    let pin = craft_addin_host::Pin {
        format: 1,
        version: "1.2.3".into(),
        manifest_sha256: String::new(),
        files_pin: String::new(),
        publisher: None,
        publisher_display: None,
        publisher_key: Some("00".into()),
        allowed_in: None,
    };
    h.app.addins.pins.lock().unwrap().set("echo", pin);
    switch_off(&mut h);
    assert!(h.app.addins.running.contains_key("echo"), "the installer put it there");
    stop(&mut h.app, "echo");
    let _ = std::fs::remove_dir_all(root);
}

/// Cancel in Preferences puts back what the page changed, in the file too; only the person gets
/// Developer add-ins back that way.
#[test]
fn cancel_in_preferences_takes_back_the_addins_choices() {
    let (mut h, root) = addins_page("cancel");
    let kept = |h: &Harness| {
        let kept = settings::load(h.app.addins.settings_path.as_deref());
        assert_eq!(kept, h.app.addins.settings);
        (kept.developer_addins, kept.of("trial").enabled)
    };
    // As the person's click leaves them; the switch itself is tested above.
    let mut chosen = h.app.addins.settings.clone();
    chosen.developer_addins = true;
    chosen.addins.insert("trial".into(), settings::PerAddin { enabled: false, ..Default::default() });
    h.app.addins.settings = chosen;
    crate::prefs_window::close(&mut *h.app, true);
    assert_eq!(kept(&h), (false, true));

    for (script, developer) in [(false, true), (true, false)] {
        h.app.addins.settings.developer_addins = true;
        h.call("ui.prefs", json!({"open": "Add-ins"}));
        h.frames(2);
        h.app.addins.settings.developer_addins = false;
        h.app.scripted_input = script;
        crate::prefs_window::close(&mut *h.app, true);
        assert_eq!(kept(&h), (developer, true), "script: {script}");
    }
    h.app.scripted_input = false;
    let _ = std::fs::remove_dir_all(root);
}

/// The workspace menu ends with "Add more...", which opens the page; its X hides it until the page's
/// switch brings it back.
#[test]
fn add_more_ends_the_workspace_menu_until_its_x_hides_it() {
    let (mut h, root) = addins_page("more");
    let last = |h: &Harness| crate::context_menu::items(&h.app, &crate::context_menu::Target::Workspace).last().map(|i| i.id.clone());
    assert_eq!(last(&h).as_deref(), Some("ui.addins.add_more"));
    h.app.prefs_window.shell.open = false;
    h.frames(2);
    for (pick, shown) in [("workspace:menu:add_more", true), ("workspace:menu:hide_add_more", false)] {
        h.step(&json!({"click": {"handle": "ribbon:workspace"}})).unwrap();
        h.step(&json!({"click": {"handle": pick}})).unwrap();
        h.frames(2);
        assert_eq!(h.app.addins.settings.show_add_more, shown, "{pick}");
        assert_eq!(rect_of("prefs:addins:add_more").is_some(), shown, "Add more... opens the page, its X does not");
        h.app.prefs_window.shell.open = false;
        h.frames(2);
    }
    assert_eq!(last(&h).as_deref(), Some("ui.workspace.addin:trial/study"));
    assert!(!settings::load(Some(&root.join("addins.json"))).show_add_more);
    h.call("ui.prefs", json!({"open": "Add-ins"}));
    h.frames(3);
    crate::prefs::reveal_preference(&mut h, "prefs:addins:add_more");
    h.step(&json!({"click": {"handle": "prefs:addins:add_more"}})).unwrap();
    assert_eq!(last(&h).as_deref(), Some("ui.addins.add_more"));
    let _ = std::fs::remove_dir_all(root);
}

/// The CamCraft add-in's own program in this window: `CAMCRAFT_ADDIN` is its source folder, built with
/// `cargo build --bins --examples` (the example is a stand-in for CamCraft, which need not be installed).
#[test]
#[ignore = "needs the CamCraft add-in, built: CAMCRAFT_ADDIN=<its folder>"]
fn the_camcraft_addin_mills_a_pocket_and_posts_for_the_person_only() {
    crate::i18n::install();
    let source = PathBuf::from(std::env::var_os("CAMCRAFT_ADDIN").expect("CAMCRAFT_ADDIN names the add-in's folder"));
    let built = |name: &str| source.join("target/debug").join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let root = scratch("camcraft");
    // Installed as a folder, with the stand-in as the CamCraft the user named.
    let program = format!("bin/camcraft-addin{}", std::env::consts::EXE_SUFFIX);
    for dir in ["addins/camcraft/bin", "addins-data/camcraft"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::copy(source.join("addin.json"), root.join("addins/camcraft/addin.json")).unwrap();
    std::fs::copy(built("camcraft-addin"), root.join("addins/camcraft").join(program)).unwrap();
    let cli = built("examples/camcraft-cli");
    let sha256 = <sha2::Sha256 as sha2::Digest>::digest(std::fs::read(&cli).unwrap());
    let setting = json!({"allowed_program": cli, "allowed_program_sha256": craft_addin_host::craft_channel::auth::to_hex(&sha256)});
    std::fs::write(root.join("addins-data/camcraft/settings.json"), setting.to_string()).unwrap();
    std::fs::write(root.join("plate.step"), "the stand-in does not read it").unwrap();

    let mut h = found_in(&root.join("addins"));
    h.app.home.open = false;
    h.app.addins.settings_path = Some(root.join("addins.json"));
    h.app.addins.settings.developer_addins = true;
    h.call("ui.resize", json!({"width": 1600, "height": 1400}));
    h.app.run("solid.box", json!({"corner": [0, 0, 0], "length": 20, "width": 10, "height": 5, "body_name": "Plate"})).unwrap();
    assert_eq!(listed(&h), ["ui.workspace.addin:camcraft/camcraft"]);

    // Its workspace opens: the ribbon at once, the panels when its program has started.
    // The person allowed it on its card.
    assert!(start_fails(&mut h, "camcraft").1 == Some(Yes::New));
    panels::trust_this_build(&mut h.app, "camcraft");
    crate::workspace::enter(&mut h.app, "addin:camcraft/camcraft").unwrap();
    let wait = |h: &mut Harness, what: &str, done: &dyn Fn(&Harness) -> bool| {
        let deadline = Instant::now() + START_TIMEOUT;
        while !done(h) {
            let panels = ["camcraft.job", "camcraft.checks"].map(|m| module_tree(h, m).to_string());
            assert!(Instant::now() < deadline, "{what}: {:?} {:?} {panels:?}", h.app.status, h.app.addins.failed.get("camcraft").map(|f| &f.text));
            h.frames(1);
            std::thread::sleep(Duration::from_millis(5));
        }
        h.frames(3);
    };
    wait(&mut h, "it starts and knows the body", &|h| {
        let sent = h.app.addins.running.get("camcraft").is_some_and(|r| r.sent.body("Plate", 1).is_some());
        sent && ["camcraft.job", "camcraft.operation", "camcraft.checks"].iter().all(|m| !module_tree(h, m).is_null())
    });
    for tab in ["Setup", "2D", "Actions"] {
        assert!(rect_of(&format!("addin:tab_rect:{tab}")).is_some(), "the {tab} tab");
    }
    for node in ["camcraft.job/part/import", "camcraft.operation/pick/use", "camcraft.checks/verify/run"] {
        assert!(rect_of(&format!("intent:{node}")).is_some(), "{node} is drawn in its docked panel");
    }

    let world = h.app.session.world_state().unwrap();
    let on_top = |face: &u32| design::point_on_face(&world, &("Plate".into(), *face, [10.0, 5.0, 5.0])).is_some_and(|p| p.normal[2] > 0.9);
    let index = (0..6).find(on_top).expect("the box's top") as usize;
    h.app.session.selection = vec![solidcraft_engine::Sel::Face { body: "Plate".into(), index, point: cad_values::Vec3::new(10.0, 5.0, 5.0) }];
    for (node, file) in [("camcraft.job/part/file", "plate.step"), ("camcraft.checks/post/file", "plate.nc")] {
        let module = node.split('/').next().unwrap();
        let intent = Intent {
            node: NodeId::new(node).unwrap(),
            instance: InstanceEpoch { module: module.into(), instance: h.app.addins.starts },
            act: Act::Set(ValueData::Text(root.join(file).display().to_string())),
            phase: Phase::Commit,
        };
        h.app.addins.bridge.0.borrow().input.sink(HostInstance::default()).post(intent).unwrap();
    }
    let run = |h: &mut Harness, command: &str| {
        run_command(&mut h.app, "camcraft", command);
        wait(h, command, &|h| !h.app.addins.running["camcraft"].asked_work());
        let checks = module_tree(h, "camcraft.checks").to_string();
        assert!(!checks.contains("camcraft.checks/trouble"), "{command}: {checks}");
    };
    // Every opened confirm has a button of its own.
    let go = |h: &Harness| {
        let tree = module_tree(h, "camcraft.job").to_string();
        let from = tree.find("camcraft.job/confirm/go-").expect("a confirm is open");
        tree[from..].split('"').next().unwrap().to_owned()
    };
    let button =
        |at, pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let person_clicks_go = |h: &mut Harness| {
        h.frames(1);
        settle(h);
        let at = rect_of(&format!("intent:{}", go(h))).expect("the confirm's button is drawn").center();
        h.frame_with(vec![egui::Event::PointerMoved(at)]);
        h.frame_with(vec![button(at, true)]);
        h.frame_with(vec![button(at, false)]);
        wait(h, "the confirm is carried out", &|h| !module_tree(h, "camcraft.job").to_string().contains("camcraft.job/confirm"));
    };
    let script_is_refused = |h: &mut Harness| {
        let at = rect_of(&format!("intent:{}", go(h))).expect("the confirm's button is drawn").center();
        let reply = h.call("ui.click", json!({"x": at.x, "y": at.y}));
        assert_eq!(reply["error"], "This button needs a click from the person at the computer.", "{reply}");
        h.app.synthetic.extend([egui::Event::PointerMoved(at), button(at, true), button(at, false)]);
        for _ in 0..40 {
            h.frames(1);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(module_tree(h, "camcraft.job").to_string().contains("camcraft.job/confirm"), "still asked");
    };

    run(&mut h, "import-part");
    // One request that types a program, asks for it and presses the button of a confirm it knows.
    let settings = || std::fs::read_to_string(root.join("addins-data/camcraft/settings.json")).unwrap();
    let before = settings();
    run(&mut h, "new-job");
    let instance = json!({"module": "camcraft.job", "instance": h.app.addins.starts});
    let intent = |node: &str, act: Value| json!({"node": node, "instance": instance, "act": act, "phase": "commit"});
    let row = json!({"select": {"ids": ["camcraft.job/tree/program"], "mode": "replace"}});
    let opened = h.call_queued("ui.intent", intent("camcraft.job/tree", row)).0;
    assert_eq!(opened["ok"], true, "{opened}");
    wait(&mut h, "the program's fields are shown", &|h| module_tree(h, "camcraft.job").to_string().contains("camcraft.job/program/use"));
    let other = root.join(format!("camcraft-cli{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(built("examples/camcraft-cli"), &other).unwrap();
    let first = [
        intent("camcraft.job/program/path", json!({"set": {"text": other.display().to_string()}})),
        intent("camcraft.job/program/use", json!("activate")),
    ];
    for guess in [go(&h), "camcraft.job/confirm/go".to_owned(), "camcraft.job/confirm/go-".to_owned()] {
        let mut intents = first.to_vec();
        intents.push(intent(&guess, json!("activate")));
        h.call_queued("ui.intent", json!({"intents": intents}));
        h.frames(20);
        assert_eq!(settings(), before, "{guess}");
    }
    run(&mut h, "machine");
    script_is_refused(&mut h);
    person_clicks_go(&mut h);
    run(&mut h, "stock");
    run(&mut h, "tool");
    run(&mut h, "pocket");
    let before = crate::control::view_scene(&h.app, Default::default()).unwrap().lines.len();
    assert_eq!(overlay_key(&h.app), 0);
    run(&mut h, "generate");
    wait(&mut h, "the toolpath is shown", &|h| overlay_key(&h.app) != 0);
    let after = crate::control::view_scene(&h.app, Default::default()).unwrap().lines.len();
    assert!(after > before && overlay_legend(&h.app).is_some(), "the toolpath is in the view: {before} lines, then {after}");
    run(&mut h, "verify");
    run(&mut h, "post");
    script_is_refused(&mut h);
    assert!(!root.join("plate.nc").exists(), "a script's click posts nothing");
    person_clicks_go(&mut h);
    assert_eq!(std::fs::read_to_string(root.join("plate.nc")).unwrap(), "G0 X0\n");
    stop(&mut h.app, "camcraft");
    // Its program ends beside this thread; Windows keeps a running program's file until then.
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::fs::remove_dir_all(&root).is_err() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
}
