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

type Colour = [u8; 4];

/// The colours of `picture` at these points of the part.
fn colours_at<const N: usize>(h: &Harness, picture: &image::RgbaImage, points: [Vec3; N]) -> [Colour; N] {
    let projection = crate::viewport::projection(&h.app, h.app.viewport.rect.unwrap());
    points.map(|p| {
        let at = projection.to_screen(p).unwrap();
        assert!(projection.rect.contains(at) && !crate::shell::covered(&h.app, at), "{p:?} at {at:?} can be seen");
        picture.get_pixel(at.x as u32, at.y as u32).0
    })
}

/// How far apart two colours are, the three parts added up.
fn apart(a: Colour, b: Colour) -> i32 {
    (0..3).map(|k| (i32::from(a[k]) - i32::from(b[k])).abs()).sum()
}

/// How many points of the workspace's picture in the switcher are not of its background.
fn logo_points(picture: &image::RgbaImage) -> usize {
    let switcher = rect_of("ribbon:workspace").expect("the workspace switcher is drawn");
    // 30 wide, its middle 39 below the top: `ui_kit::app_bar::switcher`.
    let (left, top) = (switcher.center().x as u32 - 15, switcher.top() as u32 + 24);
    let ground = picture.get_pixel(left - 6, top).0;
    (0..30 * 30).filter(|i| apart(picture.get_pixel(left + i % 30, top + i / 30).0, ground) > 40).count()
}

/// A box held at one end and pressed down at the other: Solve is pressed, the stress colours the
/// box from its held end on, and another force takes the old colours away.
#[test]
fn a_solved_box_shows_its_stress_in_the_view() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 100, "width": 20, "height": 20, "body_name": "Bar"})).unwrap();
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.call("ui.view", json!({"view": "home"}));
    h.settle();
    h.ctx = egui::Context::default();
    crate::fonts::setup_bundled_fonts(&h.ctx);
    solidcraft_theme::apply(&h.ctx);
    // The fixture's clock stands still: what fades in would stay at its first, faint step.
    h.ctx.global_style_mut(|style| style.animation_time = 0.0);
    // They were uploaded in the context before; the app has one for as long as it runs.
    crate::built_in_tools::forget_logos(&mut h.app);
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
    let force = |z: i32| json!({"body": "Bar", "fixed": fixed, "loaded": loaded, "force": [0, 0, z]});
    h.app.fieldcraft.panel.fill(force(-1000));
    let along = |share: f64| Vec3::new(low.x + share * (high.x - low.x), (low.y + high.y) / 2.0, high.z);
    let ends = [along(0.1), along(0.9)];
    let pressed = Vec3::new(high.x, (low.y + high.y) / 2.0, (low.z + high.z) / 2.0);

    let before = picture(&mut gpu, &mut h, "1-set-up");
    // Its own ribbon with its logo, and none of the design's tabs, browser or history.
    let drawn = |target: &str| rect_of(target).is_some();
    for target in ["tool:tab:Study", "tool:tab:Results", "fieldcraft:check:heat", "fieldcraft:face:supports", "fieldcraft:face:loads"] {
        assert!(drawn(target), "{target}");
    }
    assert!(crate::toolbar::builtin_ribbon_tabs(&h.app).is_empty() && crate::built_in_tools::active_logo(&h.app).is_some());
    assert!(drawn("fieldcraft:logo"), "the logo is in the panel");
    assert!(!drawn("fieldcraft:highest"), "that is on the other tab");
    assert_eq!((key(&h.app), legend(&h.app).is_some()), (0, false));
    assert!(logo_points(&before) > 100, "the logo is in the switcher: {} points", logo_points(&before));
    // The top as the light leaves it, without a result: what it is compared with from here on.
    let plain = colours_at(&h, &before, ends);
    let is_plain = |colours: [Colour; 2]| plain.iter().zip(colours).all(|(plain, now)| apart(*plain, now) < 10);

    // The pointer on a face's field lights that face up in the view, and only that long.
    let point_at = |gpu: &mut EguiFixture, h: &mut Harness, pos: egui::Pos2| paint(gpu, h, vec![egui::Event::PointerMoved(pos)]);
    let unlit = colours_at(&h, &before, [pressed]);
    point_at(&mut gpu, &mut h, rect_of("fieldcraft:row:loads:0").unwrap().left_center() + egui::vec2(10.0, 0.0));
    let lit = picture(&mut gpu, &mut h, "1b-face-lit");
    assert_eq!(super::lit(&h.app).len(), 1);
    assert!(apart(colours_at(&h, &lit, [pressed])[0], unlit[0]) > 20, "the pressed end is lit");
    assert!(is_plain(colours_at(&h, &lit, ends)), "the top is not");
    point_at(&mut gpu, &mut h, egui::pos2(800.0, 20.0));
    let left = picture(&mut gpu, &mut h, "1c-face-left");
    assert!(super::lit(&h.app).is_empty() && apart(colours_at(&h, &left, [pressed])[0], unlit[0]) < 10);

    click(&mut gpu, &mut h, "fieldcraft:ribbon:solve");
    let started = Instant::now();
    while key(&h.app) == 0 {
        assert!(started.elapsed() < Duration::from_secs(120), "{}", h.app.fieldcraft.panel.state());
        std::thread::sleep(Duration::from_millis(20));
        paint(&mut gpu, &mut h, Vec::new());
    }
    let after = picture(&mut gpu, &mut h, "2-solved");
    let scale = legend(&h.app).unwrap();
    assert_eq!(scale.key.len(), 5);
    let (at, highest) = (rect_of("fieldcraft:legend").expect("the scale is drawn"), scale.key[0].colour.to_array());
    let swatch = (at.top() as u32..at.bottom() as u32)
        .flat_map(|y| (at.left() as u32..at.right() as u32).map(move |x| (x, y)))
        .filter(|&(x, y)| apart(after.get_pixel(x, y).0, highest) < 12)
        .count();
    assert!(swatch > 20, "the highest value's colour is in the scale: {swatch} points");
    let coloured = colours_at(&h, &after, ends);
    assert!((0..2).all(|end| apart(coloured[end], plain[end]) > 60), "coloured: {plain:?}, then {coloured:?}");
    let (then, now) = (apart(plain[0], plain[1]), apart(coloured[0], coloured[1]));
    assert!(now > then + 60, "the held end is stressed, the pressed one is not: {then}, then {now}");

    // The pressed face selected: the colours stay on it.
    let shown = colours_at(&h, &after, [pressed]);
    let index = mesh.triangles.iter().position(|t| mesh.normals[t[0] as usize].x > 0.9).map(|on| mesh.tri_face[on] as usize).unwrap();
    h.app.session.selection = vec![Sel::Face { body: "Bar".into(), index, point: pressed }];
    // Not clicked there: no ring with a value is in the way.
    h.app.fieldcraft.selected = h.app.session.selection.clone();
    let selected = picture(&mut gpu, &mut h, "2b-selected");
    assert!(apart(colours_at(&h, &selected, [pressed])[0], shown[0]) < 10, "no fill over the result");
    h.app.session.selection.clear();

    // The results' tab came up by itself. The colours go and come back, and the highest place is marked.
    click(&mut gpu, &mut h, "fieldcraft:colours");
    let bare = picture(&mut gpu, &mut h, "3-no-colours");
    assert!(key(&h.app) == 0 && is_plain(colours_at(&h, &bare, ends)), "as before the solve");
    click(&mut gpu, &mut h, "fieldcraft:colours");
    // The other colours: on the part as in the key, and back.
    click(&mut gpu, &mut h, "fieldcraft:rainbow");
    let rainbow = picture(&mut gpu, &mut h, "3b-rainbow");
    let other = legend(&h.app).unwrap();
    assert!(other.key.len() == 5 && other.key.iter().zip(&scale.key).all(|(now, then)| now.colour != then.colour && now.value == then.value));
    let now = colours_at(&h, &rainbow, ends);
    assert!((0..2).all(|end| apart(now[end], coloured[end]) > 40), "{coloured:?}, then {now:?}");
    click(&mut gpu, &mut h, "fieldcraft:rainbow");
    click(&mut gpu, &mut h, "fieldcraft:highest");
    let marked = picture(&mut gpu, &mut h, "4-highest");
    assert!(key(&h.app) != 0 && marked != after, "the mark is drawn");

    h.app.fieldcraft.panel.fill(force(-2000));
    let changed = picture(&mut gpu, &mut h, "5-other-force");
    assert_eq!((key(&h.app), legend(&h.app).is_some()), (0, false), "colours of another force");
    assert!(is_plain(colours_at(&h, &changed, ends)), "as before the solve again");
}

