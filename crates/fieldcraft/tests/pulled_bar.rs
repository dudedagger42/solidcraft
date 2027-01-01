//! A bar made in SolidCraft, handed over live, held at one end and pulled at the other: the
//! stress is F/A and the stretch F·L/(E·A).
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fieldcraft_library::geometry::FaceSurface;
use serde_json::{Map, Value, json};
use solidcraft_fieldcraft::{Design, Job, Outcome, SIMULATIONS, Stage, Study, Task, cell_size, hand_over, worker};

const LENGTH: f64 = 100.0;
const SIDE: f64 = 20.0;
const FORCE: f64 = 1000.0;
/// S235's, in MPa.
const YOUNG: f64 = 210_000.0;

fn bar() -> (Arc<Design>, String, String) {
    bar_of(LENGTH)
}

fn bar_of(length: f64) -> (Arc<Design>, String, String) {
    solidcraft_engine_app::install();
    let mut session = solidcraft_engine::Session::default();
    session.execute("solid.box", &json!({"length": length, "width": SIDE, "height": SIDE, "body_name": "Bar"})).unwrap();
    let design = hand_over(&session.doc, &session.model).unwrap();
    let shape = design.body("Bar").unwrap();
    let surfaces = shape.face_surfaces().unwrap();
    let end = |sign: f64| {
        let at = surfaces.iter().position(|s| matches!(s, Some(FaceSurface::Plane { normal, .. }) if normal[0] * sign > 0.9)).unwrap();
        shape.faces()[at].name.clone()
    };
    let (fixed, loaded) = (end(-1.0), end(1.0));
    (design, fixed, loaded)
}

/// One face each, as a setup named them before there were lists.
fn study(fixed: &str, loaded: &str) -> Study {
    let mut study = Study::new("study-1", SIMULATIONS[0]);
    for (key, value) in
        [("body", json!("Bar")), ("fixed", json!(fixed)), ("loaded", json!(loaded)), ("force", json!([FORCE, 0, 0])), ("size", json!(10))]
    {
        study.setup.insert(key.into(), value);
    }
    study
}

/// The bar with these supports and loads.
fn rows(supports: Value, loads: Value) -> Study {
    let mut study = Study::new("study-1", SIMULATIONS[0]);
    for (key, value) in [("body", json!("Bar")), ("supports", supports), ("loads", loads), ("size", json!(10))] {
        study.setup.insert(key.into(), value);
    }
    study
}

/// This test program as the worker: it runs [`the_worker`] alone.
fn job(study: Study, design: &Arc<Design>) -> Job {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", "the_worker", "--ignored", "--nocapture"]);
    let design = design.clone();
    Job::start(move || Task::new(study, &design), command, || ()).unwrap()
}

#[test]
#[ignore = "started by the other tests as their worker"]
fn the_worker() {
    std::process::exit(worker::run());
}

fn end_of(job: &mut Job) -> Stage {
    let start = Instant::now();
    while matches!(job.poll(), Stage::Running { .. }) && start.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(10));
    }
    job.poll().clone()
}

