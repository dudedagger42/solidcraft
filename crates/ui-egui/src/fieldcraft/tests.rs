//! The workspace as a person uses it, in the real window drawn off the screen.
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cad_values::Vec3;
use serde_json::{Value, json};
use solidcraft_engine::geom::Vec3Geom as _;

use super::*;
use crate::gpu::EguiFixture;
use crate::scenario::{Harness, rect_of};

const SIZE: [u32; 2] = [1600, 1000];

/// The solver's process: this test program again, running this alone ([`panel`]).
#[test]
#[ignore = "started by the other tests as their solver"]
fn the_worker() {
    std::process::exit(solidcraft_fieldcraft::worker::run());
}

fn paint(gpu: &mut EguiFixture, h: &mut Harness, events: Vec<egui::Event>) -> image::RgbaImage {
    let pixels = gpu.frame(&h.ctx, events, |ui| {
        h.app.logic(ui.ctx());
        h.app.ui(ui);
    });
    assert!(gpu.viewport_callbacks > 0, "the 3D view is drawn");
    image::RgbaImage::from_raw(SIZE[0], SIZE[1], pixels).unwrap()
}

/// A few frames, then the picture, kept as `name` in the folder `FIELDCRAFT_PICTURES` when it is set.
fn picture(gpu: &mut EguiFixture, h: &mut Harness, name: &str) -> image::RgbaImage {
    for _ in 0..6 {
        paint(gpu, h, Vec::new());
    }
    let picture = paint(gpu, h, Vec::new());
    if let Some(dir) = std::env::var_os("FIELDCRAFT_PICTURES").map(PathBuf::from) {
        std::fs::create_dir_all(&dir).unwrap();
        picture.save(dir.join(format!("{name}.png"))).unwrap();
    }
    picture
}

fn click(gpu: &mut EguiFixture, h: &mut Harness, target: &str) {
    let pos = rect_of(target).unwrap_or_else(|| panic!("{target} is drawn")).center();
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    for event in [egui::Event::PointerMoved(pos), button(true), button(false)] {
        paint(gpu, h, vec![event]);
    }
}

/// How far apart the colours of the two ends of the bar's top are in `picture`.
fn ends_apart(h: &Harness, picture: &image::RgbaImage, ends: [Vec3; 2]) -> i32 {
    let projection = crate::viewport::projection(&h.app, h.app.viewport.rect.unwrap());
    let [a, b] = ends.map(|p| {
        let at = projection.to_screen(p).unwrap();
        assert!(projection.rect.contains(at) && !crate::shell::covered(&h.app, at), "{p:?} at {at:?} can be seen");
        picture.get_pixel(at.x as u32, at.y as u32).0
    });
    (0..3).map(|k| (i32::from(a[k]) - i32::from(b[k])).abs()).sum()
}