/// The panel says which face is set in words, shows it, takes it out and takes the next one clicked;
/// and the detail says how large its cells are.
#[test]
fn the_panel_names_faces_and_sizes_in_words() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 100, "width": 20, "height": 20, "body_name": "Bar"})).unwrap();
    let magnifier = || crate::scenario::handle_at("browser:magnifier").is_some();
    h.frames(3);
    assert!(magnifier(), "in the Browser's head");
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(3);
    assert!(!magnifier(), "there is nothing to search in this panel");
    let mesh = h.app.session.world_state().unwrap().body("Bar").unwrap().mesh();
    let end = |sign: f64| {
        let on = mesh.triangles.iter().position(|t| mesh.normals[t[0] as usize].x * sign > 0.9).unwrap();
        mesh.tri_face[on] as usize
    };
    let (left, right) = (end(-1.0), end(1.0));
    let name = |h: &Harness, index: usize| {
        h.app.fieldcraft.handed.as_ref().unwrap().design.as_ref().unwrap().body("Bar").unwrap().faces()[index].name.clone()
    };
    let press = |h: &mut Harness, target: &str| {
        h.step(&json!({"click": {"handle": target}})).unwrap();
        h.frames(2);
    };
    let setup = |h: &Harness, key: &str| h.app.fieldcraft.panel.study().unwrap().setup.get(key).cloned();
    let select = |h: &mut Harness, index: usize| {
        h.app.session.selection = vec![Sel::Face { body: "Bar".into(), index, point: Vec3::ZERO }];
        h.frames(2);
    };

    let held = |h: &Harness, index: usize| Some(json!([{"kind": "fixed", "faces": [name(h, index)]}]));
    let pushed = |h: &Harness, index: usize| Some(json!([{"kind": "force", "faces": [name(h, index)]}]));
    // With nothing selected the field waits for the next face; with one selected it takes that.
    assert!(h.widget("None yet").is_some());
    press(&mut h, "fieldcraft:setup:supports");
    assert!(h.widget("Click a face").is_some() && setup(&h, "supports").is_none());
    select(&mut h, left);
    assert_eq!(setup(&h, "supports"), held(&h, left));
    select(&mut h, right);
    assert_eq!(setup(&h, "supports"), held(&h, left), "it waits no more");
    press(&mut h, "fieldcraft:setup:loads");
    assert_eq!(setup(&h, "loads"), pushed(&h, right));
    assert!(h.widget("Fixed 1 · Left end of Bar").is_some() && h.widget("Force 1 · Force: required · Right end of Bar").is_some());

    // A click shows the face; its x takes it out and nothing is selected.
    press(&mut h, "fieldcraft:row:supports:0");
    press(&mut h, "fieldcraft:setup:supports");
    assert!(matches!(h.app.session.selection.as_slice(), [Sel::Face { index, .. }] if *index == left));
    assert_eq!(setup(&h, "loads"), pushed(&h, right));
    press(&mut h, "fieldcraft:setup:supports:remove");
    assert_eq!(setup(&h, "supports"), Some(json!([{"kind": "fixed"}])));
    assert!(h.app.session.selection.is_empty());

    // A twentieth of the diagonal; a size of one's own takes its place.
    assert!(h.widget("≈ 5.2 mm").is_some());
    h.app.fieldcraft.panel.fill(json!({"detail": "fine"}));
    h.frames(2);
    assert!(h.widget("≈ 3.5 mm").is_some());
    h.app.fieldcraft.panel.fill(json!({"size": 4}));
    h.frames(2);
    assert!(rect_of("fieldcraft:detail:size").is_none());
}