#[test]
fn a_pulled_bar_has_the_stress_and_stretch_of_the_textbook() {
    let (design, fixed, loaded) = bar();
    let study = study(&fixed, &loaded);
    assert_eq!(study.missing(&design), Vec::<String>::new());
    let stage = end_of(&mut job(study, &design));
    let Stage::Done(outcome) = stage else { panic!("{stage:?}") };

    let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
    for p in &outcome.positions {
        for k in 0..3 {
            low[k] = low[k].min(p[k]);
            high[k] = high[k].max(p[k]);
        }
    }
    let size = [0, 1, 2].map(|k| high[k] - low[k]);
    assert!((size[0] - LENGTH).abs() < 1e-6 && (size[1] - SIDE).abs() < 1e-6 && (size[2] - SIDE).abs() < 1e-6, "{size:?}");

    // Every triangle lies on one of the box's six faces, and the held end's are at the held end.
    let shape = design.body("Bar").unwrap();
    assert!(outcome.faces.len() == outcome.triangles.len() && outcome.faces.iter().all(|f| *f < 6), "{:?}", outcome.faces);
    let held = shape.face_index(&fixed).unwrap();
    let on_it: Vec<_> = outcome.triangles.iter().zip(&outcome.faces).filter(|(_, f)| **f == held).flat_map(|(t, _)| t).collect();
    assert!(!on_it.is_empty() && on_it.iter().all(|v| (outcome.positions[**v as usize][0] - low[0]).abs() < 1e-6));

    let [stress, stretch, more @ ..] = &outcome.fields[..] else { panic!("{:?}", outcome.fields.len()) };
    assert_eq!((stress.unit.as_deref(), stretch.unit.as_deref()), (Some("MPa"), Some("mm")));
    // Away from the held end the stress is even.
    let middle = (low[0] + high[0]) / 2.0;
    let even = FORCE / (SIDE * SIDE);
    let mut seen = 0;
    let mut range = (f64::MAX, f64::MIN);
    for (p, v) in outcome.positions.iter().zip(&stress.values) {
        if (p[0] - middle).abs() < LENGTH / 5.0 {
            seen += 1;
            let v = v.expect("every point of the solid has a stress");
            range = (range.0.min(f64::from(v)), range.1.max(f64::from(v)));
            assert!((f64::from(v) - even).abs() < 0.02 * even, "{v} MPa at {p:?}, not {even}");
        }
    }
    assert!(seen > 10, "{seen}");
    let expected = FORCE * LENGTH / (YOUNG * SIDE * SIDE);
    println!("stress {:.4} to {:.4} MPa over {seen} points, expected {even:.4}", range.0, range.1);
    println!("stretch {:.6} mm, expected {expected:.6}", stretch.highest.value);
    assert!((stretch.highest.value - expected).abs() < 0.03 * expected, "{} mm, not {expected}", stretch.highest.value);
    assert!((stretch.highest.at[0] - high[0]).abs() < 1e-6, "{:?}", stretch.highest);

    // The same by direction: pulled is above zero, along X as much as there is in all, across it nothing.
    assert!(!stress.more && !stretch.more && more.iter().all(|f| f.more && f.signed));
    let named = |id: &str| more.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("no {id}"));
    let along = named("displacement_x").highest;
    assert!((along.value - expected).abs() < 0.03 * expected && (along.at[0] - high[0]).abs() < 1e-6, "{along:?}, not {expected}");
    for (id, there) in [("stress_xx", even), ("max_principal", even), ("min_principal", 0.0), ("stress_yy", 0.0), ("stress_xy", 0.0)] {
        for (p, v) in outcome.positions.iter().zip(&named(id).values).filter(|(p, _)| (p[0] - middle).abs() < LENGTH / 5.0) {
            let v = f64::from(v.expect("every point of the solid has a stress"));
            assert!((v - there).abs() < 0.02 * even, "{id}: {v} MPa at {p:?}, not {there}");
        }
    }
}

/// Pressed instead of pulled, the stress along the bar and the way its end goes are below zero.
#[test]
fn a_pressed_bar_has_values_below_zero() {
    let (design, fixed, loaded) = bar();
    let study = rows(json!([{"kind": "fixed", "faces": [fixed]}]), json!([{"kind": "force", "faces": [loaded], "force": [-FORCE, 0, 0]}]));
    let outcome = Task::new(study, &design).unwrap().solve().unwrap();
    let named = |id: &str| outcome.fields.iter().find(|f| f.id == id).unwrap();
    let expected = -FORCE * LENGTH / (YOUNG * SIDE * SIDE);
    let along = named("displacement_x").lowest.value;
    assert!((along - expected).abs() < 0.03 * expected.abs(), "{along} mm, not {expected}");
    let even = -FORCE / (SIDE * SIDE);
    let middle = [0, 1, 2].map(|k| {
        let of = |best: fn(f64, f64) -> f64, from| outcome.positions.iter().map(|p| p[k]).fold(from, best);
        (of(f64::min, f64::MAX) + of(f64::max, f64::MIN)) / 2.0
    });
    let (there, _) = outcome.nearest(named("stress_xx"), middle).unwrap();
    assert!((there.value - even).abs() < 0.02 * even.abs(), "{there:?}, not {even}");
}