/// A box held at one end and pressed down at the other: Solve is pressed, the stress colours the
/// box from its held end on, and another force takes the old colours away.
#[test]
fn a_solved_box_shows_its_stress_in_the_view() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 100, "width": 20, "height": 20, "body_name": "Bar"})).unwrap();
    enter(&mut h.app).unwrap();
    h.call("ui.view", json!({"view": "home"}));
    h.settle();
    h.ctx = egui::Context::default();
    crate::fonts::setup_bundled_fonts(&h.ctx);
    solidcraft_theme::apply(&h.ctx);
    let Some(mut gpu) = EguiFixture::new(&mut h.app, SIZE) else { return };
    paint(&mut gpu, &mut h, Vec::new());

    let mesh = h.app.session.world_state().unwrap().body("Bar").unwrap().mesh();
    let (low, high) = mesh.positions.iter().fold((mesh.positions[0], mesh.positions[0]), |(low, high), p| (low.min(*p), high.max(*p)));
    let end = |sign: f64| {
        let on = mesh.triangles.iter().position(|t| mesh.normals[t[0] as usize].x * sign > 0.9).unwrap();
        let design = h.app.fieldcraft.handed.as_ref().unwrap().design.as_ref().unwrap();
        design.body("Bar").unwrap().faces()[mesh.tri_face[on] as usize].name.clone()
    };
    let (fixed, loaded) = (end(-1.0), end(1.0));
    let force = |z: i32| json!({"body": "Bar", "fixed": fixed, "loaded": loaded, "force": [0, 0, z], "size": 5});
    h.app.fieldcraft.panel.fill(force(-1000));
    let along = |share: f64| Vec3::new(low.x + share * (high.x - low.x), (low.y + high.y) / 2.0, high.z);
    let ends = [along(0.1), along(0.9)];

    let before = picture(&mut gpu, &mut h, "1-set-up");
    assert_eq!((key(&h.app), legend(&h.app).is_some()), (0, false));
    let plain = ends_apart(&h, &before, ends);
    assert!(plain < 30, "one colour before: {plain}");

    click(&mut gpu, &mut h, "fieldcraft:solve");
    let started = Instant::now();
    while key(&h.app) == 0 {
        assert!(started.elapsed() < Duration::from_secs(120), "{}", h.app.fieldcraft.panel.state());
        std::thread::sleep(Duration::from_millis(20));
        paint(&mut gpu, &mut h, Vec::new());
    }
    let after = picture(&mut gpu, &mut h, "2-solved");
    assert!(legend(&h.app).is_some_and(|l| l.key.len() == 3));
    let coloured = ends_apart(&h, &after, ends);
    assert!(coloured > plain + 60, "the held end is stressed, the pressed one is not: {plain}, then {coloured}");

    h.app.fieldcraft.panel.fill(force(-2000));
    let changed = picture(&mut gpu, &mut h, "3-other-force");
    assert_eq!((key(&h.app), legend(&h.app).is_some()), (0, false), "colours of another force");
    let plain = ends_apart(&h, &changed, ends);
    assert!(plain < 30, "one colour again: {plain}");
}

/// Sends a command as a client of the control channel does (MCP, the command line) and draws frames
/// until its answer is there.
fn call(h: &mut Harness, command: &str, params: Value) -> Result<Value, String> {
    let (request, reply) = solidcraft_control::ControlRequest::new("engine.execute", json!({"command": command, "params": params}));
    let ctx = h.ctx.clone();
    if let Some(request) = crate::built_in_tools::intercept(&mut h.app, &ctx, request, true) {
        h.app.run_control(&ctx, request);
    }
    let started = Instant::now();
    loop {
        if let Ok(reply) = reply.try_recv() {
            return if reply["ok"] == true { Ok(reply["result"].clone()) } else { Err(reply["error"].as_str().unwrap_or_default().to_owned()) };
        }
        assert!(started.elapsed() < Duration::from_secs(120), "{command}: {}", h.app.fieldcraft.panel.state());
        std::thread::sleep(Duration::from_millis(10));
        crate::built_in_tools::poll(&mut h.app, &ctx);
    }
}