/// More faces and more loads by their buttons, each load with a force of its own, and out again by
/// their x. A row says in one line what it is and where, or what it still needs; a click opens it.
/// A face in use is not taken a second time, and the panel says it is a quick check.
#[test]
fn the_panel_adds_and_removes_rows() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 100, "width": 20, "height": 20, "body_name": "Bar"})).unwrap();
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(3);
    assert!(h.widget("Static Stress · Quick check").is_some());
    let name = |h: &Harness, index: usize| {
        h.app.fieldcraft.handed.as_ref().unwrap().design.as_ref().unwrap().body("Bar").unwrap().faces()[index].name.clone()
    };
    let faces: Vec<String> = (0..4).map(|index| name(&h, index)).collect();
    let press = |h: &mut Harness, target: &str| {
        h.step(&json!({"click": {"handle": target}})).unwrap();
        h.frames(2);
    };
    let select = |h: &mut Harness, indices: &[usize]| {
        h.app.session.selection = indices.iter().map(|index| Sel::Face { body: "Bar".into(), index: *index, point: Vec3::ZERO }).collect();
        h.frames(2);
    };
    let setup = |h: &Harness, key: &str| h.app.fieldcraft.panel.study().unwrap().setup.get(key).cloned().unwrap_or_default();

    // Two held faces: one by a click on the open field, one by the button.
    press(&mut h, "fieldcraft:setup:supports");
    select(&mut h, &[0]);
    press(&mut h, "fieldcraft:add-face:supports:0");
    assert!(h.widget("Click a face").is_some(), "the face selected is in use: it waits for another");
    select(&mut h, &[1]);
    assert_eq!(setup(&h, "supports"), json!([{"kind": "fixed", "faces": [faces[0], faces[1]]}]));

    // Two loads, each with a force of its own.
    select(&mut h, &[2]);
    press(&mut h, "fieldcraft:setup:loads");
    h.app.fieldcraft.panel.fill(json!({"force": [0, 0, -100]}));
    select(&mut h, &[3]);
    press(&mut h, "fieldcraft:add:loads");
    let first = json!({"kind": "force", "faces": [faces[2]], "force": [0, 0, -100]});
    assert_eq!(setup(&h, "loads"), json!([first, {"kind": "force", "faces": [faces[3]]}]));
    h.frames(2);
    // The one just begun is open, the others say in a line what they are.
    let drawn = |target: &str| rect_of(target).is_some();
    assert!(drawn("fieldcraft:setup:loads:1:0") && !drawn("fieldcraft:setup:loads") && !drawn("fieldcraft:setup:supports"));
    let said = |h: &Harness, words: &str| assert!(h.widget(words).is_some(), "{words}");
    said(&h, "Fixed 1 · 2 faces of Bar");
    let place = |h: &Harness, index: usize| {
        let design = h.app.fieldcraft.handed.as_ref().unwrap().design.clone().unwrap();
        faces::whereabouts(&mut faces::Known::default(), &design, &faces::view(&h.app), "Bar", &[name(h, index)])
    };
    let (third, fourth) = (place(&h, 2), place(&h, 3));
    said(&h, &format!("Force 1 · 100 N, −Z · {third}"));
    said(&h, &format!("Force 2 · Force: required · {fourth}"));

    // A click opens a row, folds the other one and selects its faces. A name of one's own is shown.
    press(&mut h, "fieldcraft:row:loads:0");
    assert!(drawn("fieldcraft:setup:loads") && !drawn("fieldcraft:setup:loads:1:0"));
    assert!(matches!(h.app.session.selection.as_slice(), [Sel::Face { index: 2, .. }]));
    h.app.fieldcraft.panel.fill(json!({"loads": [{"kind": "pressure", "faces": [faces[2]], "pressure": 0.5, "name": "Oil"}, {"kind": "force"}]}));
    h.frames(2);
    said(&h, &format!("Oil · 0.5 MPa · {third}"));
    said(&h, "Force 1 · Force: required · Click a face");
    h.app.fieldcraft.panel.fill(json!({"loads": [first]}));
    h.frames(2);

    // A new one waits for a face at once; its x takes it away again.
    press(&mut h, "fieldcraft:add:loads");
    said(&h, "Click a face");
    press(&mut h, "fieldcraft:row:loads:1:remove");
    assert!(setup(&h, "loads") == json!([first]) && !drawn("fieldcraft:row:loads:1"));
    // The force stays when its face goes.
    press(&mut h, "fieldcraft:row:loads:0");
    press(&mut h, "fieldcraft:setup:loads:remove");
    assert_eq!(setup(&h, "loads"), json!([{"kind": "force", "force": [0, 0, -100]}]));
    press(&mut h, "fieldcraft:row:supports:0");
    press(&mut h, "fieldcraft:setup:supports:0:1:remove");
    assert_eq!(setup(&h, "supports"), json!([{"kind": "fixed", "faces": [faces[0]]}]));

    // What holds the part stays for another simulation of it.
    h.app.fieldcraft.panel.pick(solidcraft_fieldcraft::find("vibration").unwrap());
    h.frames(1);
    assert_eq!(setup(&h, "supports"), json!([{"kind": "fixed", "faces": [faces[0]]}]));
}