/// The held end cannot narrow, so a bar stretches a little less than F·L/(E·A). That is a matter
/// of the held end alone: the same length is missing from a bar of any length. A wrong stiffness
/// or a mesh too stiff would miss four times as much on a bar four times as long.
#[test]
fn what_the_stretch_lacks_comes_from_the_held_end() {
    let lacks = [1.0, 2.0, 4.0].map(|times| {
        let length = LENGTH * times;
        let (design, fixed, loaded) = bar_of(length);
        let stage = end_of(&mut job(study(&fixed, &loaded), &design));
        let Stage::Done(outcome) = stage else { panic!("{stage:?}") };
        let end = outcome.positions.iter().map(|p| p[0]).fold(f64::MIN, f64::max);
        // The middle of the pulled face moves along the bar only: the least of that face.
        let stretch = outcome.positions.iter().zip(&outcome.fields[1].values).filter(|(p, _)| (p[0] - end).abs() < 1e-6);
        let stretch = stretch.filter_map(|(_, v)| *v).map(f64::from).fold(f64::MAX, f64::min);
        let expected = FORCE * length / (YOUNG * SIDE * SIDE);
        let lacks = expected - stretch;
        println!("{length} mm: stretch {stretch:.7} mm, expected {expected:.7}, lacks {lacks:.3e} mm = {:.3} %", 100.0 * lacks / expected);
        lacks
    });
    assert!(lacks[0] > 0.0 && lacks.iter().all(|l| (l - lacks[0]).abs() < 0.1 * lacks[0]), "{lacks:?}");
}

/// The detail's size is the one solved with, an own size goes before it, and the normal one is
/// FieldCraft's: a twentieth of the bar's diagonal.
#[test]
fn the_detail_decides_how_large_the_cells_are() {
    let (design, fixed, loaded) = bar();
    let normal = (LENGTH * LENGTH + 2.0 * SIDE * SIDE).sqrt() / 20.0;
    for simulation in SIMULATIONS.iter().filter(|s| s.form().iter().any(|field| field.key == "size")) {
        let asked = |detail: &str, own: Option<f64>| {
            let mut study = study(&fixed, &loaded);
            study.setup.extend([("heated".to_owned(), json!(fixed)), ("power".to_owned(), json!(5))]);
            study.setup.insert("detail".into(), json!(detail));
            study.setup.insert("size".into(), json!(own));
            simulation.renew(&mut study.setup, &Map::new()).unwrap();
            let steps = simulation.steps(&design, &study.setup).unwrap();
            let given = steps.iter().find_map(|(_, p)| p.get("cell_size").or(p.get("size")).cloned()).map(|size| size.as_f64().unwrap());
            (cell_size(&design, &study.setup).unwrap(), given)
        };
        assert!((asked("normal", None).0 - normal).abs() < 1e-9 && asked("normal", None).1.is_none(), "{}", simulation.id());
        for (detail, share) in [("rough", 1.5), ("fine", 2.0 / 3.0)] {
            let (said, given) = asked(detail, None);
            assert!((said - share * normal).abs() < 1e-9 && given == Some(said), "{}: {said}, {given:?}", simulation.id());
        }
        assert_eq!(asked("fine", Some(7.0)), (7.0, Some(7.0)));
    }
}

/// The name of the bar's flat face that looks along `axis` (0 to 2), to its high side or its low one.
fn side(design: &Design, axis: usize, sign: f64) -> String {
    let shape = design.body("Bar").unwrap();
    let looks = |s: &Option<FaceSurface>| matches!(s, Some(FaceSurface::Plane { normal, .. }) if normal[axis] * sign > 0.9);
    shape.faces()[shape.face_surfaces().unwrap().iter().position(looks).unwrap()].name.clone()
}

