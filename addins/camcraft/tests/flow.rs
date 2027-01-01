//! A pocket end to end against a stand-in for CamCraft: every step as the panels and commands take it.

// Clippy allows these in test functions only; the helpers here are tests too.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod fake;

use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use camcraft_addin::app::{FileParam, RELEASES, Screen, State, StockParams, ToolParams, workspace};
use camcraft_addin::demo::{NOTICE, STAGES, Stage};
use camcraft_addin::host_requests::TypedPaths;
use camcraft_addin::job::Pocket;
use camcraft_addin::mcp_client::Connector;
use camcraft_addin::mcp_client::child::Link;
use camcraft_addin::mcp_client::find::{Allowed, Places, find};
use camcraft_addin::post::Confirm;
use camcraft_addin::tools::NEVER;
use camcraft_addin::trouble::Trouble;
use camcraft_addin::ui;
use craft_addin::craft_channel::overlay::Set;
use craft_addin::craft_channel::ui::check_tree;
use craft_addin::craft_channel::workspace::Workspace;
use craft_addin::{Value, json};
use fake::{BUSY, Fakes, Log, MACHINE, Manner, OnGenerate, POST};

#[derive(Default)]
struct Glass {
    /// Stop is pressed after this many looks at it; 0 is never.
    stop_after: Cell<u32>,
    looks: Cell<u32>,
    shown: RefCell<Option<Set>>,
    unsaved: RefCell<Option<String>>,
    pages: RefCell<Vec<String>>,
}

impl Screen for Glass {
    fn cancelled(&self) -> bool {
        self.looks.set(self.looks.get() + 1);
        self.stop_after.get() != 0 && self.looks.get() >= self.stop_after.get()
    }
    fn progress(&self, _message: &str) {}
    fn show(&self, set: &Set) -> Result<(), String> {
        set.check()?;
        *self.shown.borrow_mut() = Some(set.clone());
        Ok(())
    }
    fn clear(&self) {
        *self.shown.borrow_mut() = None;
    }
    fn unsaved(&self, what: Option<&str>) {
        *self.unsaved.borrow_mut() = what.map(str::to_owned);
    }
    fn open_page(&self, address: &str) -> Result<(), String> {
        self.pages.borrow_mut().push(address.to_owned());
        Ok(())
    }
}

/// The program at a path as it is now.
fn program(path: &std::path::Path) -> Allowed {
    Allowed::now(path, &Places::here()).unwrap().0
}