/// A face that has its place is never taken a second time, whichever way another field is activated:
/// the face picked last is still selected then. The view shows the faces of the row that is active.
#[test]
fn another_field_never_takes_the_face_just_picked() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 100, "width": 20, "height": 20, "body_name": "Bar"})).unwrap();
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(3);
    let press = |h: &mut Harness, target: &str| {
        h.step(&json!({"click": {"handle": target}})).unwrap();
        h.frames(2);
    };
    let select = |h: &mut Harness, index: usize| {
        h.app.session.selection = vec![Sel::Face { body: "Bar".into(), index, point: Vec3::ZERO }];
        h.frames(2);
    };
    let ribbon = |h: &mut Harness, id: &str| {
        let ctx = h.ctx.clone();
        (ribbon::WINDOW.press)(&mut h.app, id, &ctx);
        h.frames(2);
    };
    let selected = |h: &Harness| -> Vec<usize> {
        h.app.session.selection.iter().filter_map(|sel| if let Sel::Face { index, .. } = sel { Some(*index) } else { None }).collect()
    };
    // How many faces each row of a list has.
    let counts = |h: &Harness, key: &str| -> Vec<usize> {
        let rows = h.app.fieldcraft.panel.study().unwrap().setup.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        rows.iter().map(|row| row["faces"].as_array().map_or(0, Vec::len)).collect()
    };

    press(&mut h, "fieldcraft:setup:supports");
    select(&mut h, 0);
    assert_eq!((counts(&h, "supports"), selected(&h)), (vec![1], vec![0]));
    // The load's field, with the held face still selected: it waits, and nothing is selected.
    press(&mut h, "fieldcraft:setup:loads");
    assert_eq!((counts(&h, "loads"), selected(&h)), (vec![], vec![]));
    // That face clicked all the same: it stays where it is, and the panel says so.
    select(&mut h, 0);
    assert_eq!((counts(&h, "supports"), counts(&h, "loads"), selected(&h)), (vec![1], vec![], vec![]));
    assert!(h.widget("That face is already in Fixed 1. Click another one.").is_some());
    select(&mut h, 1);
    assert_eq!((counts(&h, "loads"), selected(&h)), (vec![1], vec![1]));
    assert!(h.widget("That face is already in Fixed 1. Click another one.").is_none());

    // By the ribbon and by both lists' buttons, with the loaded face selected.
    for (way, by_ribbon) in
        [("fieldcraft:face:supports", true), ("fieldcraft:face:loads", true), ("fieldcraft:add:supports", false), ("fieldcraft:add:loads", false)]
    {
        h.app.session.selection = vec![Sel::Face { body: "Bar".into(), index: 1, point: Vec3::ZERO }];
        if by_ribbon {
            ribbon(&mut h, way)
        } else {
            press(&mut h, way)
        }
        assert_eq!((counts(&h, "supports"), counts(&h, "loads"), selected(&h)), (vec![1], vec![1], vec![]), "{way}");
        // The row that waits is folded, or the next round would end waiting.
        let row = if way.ends_with("supports") { "fieldcraft:row:supports:1" } else { "fieldcraft:row:loads:1" };
        press(&mut h, row);
    }

    // Another face for a row: the view shows those it has. Opening a row shows its own, or waits.
    press(&mut h, "fieldcraft:row:supports:0");
    press(&mut h, "fieldcraft:add-face:supports:0");
    assert_eq!(selected(&h), [0]);
    select(&mut h, 1);
    assert_eq!((counts(&h, "supports"), selected(&h)), (vec![1], vec![0]));
    select(&mut h, 2);
    assert_eq!((counts(&h, "supports"), selected(&h)), (vec![2], vec![0, 2]));
    press(&mut h, "fieldcraft:row:loads:0");
    assert_eq!(selected(&h), [1]);
    press(&mut h, "fieldcraft:setup:loads:remove");
    press(&mut h, "fieldcraft:row:supports:0");
    press(&mut h, "fieldcraft:row:loads:0");
    assert_eq!((counts(&h, "loads"), selected(&h)), (vec![0], vec![]));
    select(&mut h, 3);
    assert_eq!((counts(&h, "supports"), counts(&h, "loads")), (vec![2], vec![1]));
}