/// The forces its supports push back with, along X, Y and Z.
fn held(outcome: &Outcome) -> [f64; 3] {
    ["held_x", "held_y", "held_z"].map(|id| outcome.numbers.iter().find(|n| n.id == id && n.unit.as_deref() == Some("N")).unwrap().value)
}

/// Held at both ends, pushed on its top and on one side with a force each: the two ends together push
/// back what both forces come to, and neither end moves.
#[test]
fn several_fixed_and_loaded_faces_balance() {
    let (design, left, right) = bar();
    let (top, front) = (side(&design, 2, 1.0), side(&design, 1, -1.0));
    let supports = json!([{"kind": "fixed", "faces": [left, right]}]);
    let loads = json!([{"kind": "force", "faces": [top], "force": [30, 0, -400]}, {"kind": "force", "faces": [front], "force": [0, 150, 70]}]);
    let study = rows(supports, loads);
    assert_eq!(study.missing(&design), Vec::<String>::new());
    let stage = end_of(&mut job(study, &design));
    let Stage::Done(outcome) = stage else { panic!("{stage:?}") };
    for (back, applied) in held(&outcome).into_iter().zip([30.0, 150.0, -330.0]) {
        println!("{back} N against {applied} N");
        assert!((back + applied).abs() < 1e-3 * 330.0, "{back} N against {applied} N");
    }
    let moved = &outcome.fields[1];
    let ends = outcome.positions.iter().map(|p| p[0]).fold((f64::MAX, f64::MIN), |(low, high), x| (low.min(x), high.max(x)));
    for end in [ends.0, ends.1] {
        let on_it = outcome.positions.iter().zip(&moved.values).filter(|(p, _)| (p[0] - end).abs() < 1e-6);
        let most = on_it.filter_map(|(_, v)| *v).map(f64::from).fold(0.0, f64::max);
        assert!(most < 0.05 * moved.highest.value, "the end at {end} moves {most} of {} mm", moved.highest.value);
    }
}

/// A pressure on a face pushes into the part with its size times the face's area; a force that two
/// faces share is the whole of it, not that much on each.
#[test]
fn a_pressure_and_a_shared_force_come_to_their_whole() {
    let (design, left, right) = bar();
    let (top, front, back) = (side(&design, 2, 1.0), side(&design, 1, -1.0), side(&design, 1, 1.0));
    let supports = json!([{"kind": "fixed", "faces": [left]}, {"kind": "fixed", "faces": [right]}]);
    let loads = json!([{"kind": "pressure", "faces": [top], "pressure": 0.5}, {"kind": "force", "faces": [front, back], "force": [0, 200, 0]}]);
    let study = rows(supports, loads);
    assert_eq!(study.missing(&design), Vec::<String>::new());
    let back = held(&Task::new(study, &design).unwrap().solve().unwrap());
    let down = 0.5 * LENGTH * SIDE;
    println!("{back:?} N against 200 N along Y and {down} N down");
    assert!(back[0].abs() < 1.0 && (back[1] + 200.0).abs() < 1.0 && (back[2] - down).abs() < 1.0, "{back:?}");
}

/// A setup that names one face each, as all did before there were lists, is solved as its lists of one.
#[test]
fn one_face_by_name_is_a_list_of_one() {
    let (design, fixed, loaded) = bar();
    let old = study(&fixed, &loaded);
    let new = rows(json!([{"kind": "fixed", "faces": [fixed]}]), json!([{"kind": "force", "faces": [loaded], "force": [FORCE, 0, 0]}]));
    assert_eq!((old.missing(&design), new.missing(&design)), (Vec::new(), Vec::new()));
    let solved = [old, new].map(|study| Task::new(study, &design).unwrap().solve().unwrap());
    for (old, new) in solved[0].fields.iter().zip(&solved[1].fields).take(2) {
        let (old, new) = (old.highest.value, new.highest.value);
        assert!((old - new).abs() <= 1e-9 * old, "{old} {new}");
    }
    assert!((solved[0].fields[1].highest.value - FORCE * LENGTH / (YOUNG * SIDE * SIDE)).abs() < 4e-5);
}