struct Bench {
    state: State,
    glass: Glass,
    log: Log,
    dir: PathBuf,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A 20 x 10 floor at z = 5, which is all the add-in looks at.
fn bodies(revision: u64) -> Value {
    json!({"bodies": [{
        "name": "Bracket", "revision": revision,
        "positions": [0.0, 0.0, 5.0, 20.0, 0.0, 5.0, 20.0, 10.0, 5.0, 0.0, 10.0, 5.0],
        "normals": [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
        "triangles": [0, 1, 2, 0, 2, 3], "tri_face": [0, 0], "faces": [{"name": "floor"}],
    }]})
}

impl Bench {
    fn new(manners: impl Into<VecDeque<Manner>>) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("camcraft-addin-flow-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("part.step"), "revision 1").unwrap();
        let log = Log::default();
        let mut paths = TypedPaths::default();
        paths.step = dir.join("part.step").display().to_string();
        paths.job = dir.join("job.cc").display().to_string();
        paths.gcode = dir.join("out.nc").display().to_string();
        let state = State::new(Box::new(Fakes { manners: manners.into(), log: log.clone() }), Box::new(paths), &dir.join("data"));
        let mut b = Self { state, glass: Glass::default(), log, dir };
        b.state.person_clicks = true;
        b.state.on_bodies(&b.glass, bodies(1));
        b.state.on_selection(json!({"faces": [{"body": "Bracket", "face": 0}]}));
        b
    }

    fn press(&mut self, node: &str) {
        self.state.input(&self.glass, node, &json!("activate"), "commit");
        self.panels_are_sound();
    }

    /// The button of the open confirm, or none that is there.
    fn go(&mut self) {
        let button = self.state.confirm_button().unwrap_or(ui::CONFIRM_GO).to_owned();
        self.press(&button);
    }

    /// Up to a pocket with its floor.
    fn set_up(&mut self) {
        self.state.import(&self.glass, FileParam::default()).unwrap();
        self.state.open_machine(&self.glass).unwrap();
        self.go();
        self.state.stock(&self.glass, StockParams::default()).unwrap();
        self.state.tool(&self.glass, ToolParams::default()).unwrap();
        self.state.pocket(&self.glass).unwrap();
        self.panels_are_sound();
    }

    fn verified(&mut self) {
        self.set_up();
        self.state.generate(&self.glass).unwrap();
        self.state.verify(&self.glass).unwrap();
        self.panels_are_sound();
    }

    fn status(&self) -> &str {
        self.state.job.steps.pocket.as_ref().map_or("", |p: &Pocket| p.status.as_str())
    }

    fn output(&self) -> PathBuf {
        self.dir.join("out.nc")
    }

    fn panel(&self, id: &str) -> String {
        ui::PANELS.iter().find(|(p, _, _)| *p == id).unwrap().2(&self.state).to_string()
    }

    /// Every tree is inside the wire profile and no id is used twice (the host blanks such a panel).
    fn panels_are_sound(&self) {
        for (id, _, tree) in ui::PANELS {
            let tree = tree(&self.state);
            check_tree(id, &tree).unwrap();
            let (mut seen, mut stack) = (HashSet::new(), vec![&tree]);
            while let Some(n) = stack.pop() {
                let node_id = n["id"].as_str().unwrap();
                assert!(seen.insert(node_id), "{node_id} is there twice");
                stack.extend(n["kind"]["group"]["children"].as_array().into_iter().flatten());
            }
        }
    }
}

fn text(e: &Trouble) -> &str {
    e.text()
}

#[test]
fn a_pocket_goes_from_the_design_to_a_file() {
    let mut b = Bench::new([Manner::default()]);
    b.panels_are_sound();
    assert!(b.log.names().is_empty(), "CamCraft starts with the first step, not before");
    b.set_up();
    assert_eq!(b.log.calls("import_model")[0]["name"], "SolidCraft part");
    assert_eq!(b.log.calls("fit_stock")[0], json!({"sides": [2.0, 2.0, 2.0, 2.0, 0.0, 1.0]}));
    assert_eq!(b.log.calls("set_wcs")[0], json!({"stock_point": {"x": "min", "y": "min", "z": "max"}}));
    assert_eq!(b.log.calls("add_operation")[0]["params"]["bottom_z"]["reference"], "bottom_of_selection");
    assert_eq!(b.log.calls("set_operation_geometry")[0]["picks"][0]["id"], "face:0x5");
    assert_eq!(b.status(), "never");

    b.state.generate(&b.glass).unwrap();
    assert_eq!(b.status(), "ok");
    let set = b.glass.shown.borrow().clone().expect("the toolpath is in the view");
    assert_eq!((set.body.as_str(), set.revision, set.lines.len()), ("Bracket", 1, 4));

    b.state.verify(&b.glass).unwrap();
    assert!(b.glass.shown.borrow().is_some(), "Verify leaves the toolpath in the view");
    let checks = b.panel(ui::CHECKS);
    assert!(checks.contains("move 3 cuts air") && checks.contains("no fixture is modelled"));
    assert!(checks.contains("ok, but not everything was checked"), "not checked never looks like passed");

    b.state.save(&b.glass, FileParam::default()).unwrap();
    b.state.open_post(&b.glass, FileParam::default()).unwrap();
    b.panels_are_sound();
    b.go();
    assert_eq!(b.state.trouble, None);
    assert_eq!(b.log.calls("post"), [json!({"output": b.output().display().to_string()})]);
    assert!(b.output().is_file());
    assert_eq!(b.log.names().iter().filter(|n| n.as_str() == "(start)").count(), 1);
    assert!(b.log.names().iter().all(|n| !NEVER.contains(&n.as_str())));
}

#[test]
fn a_command_alone_neither_posts_nor_sets_the_machine() {
    let mut b = Bench::new([Manner::default()]);
    b.state.import(&b.glass, FileParam::default()).unwrap();
    b.state.open_machine(&b.glass).unwrap();
    assert!(b.log.calls("load_machine").is_empty());
    b.press(ui::CONFIRM_CANCEL);
    b.go();
    assert!(b.log.calls("load_machine").is_empty(), "a closed confirm does nothing");

    let mut b = Bench::new([Manner::default()]);
    b.verified();
    b.state.open_post(&b.glass, FileParam::default()).unwrap();
    let Some(Confirm::Post(plan)) = b.state.confirm().cloned() else { panic!("a confirm is open") };
    assert_eq!((plan.machine.as_str(), plan.post.as_str(), plan.offset.as_str(), plan.file), (MACHINE, POST, "G54", b.output()));
    let panel = b.panel(ui::JOB);
    let (cancel, go) = (panel.find(ui::CONFIRM_CANCEL).unwrap(), panel.find(ui::CONFIRM_GO).unwrap());
    assert!(cancel < go, "Cancel comes first");
    for shown in [MACHINE, POST, "G54", "out.nc"] {
        assert!(panel.contains(shown));
    }
    b.state.open_post(&b.glass, FileParam::default()).unwrap();
    assert!(b.log.calls("post").is_empty() && !b.output().exists());
}

/// An agent can follow the job by the commands' answers alone: what waits for the person, that it was
/// given, and what Verify found. The button's id is in none of them.
#[test]
fn status_tells_what_waits_what_was_given_and_what_verify_found() {
    let mut b = Bench::new([Manner::default()]);
    assert_eq!(b.state.status()["part"], json!(null));
    assert!(b.log.names().is_empty(), "asking starts no CamCraft");
    b.state.import(&b.glass, FileParam::default()).unwrap();
    let asked = b.state.open_machine(&b.glass).unwrap();
    let now = b.state.status();
    assert_eq!((&asked["waiting_for_person"], &now["waiting_for_person"]), (&json!(true), &json!("machine")));
    assert_eq!(now["last_confirm"]["given"], false);
    let button = b.state.confirm_button().unwrap().to_owned();
    assert!(!asked.to_string().contains(&button) && !now.to_string().contains(&button));
    b.press(ui::CONFIRM_CANCEL);
    let now = b.state.status();
    assert_eq!((&now["waiting_for_person"], &now["machine"]), (&json!(null), &json!(null)));
    assert!(now["last_confirm"]["answer"].as_str().unwrap().contains("cancelled"));
    b.state.open_machine(&b.glass).unwrap();
    b.go();
    let now = b.state.status();
    assert_eq!((&now["last_confirm"]["given"], now["machine"].is_string()), (&json!(true), true));

    b.state.stock(&b.glass, StockParams::default()).unwrap();
    b.state.tool(&b.glass, ToolParams::default()).unwrap();
    b.state.pocket(&b.glass).unwrap();
    b.state.generate(&b.glass).unwrap();
    let checked = b.state.verify(&b.glass).unwrap();
    assert_eq!(checked["ok"], true);
    assert!(checked["findings"].to_string().contains("move 3 cuts air") && checked["not_checked"].to_string().contains("no fixture is modelled"));
    assert_eq!(b.state.status()["checks"]["findings"], checked["findings"]);
    b.state.open_post(&b.glass, FileParam::default()).unwrap();
    assert_eq!(b.state.status()["posted"], json!([]));
    b.state.input(&b.glass, ui::GCODE_FILE, &json!({"set": {"text": b.output().display().to_string()}}), "commit");
    let now = b.state.status();
    assert!(now["waiting_for_person"].is_null() && now["last_confirm"]["answer"].as_str().unwrap().contains("start it again"));
    b.state.open_post(&b.glass, FileParam::default()).unwrap();
    b.go();
    let now = b.state.status();
    assert_eq!((&now["last_confirm"]["given"], now["posted"].as_array().unwrap().is_empty()), (&json!(true), false));
}

/// The button of every confirm is marked for the person.
#[test]
fn every_confirm_is_the_persons_to_press() {
    let marked = |b: &Bench| {
        let tree = ui::PANELS.iter().find(|(p, _, _)| *p == ui::JOB).unwrap().2(&b.state);
        let mut stack = vec![&tree];
        while let Some(n) = stack.pop() {
            if n["id"].as_str() == b.state.confirm_button() {
                return n["kind"]["action"]["person_only"] == true;
            }
            stack.extend(n["kind"]["group"]["children"].as_array().into_iter().flatten());
        }
        panic!("no confirm is open");
    };
    let mut b = Bench::new([Manner::default()]);
    b.state.import(&b.glass, FileParam::default()).unwrap();
    b.state.open_machine(&b.glass).unwrap();
    assert!(marked(&b));
    b.state.open_new_job(&b.glass).unwrap();
    assert!(marked(&b), "nor does a script throw a job away");
    b.state.open_restart(&b.glass).unwrap();
    assert!(marked(&b));

    let mut b = Bench::new([Manner::default()]);
    b.verified();
    b.state.open_post(&b.glass, FileParam::default()).unwrap();
    assert!(marked(&b));
}

/// In a SolidCraft that passes a script's press on, the machine and the post stay off and say why.
#[test]
fn without_person_only_buttons_post_and_machine_stay_off() {
    let mut b = Bench::new([Manner::default()]);
    b.state.person_clicks = false;
    b.state.import(&b.glass, FileParam::default()).unwrap();
    assert!(text(&b.state.open_machine(&b.glass).unwrap_err()).contains("cannot tell your click"));
    assert_eq!(b.state.confirm(), None);
    assert!(b.panel(ui::JOB).contains("stay off"));
    b.go();
    assert!(b.log.calls("load_machine").is_empty());

    let mut b = Bench::new([Manner::default()]);
    b.verified();
    b.state.person_clicks = false;
    assert!(text(&b.state.open_new_job(&b.glass).unwrap_err()).contains("cannot tell your click"));
    b.state.person_clicks = true;
    b.state.open_post(&b.glass, FileParam::default()).unwrap();
    b.state.person_clicks = false;
    b.go();
    assert!(b.state.trouble.as_ref().is_some_and(|t| t.text().contains("cannot tell your click")));
    assert!(text(&b.state.open_post(&b.glass, FileParam::default()).unwrap_err()).contains("cannot tell your click"));
    assert!(b.panel(ui::CHECKS).contains("cannot tell your click"), "the Post button says why it is off");
    assert!(b.log.calls("post").is_empty() && !b.output().exists());
}

/// SolidCraft refuses a script's press on a confirm's button that it knows. One request can also open
/// the confirm it then presses, before SolidCraft has seen it, so no id known from before may work.
#[test]
fn a_confirms_button_cannot_be_named_before_it_is_there() {
    let mut b = Bench::new([Manner::default()]);
    let cli = b.dir.join(if cfg!(windows) { "camcraft-cli.exe" } else { "camcraft-cli" });
    std::fs::write(&cli, "x").unwrap();
    b.state.import(&b.glass, FileParam::default()).unwrap();
    b.state.open_new_job(&b.glass).unwrap();
    let known = b.state.confirm_button().unwrap().to_owned();
    b.state.input(&b.glass, ui::PROGRAM, &json!({"set": {"text": cli.display().to_string()}}), "commit");
    b.press(ui::PROGRAM_USE);
    let open = Some(Confirm::Program(Some(program(&cli))));
    for button in [known.as_str(), ui::CONFIRM_GO, "camcraft.job/confirm/go"] {
        b.press(button);
        assert_eq!(b.state.job.session.setting, None, "{button}");
        assert_eq!(b.state.confirm(), open.as_ref(), "and the confirm stays as it is");
    }
    assert!(b.state.job.is_started(), "nor is the job gone");

    let mut b = Bench::new([Manner::default()]);
    b.verified();
    b.state.open_new_job(&b.glass).unwrap();
    let known = b.state.confirm_button().unwrap().to_owned();
    b.press(ui::POST);
    b.press(&known);
    assert!(b.log.calls("post").is_empty() && !b.output().exists());
}

/// A script can type a path. It starts nothing and is not kept until the person agrees to the path
/// the confirm shows.
#[test]
fn another_program_is_the_persons_to_choose() {
    let mut b = Bench::new([Manner::default()]);
    let cli = b.dir.join(if cfg!(windows) { "camcraft-cli.exe" } else { "camcraft-cli" });
    let other = b.dir.join("other.exe");
    for file in [&cli, &other] {
        std::fs::write(file, "x").unwrap();
    }
    let type_path = |b: &mut Bench, p: &std::path::Path| {
        b.state.input(&b.glass, ui::PROGRAM, &json!({"set": {"text": p.display().to_string()}}), "commit");
    };
    type_path(&mut b, &other);
    b.press(ui::PROGRAM_USE);
    assert!(b.state.trouble.as_ref().is_some_and(|t| t.text().contains("must name")), "{:?}", b.state.trouble);
    assert_eq!((b.state.confirm(), b.state.job.session.setting.as_ref()), (None, None));
    type_path(&mut b, &cli);
    assert_eq!(b.state.job.session.setting, None, "typed is not chosen");
    b.press(ui::PROGRAM_USE);
    assert_eq!(b.state.confirm(), Some(&Confirm::Program(Some(program(&cli)))));
    // Typed over while the confirm is open: that confirm is gone.
    type_path(&mut b, &other);
    b.go();
    assert_eq!(b.state.job.session.setting, None);
    type_path(&mut b, &cli);
    b.press(ui::PROGRAM_USE);
    b.go();
    assert_eq!(b.state.job.session.setting, Some(program(&cli)));
    // In a host that lets scripts press: not at all.
    b.state.person_clicks = false;
    assert!(text(&b.state.open_program(&b.glass).unwrap_err()).contains("cannot tell your click"));
}

/// The yes is for the program that was there, not for its path.
#[test]
fn another_program_at_the_allowed_path_asks_again() {
    let mut b = Bench::new([Manner::default()]);
    let cli = b.dir.join(if cfg!(windows) { "camcraft-cli.exe" } else { "camcraft-cli" });
    let ask = |b: &mut Bench| {
        b.state.input(&b.glass, ui::PROGRAM, &json!({"set": {"text": cli.display().to_string()}}), "commit");
        b.press(ui::PROGRAM_USE);
    };
    std::fs::write(&cli, "one").unwrap();
    let one = program(&cli);
    ask(&mut b);
    b.go();
    b.state.import(&b.glass, FileParam::default()).unwrap();
    assert_eq!(b.log.names().iter().filter(|n| *n == "(start)").count(), 1);
    b.state.job.session.end();

    std::fs::write(&cli, "two").unwrap();
    for _ in 0..2 {
        let e = b.state.import(&b.glass, FileParam::default()).unwrap_err();
        assert!(text(&e).contains("not the one you allowed"), "{e}");
        assert_eq!(b.log.names().iter().filter(|n| *n == "(start)").count(), 1, "it was not started");
        assert_eq!(b.state.job.session.setting.as_ref(), Some(&one));
        assert_eq!(b.state.confirm(), Some(&Confirm::Program(Some(program(&cli)))), "and is asked about");
        b.panels_are_sound();
    }
    // Exchanged once more while the confirm is open: the yes was for the one it showed.
    std::fs::write(&cli, "three").unwrap();
    b.go();
    assert!(text(&b.state.import(&b.glass, FileParam::default()).unwrap_err()).contains("not the one you allowed"));
    b.go();
    // The job itself went with the CamCraft that ended.
    let _ = b.state.import(&b.glass, FileParam::default());
    assert_eq!(b.log.names().iter().filter(|n| *n == "(start)").count(), 2, "allowed as it is now, it starts");
}

#[test]
fn a_program_that_is_not_camcraft_is_ended_before_it_is_used() {
    let mut b = Bench::new([Manner { other_name: Some("notcraft"), ..Manner::default() }]);
    let e = b.state.import(&b.glass, FileParam::default()).unwrap_err();
    assert!(text(&e).contains("is not CamCraft") && text(&e).contains("notcraft"), "{e}");
    assert!(b.log.calls("import_model").is_empty() && !b.state.job.session.is_running());
}

/// SolidCraft hears when the job is not saved and when it is; a demo is nothing to lose.
#[test]
fn solidcraft_is_told_what_is_not_saved() {
    let mut b = Bench::new([Manner::default()]);
    let told = |b: &Bench| b.glass.unsaved.borrow().clone();
    b.state.switch_demo(&b.glass).unwrap();
    b.press(ui::IMPORT);
    assert_eq!(told(&b), None);
    b.press(ui::DEMO_LEAVE);
    b.state.import(&b.glass, FileParam::default()).unwrap();
    assert_eq!(told(&b).as_deref(), Some("the job"));
    b.state.save(&b.glass, FileParam::default()).unwrap();
    assert_eq!(told(&b), None);
    b.state.open_machine(&b.glass).unwrap();
    b.go();
    assert_eq!(told(&b).as_deref(), Some("job.cc"));
    b.state.open_new_job(&b.glass).unwrap();
    b.go();
    assert_eq!(told(&b), None);
}

#[test]
fn an_older_camcraft_is_named_with_what_it_lacks() {
    let mut b = Bench::new([Manner { without_tool: Some("export_sim_job"), ..Manner::default() }]);
    let e = b.state.import(&b.glass, FileParam::default()).unwrap_err();
    assert!(text(&e).contains("needs CamCraft 0.34 or newer") && text(&e).contains("export_sim_job"), "{e}");
    assert!(b.log.calls("import_model").is_empty());
    b.panels_are_sound();
}

#[test]
fn a_refused_post_is_shown_word_for_word_and_writes_nothing() {
    const SAID: &str = "post: 'SolidCraft pocket' holds the program - 1 rapid through stock (nothing was written to out.nc)";
    let mut b = Bench::new([Manner { refuse_post: Some(SAID), ..Manner::default() }]);
    b.verified();
    b.state.open_post(&b.glass, FileParam::default()).unwrap();
    b.go();
    let e = b.state.trouble.clone().unwrap();
    assert_eq!((e.text(), e.label()), (SAID, "CamCraft says"));
    assert_eq!(e.failure().message(), SAID);
    let panel = b.panel(ui::CHECKS);
    assert!(panel.contains(SAID) && panel.contains("rapid move 7 travels through stock"));
    assert!(!b.output().exists() && b.state.job.steps.posted.is_empty());
}

#[test]
fn a_crash_during_generate_reopens_the_saved_job() {
    let mut b = Bench::new([Manner { on_generate: OnGenerate::Crash, ..Manner::default() }, Manner::default()]);
    b.set_up();
    b.state.save(&b.glass, FileParam::default()).unwrap();
    let e = b.state.generate(&b.glass).unwrap_err();
    assert!(matches!(e, Trouble::Lost(_)), "{e}");
    assert!(!b.state.job.session.is_running());
    b.panels_are_sound();

    b.state.generate(&b.glass).unwrap();
    assert_eq!(b.log.calls("open_project")[0]["path"], b.dir.join("job.cc").display().to_string());
    assert_eq!(b.status(), "ok");
    assert!(b.panel(ui::JOB).contains("your saved job was opened"));
}

#[test]
fn a_crash_of_an_unsaved_job_says_that_it_is_gone() {
    let mut b = Bench::new([Manner { on_generate: OnGenerate::Crash, ..Manner::default() }, Manner::default()]);
    b.set_up();
    b.state.generate(&b.glass).unwrap_err();
    let e = b.state.generate(&b.glass).unwrap_err();
    assert!(text(&e).contains("not saved"), "{e}");
    assert!(!b.state.job.is_started());
    b.panels_are_sound();
    b.state.import(&b.glass, FileParam::default()).unwrap();
}

#[test]
fn stop_cancels_the_running_generate_and_nothing_else() {
    let mut b = Bench::new([Manner { on_generate: OnGenerate::Hang, ..Manner::default() }]);
    b.set_up();
    b.glass.stop_after.set(3);
    assert_eq!(b.state.generate(&b.glass).unwrap_err(), Trouble::Stopped);
    let cancelled = b.log.calls("notifications/cancelled");
    assert_eq!(cancelled.len(), 1);
    assert!(cancelled[0]["requestId"].is_u64());
    assert!(b.state.job.session.is_running(), "CamCraft and the job stay");
    assert_eq!(b.status(), "never");
    assert!(b.glass.shown.borrow().is_none());
    assert_eq!(b.state.trouble, None, "a stop is not a trouble");

    // CamCraft refuses until the stopped work has ended, and says so itself.
    b.glass.stop_after.set(0);
    let e = b.state.generate(&b.glass).unwrap_err();
    assert_eq!((e.text(), e.label()), (BUSY, "CamCraft says"));
    b.state.generate(&b.glass).unwrap();
    assert_eq!(b.status(), "ok");
}

#[test]
fn a_generate_that_takes_too_long_is_stopped_and_the_job_stays() {
    let mut b = Bench::new([Manner { on_generate: OnGenerate::Hang, ..Manner::default() }]);
    b.set_up();
    b.state.generate_limit = std::time::Duration::ZERO;
    let e = b.state.generate(&b.glass).unwrap_err();
    assert!(text(&e).contains("stopped after"), "{e}");
    assert_eq!(b.log.calls("notifications/cancelled")[0]["reason"], "it took too long");
    assert!(b.state.job.session.is_running(), "CamCraft and the job stay");
    assert_eq!(b.status(), "never");
}

/// A CamCraft that is stuck has the only copy of the job, so nothing but the person's Restart ends it.
#[test]
fn a_camcraft_that_hangs_after_a_stop_keeps_the_job() {
    // The look after the stop and the first try to save stay without an answer.
    let mut b = Bench::new([Manner { on_generate: OnGenerate::Deaf(2), ..Manner::default() }]);
    b.set_up();
    b.state.job.session.answer_limit = std::time::Duration::from_millis(200);
    b.state.generate_limit = std::time::Duration::ZERO;
    let e = b.state.generate(&b.glass).unwrap_err();
    assert!(text(&e).contains("stopped after") && text(&e).contains("does not answer"), "{e}");
    let kept = |b: &Bench| {
        assert!(b.state.job.session.is_running() && b.state.job.is_started(), "CamCraft and the job stay");
        assert_eq!(b.glass.unsaved.borrow().as_deref(), Some("the job"));
        assert_eq!(b.status(), "unknown");
    };
    kept(&b);
    assert!(text(&b.state.verify(&b.glass).unwrap_err()).contains("Generate the toolpath first"), "what it has is not known");
    assert!(text(&b.state.save(&b.glass, FileParam::default()).unwrap_err()).contains("does not answer"));
    kept(&b);
    // It is back, and the job with it.
    b.state.save(&b.glass, FileParam::default()).unwrap();
    assert!(b.dir.join("job.cc").exists() && b.log.names().iter().filter(|n| *n == "(start)").count() == 1);
    b.state.generate_limit = std::time::Duration::from_secs(60);
    b.state.generate(&b.glass).unwrap();
    assert_eq!(b.status(), "ok");

    // One that never comes back, stopped by the person, ends only with Restart.
    let mut b = Bench::new([Manner { on_generate: OnGenerate::Deaf(u32::MAX), ..Manner::default() }]);
    b.set_up();
    b.state.job.session.answer_limit = std::time::Duration::from_millis(200);
    b.glass.stop_after.set(b.glass.looks.get() + 2);
    assert_eq!(b.state.generate(&b.glass).unwrap_err(), Trouble::Stopped);
    kept(&b);
    assert!(b.panel(ui::JOB).contains("does not answer"));
    b.state.open_restart(&b.glass).unwrap();
    kept(&b);
    b.go();
    assert_eq!(b.log.names().iter().filter(|n| *n == "(start)").count(), 2);
}

#[test]
fn a_verify_that_is_not_ok_keeps_post_shut() {
    let mut b = Bench::new([Manner { not_ok: true, ..Manner::default() }]);
    b.verified();
    let e = b.state.open_post(&b.glass, FileParam::default()).unwrap_err();
    assert!(text(&e).contains("did not say ok"), "{e}");
    assert_eq!(b.state.confirm(), None);
    b.go();
    assert!(b.log.calls("post").is_empty() && !b.output().exists());
    assert!(b.panel(ui::CHECKS).contains("CamCraft: not ok"));
}

#[test]
fn a_file_that_appears_after_the_confirm_opened_is_not_replaced() {
    let mut b = Bench::new([Manner::default()]);
    b.verified();
    b.state.open_post(&b.glass, FileParam::default()).unwrap();
    std::fs::write(b.output(), "another program").unwrap();
    b.go();
    assert!(b.state.trouble.as_ref().is_some_and(|t| t.text().contains("Nothing was posted")));
    assert!(b.log.calls("post").is_empty());

    // Asked again, the confirm says that the file goes, and the click then counts.
    b.state.open_post(&b.glass, FileParam::default()).unwrap();
    assert!(b.panel(ui::JOB).contains("out.nc exists and was not written from here. CamCraft will replace it"));
    b.go();
    assert_eq!(b.log.calls("post").len(), 1);
    b.state.open_post(&b.glass, FileParam::default()).unwrap();
    assert!(b.panel(ui::JOB).contains("out.nc is there from an earlier post. CamCraft will replace it"));
}

#[test]
fn what_camcraft_remarks_and_lists_reaches_the_panels() {
    const REMARK: &str = "clearance lies inside the stock";
    let mut b = Bench::new([Manner { remark: Some(REMARK), ..Manner::default() }]);
    b.set_up();
    assert!(b.panel(ui::JOB).contains(&format!("CamCraft says: {REMARK}")));
    let mills = b.state.job.end_mills(&b.state.design, 6.0).unwrap();
    assert_eq!(mills, [("EM-0600-4FL".to_owned(), "EM-0600-4FL, 4 flutes".to_owned())]);
}

#[test]
fn a_face_that_does_not_look_up_is_no_pocket_floor() {
    let mut b = Bench::new([Manner::default()]);
    let mut turned = bodies(1);
    turned["bodies"][0]["triangles"] = json!([0, 2, 1, 0, 3, 2]);
    b.state.on_bodies(&b.glass, turned);
    b.state.import(&b.glass, FileParam::default()).unwrap();
    b.state.open_machine(&b.glass).unwrap();
    b.go();
    b.state.stock(&b.glass, StockParams::default()).unwrap();
    b.state.tool(&b.glass, ToolParams::default()).unwrap();
    assert!(text(&b.state.pocket(&b.glass).unwrap_err()).contains("straight up"));
    assert!(b.log.calls("list_features").is_empty() && b.log.calls("add_operation").is_empty());
}

#[test]
fn a_changed_design_hides_the_path_and_turns_post_off() {
    let mut b = Bench::new([Manner::default()]);
    b.verified();
    b.state.open_post(&b.glass, FileParam::default()).unwrap();
    b.state.on_bodies(&b.glass, bodies(2));
    assert!(b.glass.shown.borrow().is_none());
    assert_eq!(b.state.confirm(), None);
    b.go();
    assert!(b.log.calls("post").is_empty());
    assert!(b.panel(ui::JOB).contains("Design changed"));
    assert!(text(&b.state.open_post(&b.glass, FileParam::default()).unwrap_err()).contains("design changed"));

    // The stand-in for the host's export: the old file is not taken for the new design.
    let e = b.state.import(&b.glass, FileParam::default()).unwrap_err();
    assert!(text(&e).contains("Export the body"), "{e}");
    std::fs::write(b.dir.join("part.step"), "revision number 2").unwrap();
    b.state.import(&b.glass, FileParam::default()).unwrap();
    assert_eq!(b.status(), "stale", "CamCraft's own word");
    assert!(b.state.generate(&b.glass).is_err(), "the floor must be picked again");
    b.state.stock(&b.glass, StockParams::default()).unwrap();
    b.state.pocket(&b.glass).unwrap();
    b.state.generate(&b.glass).unwrap();
    assert!(text(&b.state.open_post(&b.glass, FileParam::default()).unwrap_err()).contains("Verify"));
    b.panels_are_sound();
}

#[test]
fn an_ambiguous_pick_is_refused_and_makes_no_operation() {
    let mut b = Bench::new([Manner { twin_floor: true, ..Manner::default() }]);
    b.state.import(&b.glass, FileParam::default()).unwrap();
    b.state.open_machine(&b.glass).unwrap();
    b.go();
    b.state.stock(&b.glass, StockParams::default()).unwrap();
    b.state.tool(&b.glass, ToolParams::default()).unwrap();
    let e = b.state.pocket(&b.glass).unwrap_err();
    assert!(text(&e).contains("More than one face"), "{e}");
    assert_eq!(e.label(), "Add-in message (not from CamCraft)");
    assert!(b.log.calls("add_operation").is_empty());
}

#[test]
fn an_edited_setting_goes_to_camcraft_and_makes_the_path_old() {
    let mut b = Bench::new([Manner::default()]);
    b.verified();
    let feed = format!("{}feed", ui::SETTING);
    b.state.input(&b.glass, &feed, &json!({"set": {"number": 700.0}}), "live");
    assert!(b.log.calls("edit_operation").is_empty(), "nothing is sent while a value is dragged");
    b.state.input(&b.glass, &feed, &json!({"set": {"number": 700.0}}), "commit");
    assert_eq!(b.log.calls("edit_operation")[0]["params"], json!({"feed": 700.0}));
    assert_eq!(b.status(), "stale");
    assert!(b.glass.shown.borrow().is_none() && b.state.job.steps.checks.is_none());
    b.state.input(&b.glass, &feed, &json!({"set": {"number": 0.0}}), "commit");
    assert_eq!(b.state.trouble.as_ref().map(Trouble::text), Some("edit_operation: feed must be positive, got 0"));
    b.panels_are_sound();
}

#[test]
fn a_save_never_replaces_a_file_of_another_job() {
    let mut b = Bench::new([Manner::default()]);
    b.set_up();
    std::fs::write(b.dir.join("job.cc"), "another").unwrap();
    assert!(text(&b.state.save(&b.glass, FileParam::default()).unwrap_err()).contains("already a file"));
    assert!(b.log.calls("save_project").is_empty());
}

#[test]
fn the_manifest_repeats_the_programs_workspace_and_blocks_what_cannot_run() {
    let m: Value = serde_json::from_str(include_str!("../addin.json")).unwrap();
    let w: Vec<Workspace> = serde_json::from_value(m["workspaces"].clone()).unwrap();
    assert_eq!(w, [workspace()]);
    assert_eq!((m["id"].as_str(), m["version"].as_str()), (Some("camcraft"), Some(env!("CARGO_PKG_VERSION"))));
    assert!(m["description"].as_str().unwrap().len() <= 240);
    // The host compares with `std::env::consts::OS`, which is empty in a browser build.
    let blocked = |os: &str| m["blocks"].as_array().unwrap().iter().any(|b| b["os"] == os);
    assert!(blocked("android") && blocked(""));
    assert!(m["platforms"].as_array().unwrap().iter().all(|p| !blocked(p["os"].as_str().unwrap())));

    use craft_addin::Addin;
    let app = camcraft_addin::app::build();
    let commands: Vec<String> = app.commands().into_iter().map(|c| c.name).collect();
    for c in workspace().ribbon.iter().flat_map(|t| &t.groups).flat_map(|g| &g.commands) {
        assert!(commands.contains(&c.command), "{} is a command", c.command);
    }
    let requires: Vec<Value> = Addin::requires(&app).iter().map(|r| json!([r.name, r.major, r.minor])).collect();
    for r in m["requires"].as_array().unwrap().iter().filter(|r| r["name"] != "core") {
        assert!(requires.contains(&json!([r["name"], r["major"], r["minor"]])), "{r}");
    }
}

/// Every stage has whole panels that say "Demo", and pressing through them starts and writes nothing.
#[test]
fn the_demo_fills_the_panels_without_camcraft() {
    let mut b = Bench::new([Manner::default()]);
    b.state.switch_demo(&b.glass).unwrap();
    for (stage, id, _) in STAGES {
        b.state.input(&b.glass, ui::DEMO_STAGE, &json!({"set": {"choice": [id]}}), "commit");
        assert_eq!(b.state.demo(), Some(*stage));
        assert_eq!(b.glass.shown.borrow().is_some(), stage.draws(), "{id}");
        assert!(b.panel(ui::JOB).contains(NOTICE));
        b.panels_are_sound();
    }
    for node in [ui::IMPORT, ui::CHOOSE_MACHINE, ui::STOCK, ui::FIND_TOOL, ui::POCKET, ui::VERIFY, ui::SAVE, ui::POST] {
        b.press(node);
    }
    b.go();
    assert_eq!(b.state.demo(), Some(Stage::Posted));
    assert!(b.log.names().is_empty() && !b.output().exists());
    b.press(ui::DEMO_LEAVE);
    assert!(b.state.demo().is_none() && !b.state.job.is_started() && b.glass.shown.borrow().is_none());

    b.state.import(&b.glass, FileParam::default()).unwrap();
    assert!(text(&b.state.switch_demo(&b.glass).unwrap_err()).contains("There is a job"), "it never takes a real job's place");
}

/// A PC without CamCraft: the panel says so before anything is pressed, and every step says the same.
#[test]
fn without_camcraft_the_panel_and_every_step_say_so() {
    struct Nobody;
    impl Connector for Nobody {
        fn connect(&mut self, setting: Option<&std::path::Path>) -> Result<(Link, String), Trouble> {
            Err(self.absent(setting).unwrap())
        }
        fn absent(&self, setting: Option<&std::path::Path>) -> Option<Trouble> {
            find(setting, &Places { os: "windows".into(), ..Places::default() }).err()
        }
    }
    let mut b = Bench::new([Manner::default()]);
    b.state = State::new(Box::new(Nobody), Box::new(TypedPaths::default()), &b.dir.join("data"));
    let says = "CamCraft 0.34 or newer isn't installed on this PC";
    let panel = b.panel(ui::JOB);
    for part in [says, RELEASES, ui::DEMO_SHOW, ui::PROGRAM] {
        assert!(panel.contains(part), "{part}");
    }
    assert!(!panel.contains("Next: "));
    b.press(ui::GET_CAMCRAFT);
    assert!(b.glass.pages.borrow().is_empty(), "not without the person's own click");
    b.state.person_clicks = true;
    b.press(ui::GET_CAMCRAFT);
    assert_eq!(*b.glass.pages.borrow(), [RELEASES]);

    let (s, glass) = (&mut b.state, &b.glass);
    let steps = [
        s.open_new_job(glass),
        s.open_restart(glass),
        s.import(glass, FileParam::default()),
        s.open_machine(glass),
        s.stock(glass, StockParams::default()),
        s.tool(glass, ToolParams::default()),
        s.pocket(glass),
        s.generate(glass),
        s.show_path(glass),
        s.verify(glass),
        s.save(glass, FileParam::default()),
        s.open_post(glass, FileParam::default()),
    ];
    for (i, step) in steps.iter().enumerate() {
        assert!(text(step.as_ref().unwrap_err()).contains(says), "step {i}");
    }
    assert!(b.state.confirm().is_none() && b.panel(ui::CHECKS).contains(says));
    b.panels_are_sound();
    b.press(ui::DEMO_SHOW);
    assert!(b.state.demo().is_some() && !b.panel(ui::JOB).contains(says));
    b.panels_are_sound();
}

/// The left panel shows the fields the next step needs, or those of the row picked in the tree.
#[test]
fn the_job_tree_opens_the_fields_of_a_row() {
    let mut b = Bench::new([Manner::default()]);
    assert!(b.panel(ui::JOB).contains(ui::IMPORT) && !b.panel(ui::JOB).contains(ui::DIAMETER));
    let pick = json!({"select": {"ids": ["camcraft.job/tree/tools"], "mode": "replace"}});
    b.state.input(&b.glass, "camcraft.job/tree", &pick, "commit");
    assert!(b.panel(ui::JOB).contains(ui::DIAMETER) && !b.panel(ui::JOB).contains(ui::IMPORT));
    b.panels_are_sound();
    b.state.import(&b.glass, FileParam::default()).unwrap();
    assert!(b.panel(ui::JOB).contains(ui::CHOOSE_MACHINE), "a step done goes on to the next");
}