/// Each open design has its own study and result: another one with a body of the same name begins
/// empty, and the first one is as it was left, its result still its own. A closed design's study goes.
#[test]
fn every_open_design_has_its_own_study() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    let bar = |h: &mut Harness| h.app.run("solid.box", json!({"length": 100, "width": 20, "height": 20, "body_name": "Bar"})).unwrap();
    bar(&mut h);
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(3);
    let names: Vec<String> = {
        let design = h.app.fieldcraft.handed.as_ref().unwrap().design.clone().unwrap();
        design.body("Bar").unwrap().faces().iter().map(|face| face.name.clone()).collect()
    };
    h.app.fieldcraft.panel.fill(json!({"body": "Bar", "fixed": names[0], "loaded": names[1], "force": [0, 0, -5]}));
    h.frames(2);
    let mesh = h.app.session.world_state().unwrap().body("Bar").unwrap().mesh();
    let design = h.app.fieldcraft.handed.as_ref().unwrap().design.clone().unwrap();
    h.app.fieldcraft.panel.solved_as(along_x(&mesh), &design);
    h.frames(2);
    let setup = |h: &Harness| h.app.fieldcraft.panel.study().unwrap().setup.clone();
    let (first, colours) = (setup(&h), key(&h.app));
    assert!(colours != 0 && first.contains_key("loads"));
    // The numbers have their unit, and a click on the part says what is there.
    assert!(h.widget("Highest: 100.0 MPa").is_some() && h.widget("Lowest: 0 MPa").is_some());
    let corner = *mesh.positions.iter().max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    h.app.session.selection = vec![Sel::Face { body: "Bar".into(), index: 0, point: corner }];
    h.frames(2);
    let there = colours::with_unit(&along_x(&mesh).fields[0], corner.x);
    assert!(h.widget(&format!("Where you clicked: {there}")).is_some(), "{there}");
    h.app.session.selection.clear();

    crate::documents::new_tab(&mut h.app);
    bar(&mut h);
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(3);
    let second = setup(&h);
    assert!(!second.contains_key("loads") && !second.contains_key("supports"), "{second:?}");
    assert!(key(&h.app) == 0 && !h.app.fieldcraft.panel.busy(), "nothing is solved here");
    assert_eq!(second["body"], "Bar", "the only one there is");

    crate::documents::switch(&mut h.app, 0);
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(3);
    assert_eq!(setup(&h), first);
    assert!(key(&h.app) != 0, "its colours are back: nothing of it changed");
    assert_eq!(h.app.fieldcraft.others.len(), 1);

    // The first design's tab gets another document: the study of the one before goes with it.
    h.app.session = solidcraft_engine::Session::new_design("Other");
    h.frames(3);
    assert!(h.app.fieldcraft.others.len() == 1 && !setup(&h).contains_key("loads"));
}

/// A bar with a study on two of its faces, FieldCraft open, and the setup.
fn set_up(h: &mut Harness) -> serde_json::Map<String, Value> {
    h.app.home.open = false;
    h.app.run("solid.box", bar_of(100)).unwrap();
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(3);
    let design = h.app.fieldcraft.handed.as_ref().unwrap().design.clone().unwrap();
    let names: Vec<String> = design.body("Bar").unwrap().faces().iter().map(|face| face.name.clone()).collect();
    h.app.fieldcraft.panel.fill(json!({"body": "Bar", "fixed": names[0], "loaded": names[1], "force": [0, 0, -5]}));
    h.frames(2);
    h.app.fieldcraft.panel.study().unwrap().setup.clone()
}

fn bar_of(length: u32) -> Value {
    json!({"length": length, "width": 20, "height": 20, "body_name": "Bar"})
}

/// A design that comes to the front while FieldCraft is closed keeps its study and its result.
#[test]
fn a_study_waits_for_its_design_outside_fieldcraft() {
    crate::i18n::install();
    let mut h = Harness::new();
    let setup = set_up(&mut h);
    let mesh = h.app.session.world_state().unwrap().body("Bar").unwrap().mesh();
    let design = h.app.fieldcraft.handed.as_ref().unwrap().design.clone().unwrap();
    h.app.fieldcraft.panel.solved_as(along_x(&mesh), &design);
    h.frames(2);

    crate::documents::new_tab(&mut h.app);
    h.app.run("solid.box", bar_of(50)).unwrap();
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(3);
    crate::workspace::enter(&mut h.app, "design").unwrap();
    crate::documents::switch(&mut h.app, 0);
    h.frames(5);
    assert!(!h.app.fieldcraft.open, "FieldCraft is closed while the first design is shown");
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(3);
    assert_eq!(h.app.fieldcraft.panel.study().unwrap().setup, setup);
    assert!(key(&h.app) != 0, "its result is there");

    // Closed, it takes its study along.
    crate::workspace::enter(&mut h.app, "design").unwrap();
    crate::documents::switch(&mut h.app, 1);
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(2);
    assert_eq!(h.app.fieldcraft.others.len(), 1);
    crate::documents::close(&mut h.app, 0, true);
    h.frames(2);
    assert!(h.app.fieldcraft.others.is_empty(), "a closed design's study is kept");
}