/// An agent's whole job without a person: it finds the simulations, builds a bar, finds its end faces
/// by name, solves and reads the numbers; it is told in words what is wrong; and what it did is what
/// the panel shows.
#[test]
fn an_agent_solves_a_bar_and_reads_the_numbers() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    let listed = call(&mut h, "fieldcraft.simulations", json!({})).unwrap();
    let ids: Vec<&str> = listed["simulations"].as_array().unwrap().iter().filter_map(|s| s["simulation"].as_str()).collect();
    assert_eq!(ids, ["static_stress", "heat", "vibration"]);
    assert_eq!(call(&mut h, "fieldcraft.status", json!({})).unwrap()["simulation"], Value::Null);
    assert!(call(&mut h, "fieldcraft.results", json!({})).unwrap_err().contains("fieldcraft.solve"));

    h.app.run("solid.box", json!({"length": 100, "width": 20, "height": 20, "body_name": "Bar"})).unwrap();
    let faces = h.app.run("model.faces", json!({"body": "Bar"})).unwrap();
    let end = |sign: f64| {
        let is = |f: &&Value| f["plane_normal"][0].as_f64().is_some_and(|x| x * sign > 0.9);
        faces["faces"].as_array().unwrap().iter().find(is).unwrap_or_else(|| panic!("{faces}"))["name"].as_str().unwrap().to_owned()
    };
    let (fixed, loaded) = (end(-1.0), end(1.0));

    // What is missing or wrong is said.
    let set = call(&mut h, "fieldcraft.set", json!({"simulation": "static_stress", "setup": {"body": "Bar", "fixed": fixed}})).unwrap();
    assert!(set["ready"] == false && set["missing"].to_string().contains("Loaded face"), "{set}");
    assert!(call(&mut h, "fieldcraft.solve", json!({})).unwrap_err().contains("not ready"));
    assert!(call(&mut h, "fieldcraft.set", json!({"setup": {"colour": 1}})).unwrap_err().contains("no field colour"));
    let odd = |key: &str, value: Value| json!({"setup": {"loaded": loaded, "force": [1000, 0, 0], key: value}});
    for (params, word) in
        [(odd("loaded", json!("F9:gone")), "F9:gone"), (odd("force", json!([0, 0, 0])), "zero"), (odd("material", json!("Cheese")), "aterial")]
    {
        let why = call(&mut h, "fieldcraft.solve", params).unwrap_err();
        assert!(why.contains("not ready") && why.contains(word), "{why}");
    }

    let setup = json!({"loaded": loaded, "force": [1000, 0, 0], "material": "EN10025-S235", "size": 10});
    let solved = call(&mut h, "fieldcraft.solve", json!({"setup": setup})).unwrap();
    assert_eq!(solved["current"], true, "{solved}");
    let stretch = solved["max_displacement_mm"].as_f64().unwrap();
    assert!((stretch - 0.00119).abs() < 0.03 * 0.00119, "{solved}");
    let bar = h.app.session.world_state().unwrap().body("Bar").unwrap().mesh();
    let mean = |of: fn(&Vec3) -> f64| bar.positions.iter().map(of).sum::<f64>() / bar.positions.len() as f64;
    let on_top = [mean(|p| p.x), mean(|p| p.y), mean(|p| p.z) + 10.0];
    let read = call(&mut h, "fieldcraft.results", json!({"field": "stress", "points": [on_top]})).unwrap();
    let stress = read["points"]["values"][0]["value"].as_f64().unwrap();
    assert!((stress - 2.5).abs() < 0.02 * 2.5 && read["points"]["unit"] == "MPa", "{read}");

    // The colours are shown, and the result outlives a look at another workspace.
    assert!(call(&mut h, "fieldcraft.show", json!({"field": "displacement"})).unwrap()["shown"].as_str().unwrap().contains("mm"));
    assert_eq!(crate::workspace::current_workspace(&h.app), ID);
    crate::workspace::enter(&mut h.app, "design").unwrap();
    assert_eq!(call(&mut h, "fieldcraft.status", json!({})).unwrap()["result"]["current"], true);

    // Another design: the numbers are marked as those of the one before, and not shown on it.
    h.app.run("solid.box", json!({"length": 5, "width": 5, "height": 5, "corner": [0, 80, 0], "body_name": "Other"})).unwrap();
    let old = call(&mut h, "fieldcraft.results", json!({})).unwrap();
    assert!(old["current"] == false && old["warning"].is_string(), "{old}");
    assert!(call(&mut h, "fieldcraft.show", json!({})).unwrap_err().contains("solve again"));

    // Turned off, it keeps the setup alone.
    h.app.preferences.built_in_tools.insert(ID.to_owned(), false);
    let ctx = h.ctx.clone();
    show(&mut h.app, &ctx);
    assert!(h.app.fieldcraft.handed.is_none() && !h.app.fieldcraft.panel.busy());
    assert!(call(&mut h, "fieldcraft.status", json!({})).unwrap_err().contains("turned off"));
}