/// A face is held or loaded, once: twice is refused with the face's name.
#[test]
fn the_same_face_twice_is_refused_by_name() {
    let (design, left, right) = bar();
    let top = side(&design, 2, 1.0);
    let refused = |fixed: &[&str], loaded: &[&str]| {
        let loads = loaded.iter().map(|face| json!({"kind": "force", "faces": [face], "force": [0, 0, -1]})).collect();
        let missing = rows(json!([{"kind": "fixed", "faces": fixed}]), loads).missing(&design);
        assert_eq!(missing.len(), 1, "{missing:?}");
        missing[0].clone()
    };
    for (said, face, word) in [
        (refused(&[&left], &[&right, &left]), &left, "fixed and loaded"),
        (refused(&[&left, &top, &left], &[&right]), &left, "twice"),
        (refused(&[&left], &[&right, &top, &right]), &right, "twice"),
    ] {
        assert!(said.contains(face.as_str()) && said.contains(word), "{said}");
    }
    assert!(refused(&[], &[&right]).contains("Supports"));
    // The old form, one face each, and that beside the new one.
    let mut old = study(&left, &left);
    assert!(old.missing(&design)[0].contains("fixed and loaded"));
    old.setup.insert("loads".into(), json!([]));
    assert!(old.missing(&design)[0].contains("without loaded and force"), "{:?}", old.missing(&design));
    // Among several it is said which one is not finished.
    let loads = json!([{"kind": "force", "faces": [right], "force": [0, 0, -1]}, {"kind": "force", "faces": [top]}]);
    assert_eq!(rows(json!([{"kind": "fixed", "faces": [left]}]), loads).missing(&design), ["Loads, number 2. Force: required"]);
}

#[test]
fn a_stopped_solve_ends_at_once() {
    let (design, fixed, loaded) = bar();
    let mut study = study(&fixed, &loaded);
    study.setup.insert("size".into(), json!(2));
    let mut job = job(study, &design);
    let asked = Instant::now();
    job.stop();
    assert_eq!(job.poll(), &Stage::Stopped);
    assert!(asked.elapsed() < Duration::from_secs(2), "{:?}", asked.elapsed());
}

#[test]
fn a_study_of_a_body_that_is_gone_fails_with_its_name() {
    let (design, fixed, loaded) = bar();
    let mut study = study(&fixed, &loaded);
    study.setup.insert("body".into(), json!("Gone"));
    let stage = end_of(&mut job(study, &design));
    assert!(matches!(&stage, Stage::Failed(why) if why.contains("Gone")), "{stage:?}");
}

/// Whatever ends the worker, the program and its design go on and say so.
#[test]
fn a_worker_that_dies_is_a_failed_solve() {
    let (design, fixed, loaded) = bar();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", "a_worker_that_aborts", "--ignored", "--nocapture"]);
    let task = Task::new(study(&fixed, &loaded), &design);
    let mut job = Job::start(move || task, command, || ()).unwrap();
    let stage = end_of(&mut job);
    assert!(matches!(&stage, Stage::Failed(why) if why.contains("unexpectedly")), "{stage:?}");
    assert!(design.body("Bar").unwrap().face_index(&fixed).is_some());
}

#[test]
#[ignore = "started by the test above"]
fn a_worker_that_aborts() {
    std::process::abort();
}

#[test]
fn a_face_that_is_gone_is_said_not_guessed() {
    let (design, fixed, _) = bar();
    let missing = study(&fixed, "F9:gone").missing(&design);
    assert!(missing.len() == 1 && missing[0].contains("F9:gone"), "{missing:?}");
}