/// What is set up while a design is rebuilt goes on with the rebuilt one, shown or behind another tab. The result
/// does not, and a face the rebuilt one has not is asked for again.
#[test]
fn a_setup_goes_on_with_the_rebuilt_design() {
    crate::i18n::install();
    let rebuilt = |command: &str, params: Value| {
        let mut session = solidcraft_engine::Session::new_design("Rebuilt");
        session.execute(command, &params).unwrap();
        session
    };
    let missing = |h: &Harness| {
        let design = h.app.fieldcraft.handed.as_ref().unwrap().design.clone().unwrap();
        h.app.fieldcraft.panel.study().unwrap().missing(&design)
    };
    for behind in [false, true] {
        let mut h = Harness::new();
        let setup = set_up(&mut h);
        let mesh = h.app.session.world_state().unwrap().body("Bar").unwrap().mesh();
        let design = h.app.fieldcraft.handed.as_ref().unwrap().design.clone().unwrap();
        h.app.fieldcraft.panel.solved_as(along_x(&mesh), &design);
        for (command, params, same) in
            [("solid.box", bar_of(100), true), ("solid.cylinder", json!({"radius": 10, "height": 20, "body_name": "Bar"}), false)]
        {
            let (before, tab) = (h.app.session.uid, h.app.docs.current_tab());
            h.app.session.provisional = true;
            let new = rebuilt(command, params);
            if behind {
                crate::documents::new_tab(&mut h.app);
                h.frames(2);
                assert!(crate::documents::replace_provisional_behind(&mut h.app, tab, new));
                h.frames(2);
                crate::documents::switch(&mut h.app, 0);
                crate::workspace::enter(&mut h.app, ID).unwrap();
            } else {
                assert!(crate::documents::replace_provisional(&mut h.app, new));
            }
            h.frames(3);
            assert_ne!(h.app.session.uid, before);
            let now = &h.app.fieldcraft.panel;
            assert_eq!(now.study().unwrap().setup["body"], "Bar");
            assert!(!now.busy() && key(&h.app) == 0, "the result of the old bodies is shown");
            if same {
                assert_eq!((&now.study().unwrap().setup, missing(&h)), (&setup, Vec::new()), "behind: {behind}");
            } else {
                assert!(!missing(&h).is_empty(), "a face that is gone is not missed");
            }
        }
    }
}

/// A face whose name does not follow the history is the same only where it is the same place: not its opposite.
#[test]
fn a_face_is_told_from_the_others_by_its_place() {
    crate::i18n::install();
    let mut h = Harness::new();
    set_up(&mut h);
    let design = h.app.fieldcraft.handed.as_ref().unwrap().design.clone().unwrap();
    let count = design.body("Bar").unwrap().faces().len();
    for (a, b) in (0..count).flat_map(|a| (0..count).map(move |b| (a, b))) {
        assert_eq!(faces::is_in_the_same_place((&design, a), (&design, b), "Bar"), a == b, "{a} {b}");
    }
}

/// What was wrong with the design goes once it is another one, and a result goes with its simulation.
#[test]
fn old_news_does_not_stay_in_the_panel() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 100, "width": 20, "height": 20, "body_name": "Bar"})).unwrap();
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(3);
    let design = |h: &Harness| h.app.fieldcraft.handed.as_ref().unwrap().design.clone().unwrap();
    h.app.fieldcraft.panel.fill(json!({"body": "Arm"}));
    let (now, ctx) = (design(&h), h.ctx.clone());
    h.app.fieldcraft.panel.ask_to_solve(&now, &ctx);
    h.frames(1);
    assert!(h.app.fieldcraft.panel.problem().is_some());
    h.app.run("solid.box", json!({"length": 5, "width": 5, "height": 5, "corner": [0, 80, 0], "body_name": "Arm"})).unwrap();
    h.frames(2);
    assert_eq!(h.app.fieldcraft.panel.problem(), None);

    let mesh = h.app.session.world_state().unwrap().body("Bar").unwrap().mesh();
    let now = design(&h);
    h.app.fieldcraft.panel.solved_as(along_x(&mesh), &now);
    h.app.fieldcraft.panel.pick(solidcraft_fieldcraft::find("airflow").unwrap());
    h.frames(1);
    assert!(!h.app.fieldcraft.panel.busy(), "the stress is no result of the airflow");
    // Air around a part has no faces to choose, and no empty group for them.
    let tabs = (ribbon::WINDOW.tabs)(&h.app);
    assert!(tabs.iter().flat_map(|tab| &tab.groups).all(|group| !group.buttons.is_empty()));
}

/// A result whose sign says which way has zero in the middle of its colours. It is in the panel's list
/// and not in the ribbon.
#[test]
fn a_signed_result_has_zero_in_the_middle_of_its_colours() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 100, "width": 20, "height": 20, "body_name": "Bar"})).unwrap();
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.app.fieldcraft.panel.fill(json!({"body": "Bar"}));
    h.frames(3);
    let design = h.app.fieldcraft.handed.as_ref().unwrap().design.clone().unwrap();
    let mut outcome = along_x(&h.app.session.world_state().unwrap().body("Bar").unwrap().mesh());
    let mut signed = outcome.fields[0].clone();
    (signed.id, signed.more, signed.signed) = ("stress_xx".into(), true, true);
    (signed.lowest.value, signed.highest.value) = (-100.0, 40.0);
    outcome.fields.push(signed);
    h.app.fieldcraft.panel.solved_as(outcome, &design);
    h.frames(2);
    let scale = |h: &Harness| match colours::mode(&h.app) {
        Some(solidcraft_viewport::AnalysisMode::Result { low, high, ramp }) => (low, high, ramp),
        _ => panic!("no result is shown"),
    };
    assert_eq!(scale(&h), (0.0, 100.0, solidcraft_color::RESULT_EVEN));
    h.app.fieldcraft.panel.show_field_called("stress_xx");
    h.frames(2);
    assert_eq!(scale(&h), (-100.0, 100.0, solidcraft_color::RESULT_SIGNED));
    let key: Vec<String> = colours::legend(&h.app).unwrap().key.into_iter().map(|row| row.value).collect();
    assert_eq!(key[2], "0", "{key:?}");
    let tabs = (ribbon::WINDOW.tabs)(&h.app);
    let ids: Vec<&str> = tabs.iter().flat_map(|tab| &tab.groups).flat_map(|group| &group.buttons).map(|b| b.id.as_str()).collect();
    assert!(ids.contains(&"fieldcraft:field:stress") && !ids.contains(&"fieldcraft:field:stress_xx"), "{ids:?}");
}

