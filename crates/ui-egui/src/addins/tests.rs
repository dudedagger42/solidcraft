//! The add-in host against this test program playing the add-in, and against folders on disk.
use super::*;
use craft_addin::{App, Command, Context};
use craft_addin_host::{Transport, TrustSpec};
use serde_json::json;

use crate::scenario::Harness;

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
    let process = start_process(&echo_spec(), &host_info(TrustPolicy::off(), None), None).unwrap();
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
