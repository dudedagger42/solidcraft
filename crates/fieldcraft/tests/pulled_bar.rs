//! A bar made in SolidCraft, handed over live, held at one end and pulled at the other: the
//! stress is F/A and the stretch F·L/(E·A).
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fieldcraft_library::geometry::FaceSurface;
use serde_json::json;
use solidcraft_fieldcraft::{Design, Job, SIMULATIONS, Stage, Study, Task, cell_size, hand_over, worker};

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

fn study(fixed: &str, loaded: &str) -> Study {
    let mut study = Study::new("study-1", SIMULATIONS[0]);
    for (key, value) in
        [("body", json!("Bar")), ("fixed", json!(fixed)), ("loaded", json!(loaded)), ("force", json!([FORCE, 0, 0])), ("size", json!(10))]
    {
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

    let [stress, stretch] = &outcome.fields[..] else { panic!("{:?}", outcome.fields.len()) };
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