/// A result on the body with this mesh that grows along X.
fn along_x(mesh: &solidcraft_engine::geom::Mesh) -> solidcraft_fieldcraft::Outcome {
    let reading = |value| solidcraft_fieldcraft::Reading { value, at: [0.0; 3] };
    solidcraft_fieldcraft::Outcome {
        body: "Bar".into(),
        positions: mesh.positions.iter().map(|p| [p.x, p.y, p.z]).collect(),
        triangles: mesh.triangles.clone(),
        faces: mesh.tri_face.clone(),
        fields: vec![solidcraft_fieldcraft::FieldValues {
            id: "stress".into(),
            title: "Stress [MPa]".into(),
            unit: Some("MPa".into()),
            more: false,
            signed: false,
            values: mesh.positions.iter().map(|p| Some(p.x as f32)).collect(),
            lowest: reading(0.0),
            highest: reading(100.0),
        }],
        numbers: Vec::new(),
        note: None,
        warnings: Vec::new(),
    }
}

/// Faces picked, pointed at or lit from the panel are outlined while a result is shown, so its colours
/// can be read there; without one they are filled as everywhere.
#[test]
fn a_picked_face_keeps_the_colours_of_the_result() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 100, "width": 20, "height": 20, "body_name": "Bar"})).unwrap();
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(3);
    let mesh = h.app.session.world_state().unwrap().body("Bar").unwrap().mesh();
    let outcome = Arc::new(along_x(&mesh));
    h.app.viewport.hover = None;
    let face = |index| Sel::Face { body: "Bar".into(), index, point: Vec3::ZERO };
    let hit = crate::viewport::Hit::Face { body: "Bar".into(), index: 3, point: Vec3::ZERO };
    // Whether what lights the picks up covers faces, and whether it draws lines.
    let drawn = |h: &Harness| {
        let feedback = crate::viewport::build_highlight(&h.app).merged();
        (!feedback.tris.is_empty(), !feedback.lines.is_empty())
    };
    for shown in [false, true] {
        h.app.fieldcraft.painted = shown.then(|| colours::Painted::new(&outcome, 0, &mesh));
        assert_eq!(mode(&h.app).is_some(), shown);
        for (selection, lit) in [(vec![face(1)], vec![]), (vec![face(1), face(2)], vec![]), (vec![], vec![face(1)])] {
            (h.app.session.selection, h.app.fieldcraft.lit) = (selection, lit);
            let (filled, lines) = drawn(&h);
            assert!(filled != shown && (lines || !shown), "{:?}", h.app.session.selection);
        }
        (h.app.session.selection, h.app.fieldcraft.lit) = (Vec::new(), Vec::new());
        h.app.viewport.hover = Some(hit.clone());
        assert!(!shown || !drawn(&h).0, "the face under the pointer");
        h.app.viewport.hover = None;
    }
}

