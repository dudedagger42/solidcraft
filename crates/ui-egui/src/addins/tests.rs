//! The add-in host against this test program playing the add-in, and against folders on disk.
use super::*;
use craft_addin::{App, Command, Context};
use craft_addin_host::{Transport, TrustSpec};
use serde_json::json;

use crate::scenario::{Harness, rect_of};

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

fn echo() -> App<u32> {
    App::new("echo", "Echo", "1.2.3", || 0).command(
        Command::new("say", "Say", "Gives back what it was given."),
        |count: &mut u32, _: &Context, params: Value| -> Result<Value, Failure> {
            *count += 1;
            Ok(json!({"said": params.get("text"), "count": *count}))
        },
    )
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
    let Started { process, commands: declared, workspaces } = start_process(&echo_spec(), &host_info(TrustPolicy::off(), None), None).unwrap();
    assert_eq!(declared.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Say"]);
    assert!(workspaces.is_empty(), "it declares none: the manifest's count");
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

/// An add-in nobody installed is refused before its program runs, and one is let in by the
/// Developer add-ins switch only.
#[test]
fn an_addin_that_was_not_installed_does_not_start() {
    crate::i18n::install();
    let root = scratch("uninstalled");
    install(&root, "trial", "trial", b"not a program");
    let mut h = found_in(&root);
    assert!(usable(&h.app.addins, "trial").is_some(), "it is for this platform");
    assert!(!h.app.addins.settings.developer_addins, "off unless the user turns it on");
    launch(&mut h.app, "trial");
    let deadline = Instant::now() + START_TIMEOUT;
    while !h.app.addins.starting.is_empty() && Instant::now() < deadline {
        poll_starting(&mut h.app);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(h.app.addins.running.is_empty() && h.app.addins.starting.is_empty());
    let (text, _, error) = h.app.status.clone().expect("the refusal is shown");
    assert!(text.starts_with("Trial could not start:"), "{text}");
    assert!(!error, "a refusal, not a defect of the add-in");
    assert!(trust_of(&h.app.addins, None).enforce);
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
        "panels": []}]);
    let trial = root.join("trial");
    std::fs::create_dir_all(&trial).unwrap();
    image::RgbaImage::from_pixel(64, 64, image::Rgba([40, 120, 220, 255])).save(trial.join("icon.png")).unwrap();
    let available = |dir: &Path| {
        let spec = LaunchSpec {
            executable: dir.join("bin/x.exe"),
            args: vec![],
            cwd: None,
            transports: vec![Transport::Local1],
            scope: None,
            trust: None,
        };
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
    assert!(layout(&h).instances.is_empty(), "none of Design's panels");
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
    while !h.app.addins.running["echo"].commands_running.is_empty() && Instant::now() < deadline {
        tick(&mut h.app);
        std::thread::sleep(Duration::from_millis(5));
    }
    let shown = h.app.status.clone().expect("the failure is shown").0;
    assert!(shown.starts_with("Echo: no-such-command failed:"), "{shown}");
    stop_idle(&mut h.app, &ctx);
    assert!(h.app.addins.running.is_empty(), "nothing runs any more");
}