/// The ribbon's face buttons take the face selected in the view, and the browser that was hidden
/// before is hidden again afterwards.
#[test]
fn a_ribbon_button_takes_the_selected_face() {
    crate::i18n::install();
    let mut h = Harness::new();
    h.app.home.open = false;
    for (name, x) in [("One", 0), ("Two", 50)] {
        h.app.run("solid.box", json!({"length": 10, "width": 10, "height": 10, "corner": [x, 0, 0], "body_name": name})).unwrap();
    }
    h.app.ui.show_browser = false;
    crate::workspace::enter(&mut h.app, ID).unwrap();
    h.frames(3);
    assert!(h.app.ui.show_browser);
    let press = |h: &mut Harness, id: &str| {
        let ctx = h.ctx.clone();
        (ribbon::WINDOW.press)(&mut h.app, id, &ctx);
        h.frames(1);
    };
    let off = |h: &Harness, id: &str| {
        let tabs = (ribbon::WINDOW.tabs)(&h.app);
        tabs.iter().flat_map(|tab| &tab.groups).flat_map(|group| &group.buttons).find(|b| b.id == id).unwrap().off.is_some()
    };
    press(&mut h, "fieldcraft:check:static_stress");
    assert!(off(&h, "fieldcraft:face:supports"), "no face is selected");

    let select = |h: &mut Harness, body: &str, index: usize| {
        let name = h.app.fieldcraft.handed.as_ref().unwrap().design.as_ref().unwrap().body(body).unwrap().faces()[index].name.clone();
        h.app.session.selection = vec![Sel::Face { body: body.into(), index, point: Vec3::ZERO }];
        h.frames(1);
        name
    };
    let setup = |h: &Harness, key: &str| h.app.fieldcraft.panel.study().unwrap().setup.get(key).cloned();
    let fixed = |face: &str| Some(json!([{"kind": "fixed", "faces": [face]}]));
    let held = select(&mut h, "One", 0);
    assert!(!off(&h, "fieldcraft:face:supports"));
    press(&mut h, "fieldcraft:face:supports");
    assert_eq!((setup(&h, "body"), setup(&h, "supports")), (Some(json!("One")), fixed(&held)));
    // A face of the other body: that body is meant, and the first one's face is no longer named.
    let pushed = select(&mut h, "Two", 1);
    press(&mut h, "fieldcraft:face:loads");
    let load = json!([{"kind": "force", "faces": [pushed]}]);
    assert_eq!((setup(&h, "body"), setup(&h, "supports"), setup(&h, "loads")), (Some(json!("Two")), None, Some(load)));

    crate::workspace::enter(&mut h.app, "design").unwrap();
    assert!(!h.app.ui.show_browser && !crate::toolbar::builtin_ribbon_tabs(&h.app).is_empty());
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

/// What the commands say they take, the control channel lets through: the fields of every
/// simulation, and what else each command has. What they do not take it stops.
#[test]
fn every_command_takes_what_it_says_it_takes() {
    let check = |id: &str, params: &Value| {
        let command = commands::COMMANDS.iter().find(|command| command.id == id).unwrap();
        craft_plugin::check_input(&(command.input)(), params).map_err(|e| format!("{id} {params}: {e}"))
    };
    for simulation in solidcraft_fieldcraft::SIMULATIONS {
        let fields = simulation.form().iter().map(|field| (field.key.to_owned(), json!("a value")));
        let mut setup: serde_json::Map<String, Value> = fields.collect();
        setup.extend([("force".to_owned(), json!([0, 0, -1])), ("size".to_owned(), Value::Null)]);
        for id in ["fieldcraft.set", "fieldcraft.solve"] {
            check(id, &json!({"simulation": simulation.id(), "setup": setup})).unwrap();
            check(id, &json!({"setup": setup})).unwrap();
        }
    }
    check("fieldcraft.results", &json!({"field": "stress", "points": [[1, 2.5, -3], [0, 0, 0]]})).unwrap();
    check("fieldcraft.show", &json!({"field": "stress", "colours": "rainbow"})).unwrap();
    for command in commands::COMMANDS {
        // Everything may be left out.
        check(command.id, &json!({})).unwrap();
        assert!(check(command.id, &json!({"colour": 1})).is_err(), "{}", command.id);
    }
    assert_eq!(commands::COMMANDS.len(), 7);
    assert!(check("fieldcraft.set", &json!({"simulation": "cheese"})).is_err());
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
    assert_eq!(ids, ["static_stress", "heat", "vibration", "airflow", "duct"]);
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
    assert!(set["ready"] == false && set["missing"].to_string().contains("Loads"), "{set}");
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

    // Lists of rows in place of one face each: held at both ends and pressed on, both push back.
    let other = |f: &&Value| f["name"].as_str().is_some_and(|name| name != fixed && name != loaded);
    let side = faces["faces"].as_array().unwrap().iter().find(other).unwrap()["name"].as_str().unwrap();
    let lists = json!({
        "supports": [{"kind": "fixed", "faces": [fixed, loaded]}],
        "loads": [{"kind": "pressure", "faces": [side], "pressure": 1}],
    });
    let both = call(&mut h, "fieldcraft.solve", json!({"setup": lists})).unwrap();
    let back = ["held_x_n", "held_y_n", "held_z_n"].map(|axis| both[axis].as_f64().unwrap());
    assert!((back.iter().map(|f| f * f).sum::<f64>().sqrt() - 2000.0).abs() < 2.0, "{both}");
    let twice = call(&mut h, "fieldcraft.solve", json!({"setup": {"loads": [{"kind": "pressure", "faces": [fixed], "pressure": 1}]}}));
    assert!(twice.unwrap_err().contains("fixed and loaded"));
    let mixed = call(&mut h, "fieldcraft.set", json!({"setup": {"loads": [], "force": [1, 0, 0]}}));
    assert!(mixed.unwrap_err().contains("`loads`"));
    call(&mut h, "fieldcraft.solve", json!({"setup": {"fixed": fixed, "loaded": loaded, "force": [1000, 0, 0]}})).unwrap();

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

    // Another open design has a study of its own, also for commands: no body, face or number of this one.
    let setup = call(&mut h, "fieldcraft.status", json!({})).unwrap()["setup"].clone();
    crate::documents::new_tab(&mut h.app);
    assert_eq!(call(&mut h, "fieldcraft.status", json!({})).unwrap()["simulation"], Value::Null);
    assert!(call(&mut h, "fieldcraft.results", json!({})).unwrap_err().contains("fieldcraft.solve"));
    crate::documents::switch(&mut h.app, 0);
    assert_eq!(call(&mut h, "fieldcraft.status", json!({})).unwrap()["setup"], setup);
    assert!(call(&mut h, "fieldcraft.results", json!({})).is_ok());

    // Turned off, it keeps the setup alone.
    h.app.preferences.built_in_tools.insert(ID.to_owned(), false);
    let ctx = h.ctx.clone();
    show(&mut h.app, &ctx);
    assert!(h.app.fieldcraft.handed.is_none() && !h.app.fieldcraft.panel.busy());
    assert!(call(&mut h, "fieldcraft.status", json!({})).unwrap_err().contains("turned off"));
}
